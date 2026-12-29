mod demo;

use std::collections::BTreeMap;
use std::io::{self, IsTerminal};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use zeroize::Zeroizing;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use pcontext_adapters::{
    absorb_agent_file, scan_agent_files, scan_external_skills, AdapterRegistry, PlannedAction,
};
use pcontext_core::endpoint::Endpoint;
use pcontext_core::{
    new_context_item, slugify, ContextKind, HarnessBinding, ItemStatus, PContextStore, Priority,
    Scene, SceneDefaults, SearchIndex, VaultAccess,
};
use pcontext_daemon::{
    launch::{launch_url, LocalDaemon},
    AppState,
};
use pcontext_distill::{run_sync, SyncOptions};
use pcontext_mcp::McpServer;
use pcontext_vault::{AuditLog, VaultItemKind, VaultStore};

#[derive(Debug, Parser)]
#[command(
    name = "pcontext",
    version,
    about = "Personal Context, Owned by You — local-first cross-harness personal context hub"
)]
struct Cli {
    /// Override PContext home directory (default: $PCONTEXT_HOME or ~/.pcontext)
    #[arg(long, global = true)]
    home: Option<PathBuf>,

    /// Output machine-readable JSON
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Try synthetic tools, example files and review suggestions in a temporary profile
    Demo {
        /// Enable explicit passage previews with installed clients using a disposable library.
        #[arg(long)]
        with_tools: bool,
        /// Open a separate album of fictional memories and example photographs.
        #[arg(long, conflicts_with = "with_tools")]
        memories: bool,
        /// Model name on a local, keyless OpenAI-compatible server for the album trial.
        #[arg(long, requires = "memories")]
        local_model: Option<String>,
        /// Local API base URL for --local-model (defaults to http://127.0.0.1:8080/v1).
        #[arg(long, requires = "local_model")]
        local_endpoint: Option<String>,
        /// Print the private one-time URL instead of opening the browser
        #[arg(long)]
        no_open: bool,
    },

    /// Initialize ~/.pcontext hub, starter scenes, and FTS5 index
    Init,

    /// Show hub overview, scenes, items, skills, inbox, vault status, and harness bindings
    Status,

    /// Inspect local environment, detect installed harnesses, and verify bindings
    Doctor,

    /// Show recent local operations and counts without prompts or file names.
    Activity,

    /// Create an encrypted portable backup. Prompts for a new backup passphrase.
    Export {
        file: PathBuf,
        /// Omit vault records and encrypted attachments
        #[arg(long)]
        without_vault: bool,
    },
    /// Verify a backup or restore into a new --home directory
    Import {
        file: PathBuf,
        /// Validate all files without publishing the restored hub
        #[arg(long)]
        verify: bool,
    },

    /// Manage context scenes (core, coding, life-admin, ...)
    Scene {
        #[command(subcommand)]
        action: SceneAction,
    },

    /// Manage L1 preferences and working context (plaintext)
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },

    /// Manage L2 personal methodologies and rules
    Methodology {
        #[command(subcommand)]
        action: MethodologyAction,
    },

    /// Manage L3 portable SKILL.md bundles
    Skill {
        #[command(subcommand)]
        action: SkillAction,
    },

    /// Manage encrypted accounts, images, private preferences and custom fields
    Vault {
        #[command(subcommand)]
        action: VaultAction,
    },

    /// Backfill selected session histories in batches, then distill new user messages into Review Inbox
    Sync(SyncArgs),
    /// Distill a single passage from stdin without scanning files, writing, or advancing cursors.
    Distill {
        #[command(flatten)]
        inference: InferenceArgs,
        /// Send only a connectivity check instead of reading stdin
        #[arg(long)]
        test: bool,
    },

    /// Review candidate memories/methodologies queued from harnesses
    Inbox {
        #[command(subcommand)]
        action: InboxAction,
    },

    /// Manage static instructions in one registered project without changing global permissions
    Project {
        #[command(subcommand)]
        action: ProjectCommand,
    },

    /// Selectively attach PContext to a harness by scene (see `pcontext doctor` for IDs)
    Attach(AttachArgs),

    /// Cleanly detach PContext from a harness and remove managed artifacts
    Detach {
        /// Target harness id (e.g. claude-code, codex, antigravity, dsh)
        harness: String,
    },

    /// Re-compile and re-project all currently bound harnesses so they match latest context & skills
    Reapply,

    /// Read a single Claude Code or Codex lifecycle event from stdin.
    #[command(hide = true)]
    Hook {
        #[arg(long)]
        binding: String,
    },
    /// Preview approved context for a task. Does not write usage or call a model.
    Recall {
        #[arg(long)]
        binding: String,
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Read one approved revision in the current directory with scope checks.
        #[arg(long, conflicts_with_all=["cwd","task"])]
        detail: Option<String>,
        #[arg(required_unless_present = "detail")]
        task: Option<String>,
    },
    /// View usage, mark feedback and propose shared rules.
    Learning {
        #[command(subcommand)]
        action: LearningAction,
    },
    /// Run scoped stdio MCP server for a specific harness binding
    Mcp {
        /// Harness binding id
        #[arg(long)]
        binding: Option<String>,
        #[command(subcommand)]
        action: Option<McpAction>,
    },

    /// Start the local loopback Rust daemon (127.0.0.1) serving API, SSE JIT approvals, and embedded Web UI
    Daemon {
        /// Print the private admin token for use by a trusted local API client
        #[arg(long)]
        show_token: bool,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        port: Option<u16>,
    },

    /// Open the PContext Web UI (starts local daemon if not already listening)
    Web {
        #[arg(long)]
        port: Option<u16>,
        /// Print URL and start daemon without launching the browser
        #[arg(long)]
        no_open: bool,
    },

    /// View the local vault access audit trail
    Audit {
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },

    /// Scan global harnesses & workspace folders for AGENTS.md / CLAUDE.md / GEMINI.md and external skills
    Scan {
        /// Additional workspace root directory to scan
        #[arg(long = "workspace")]
        workspaces: Vec<String>,
    },

    /// Reverse-absorb hand-written rules from an existing CLAUDE.md / AGENTS.md into Review Inbox
    Absorb {
        /// Path to existing CLAUDE.md / AGENTS.md / GEMINI.md
        file: PathBuf,
        #[arg(long, value_delimiter = ',', default_value = "coding")]
        scenes: Vec<String>,
        /// Approve directly into canonical methodologies instead of queueing in Review Inbox
        #[arg(long)]
        auto_approve: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SceneAction {
    List,
    Add {
        /// Optional stable ID. Omit it to derive one from the name.
        id: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        description: String,
        #[arg(long, value_delimiter = ',')]
        inherits: Vec<String>,
        #[arg(long, default_value_t = 1800)]
        token_budget: usize,
        #[arg(long, value_enum, default_value_t = VaultArg::Deny)]
        vault: VaultArg,
    },
    /// Rename or reconfigure a scene without changing its stable ID or mounts.
    Edit {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long, value_delimiter = ',', conflicts_with = "clear_inherits")]
        inherits: Option<Vec<String>>,
        /// Make this scene independent of its parents.
        #[arg(long)]
        clear_inherits: bool,
        #[arg(long)]
        token_budget: Option<usize>,
        #[arg(long, value_enum)]
        vault: Option<VaultArg>,
    },
    Delete {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
enum MemoryAction {
    List {
        #[arg(long)]
        include_archived: bool,
    },
    Add {
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: String,
        #[arg(long, value_delimiter = ',', default_value = "core")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = PriorityArg::Normal)]
        priority: PriorityArg,
        #[arg(long)]
        id: Option<String>,
    },
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        body: Option<String>,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
        #[arg(long, value_enum)]
        priority: Option<PriorityArg>,
    },
    Archive {
        id: String,
        /// Restore an archived memory back to active status
        #[arg(long)]
        unarchive: bool,
    },
    Delete {
        id: String,
    },
    Search {
        query: String,
        #[arg(long, value_delimiter = ',')]
        scenes: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
}

#[derive(Debug, Subcommand)]
enum MethodologyAction {
    List {
        #[arg(long)]
        include_archived: bool,
    },
    Add {
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: String,
        #[arg(long, value_delimiter = ',', default_value = "coding")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = PriorityArg::High)]
        priority: PriorityArg,
        #[arg(long)]
        id: Option<String>,
    },
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        body: Option<String>,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
        #[arg(long, value_enum)]
        priority: Option<PriorityArg>,
    },
    Archive {
        id: String,
        #[arg(long)]
        unarchive: bool,
    },
    Delete {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
enum ProjectCommand {
    List,
    Attach {
        file: PathBuf,
        #[arg(long, value_delimiter = ',', required = true)]
        scenes: Vec<String>,
        #[arg(long, default_value_t = 2400)]
        max_tokens: usize,
        #[arg(long)]
        dry_run: bool,
    },
    Detach {
        file: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// Start a child stdio session and verify protocol, scope and available tools
    Test {
        #[arg(long)]
        binding: String,
    },
}

#[derive(Debug, Subcommand)]
enum SkillAction {
    List,
    Show {
        name: String,
    },
    Add {
        name: String,
        #[arg(long)]
        description: String,
        #[arg(long, value_delimiter = ',', default_value = "core")]
        scenes: Vec<String>,
        #[arg(long)]
        body: String,
    },
    Delete {
        name: String,
    },
    /// Edit a skill while preserving its metadata, scripts and references
    Edit {
        name: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
        #[arg(long)]
        body: Option<String>,
        #[arg(long, conflicts_with = "body")]
        body_file: Option<PathBuf>,
    },
    /// Restore a directory previously backed up by skill adopt --take-over
    Release {
        source: PathBuf,
    },
    /// Adopt one or all discovered external skills from local harnesses into PContext
    Adopt {
        /// Skill name to adopt (omit with --all to adopt every un-adopted external skill)
        name: Option<String>,
        #[arg(long, value_delimiter = ',', default_value = "coding")]
        scenes: Vec<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        overwrite: bool,
        /// Back up this source and link it to PContext (existing canonical version wins unless --overwrite)
        #[arg(long)]
        take_over: bool,
        /// Disambiguate two installations with the same skill name
        #[arg(long, conflicts_with = "all")]
        source: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum VaultAction {
    /// Initialize the encrypted L0 Vault using OS Keychain or a passphrase
    Init {
        #[arg(long, conflicts_with = "passphrase")]
        keychain: bool,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// List non-sensitive metadata catalog of stored encrypted vault items
    List {
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Encrypt an account, personal preference, or custom record
    AddRecord {
        id: String,
        #[arg(long, value_enum, default_value_t = VaultKindArg::Secret)]
        kind: VaultKindArg,
        #[arg(long)]
        label: String,
        #[arg(long, value_delimiter = ',', default_value = "life-admin")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = VaultArg::Deny)]
        policy: VaultArg,
        /// Repeat --field NAME for a hidden prompt, or --field NAME=value for automation
        #[arg(long = "field")]
        fields: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Encrypt a picture, PDF or other private attachment
    AddAsset {
        id: String,
        file: PathBuf,
        #[arg(long)]
        label: String,
        #[arg(long, value_delimiter = ',', default_value = "life-admin")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = VaultArg::Deny)]
        policy: VaultArg,
        #[arg(long = "field")]
        fields: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Update selected fields, leaving other fields and attachments intact
    Edit {
        id: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
        #[arg(long, value_enum)]
        policy: Option<VaultArg>,
        #[arg(long = "field")]
        fields: Vec<String>,
        #[arg(long = "remove-field")]
        remove: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Explicitly reveal only the requested fields on this terminal
    Reveal {
        id: String,
        #[arg(long = "field", required = true, value_delimiter = ',')]
        fields: Vec<String>,
        #[arg(long)]
        passphrase: Option<String>,
        /// Authorize output to a pipe or redirection
        #[arg(long)]
        allow_non_tty: bool,
    },
    /// Remove a stored vault item and its encrypted attachment
    Delete {
        id: String,
        #[arg(long)]
        passphrase: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum NativeProvider {
    Codex,
    ClaudeCode,
    #[value(alias = "agy", alias = "ant")]
    Antigravity,
}
impl From<NativeProvider> for pcontext_core::ModelSource {
    fn from(provider: NativeProvider) -> Self {
        match provider {
            NativeProvider::Codex => Self::Codex,
            NativeProvider::ClaudeCode => Self::ClaudeCode,
            NativeProvider::Antigravity => Self::Antigravity,
        }
    }
}
#[derive(Debug, Args)]
struct InferenceArgs {
    /// Use the selected installed CLI with its own login, for this invocation only.
    #[arg(long, value_enum)]
    provider: Option<NativeProvider>,
    /// Send through a connected tool, enforcing its scene scope and connection lifetime.
    #[arg(long, value_enum, conflicts_with = "provider")]
    via: Option<NativeProvider>,
    /// Optional CLI model ID. By default the CLI chooses.
    #[arg(long)]
    model: Option<String>,
    /// Independently review every candidate against the original source (extra call).
    #[arg(long)]
    review: Option<bool>,
}
impl InferenceArgs {
    fn config(
        &self,
        store: &PContextStore,
        use_env: bool,
    ) -> Result<Option<pcontext_distill::LlmDistillConfig>> {
        use pcontext_distill::LlmDistillConfig as Model;
        if self.model.is_some() && self.via.is_none() && self.provider.is_none() {
            bail!("--model requires --provider or --via")
        }
        let mut cfg = if let Some(p) = self.via.or(self.provider) {
            if use_env {
                bail!("Choose --provider, --via or --use-env")
            }
            let model = self.model.as_deref().unwrap_or_default();
            if self.via.is_some() {
                Model::mounted(store, p.into(), model)?
            } else {
                Model::cli(p.into(), model)
            }
        } else if use_env {
            Model::from_env().context("No provider environment configured")?
        } else if self.review.is_some() {
            Model::configured(store, &store.load_config()?.distill)?
        } else {
            return Ok(None);
        };
        if let Some(enabled) = self.review {
            cfg.semantic_review = enabled;
        }
        Ok(Some(cfg))
    }
}

#[derive(Debug, Args)]
struct SyncArgs {
    #[command(flatten)]
    inference: InferenceArgs,

    /// Reprocess existing messages as well. Existing inbox decisions are retained.
    #[arg(long)]
    rescan: bool,
    /// Comma-separated tool IDs (by default, new presets are scanned only when bound)
    #[arg(long, value_delimiter = ',')]
    from: Vec<String>,
    /// Use only a configured local model on loopback. Remote models are refused.
    #[arg(long)]
    offline: bool,
    /// Explicitly use an LLM provider from the environment for this run
    #[arg(long)]
    use_env: bool,
    /// Preview extracted candidates without queuing into Inbox or updating cursors
    #[arg(long)]
    dry_run: bool,
    /// Limit recent changed sessions per source. Omit for all, including archived sessions where supported.
    #[arg(long)]
    max_sessions: Option<usize>,
}

#[derive(Debug, Subcommand)]
enum LearningAction {
    List,
    Feedback {
        version: String,
        #[arg(value_parser=["helpful","harmful","reset"])]
        vote: String,
    },
    Propose {
        version: String,
    },
    /// Change when an approved item is used. Does not overwrite the body.
    Tune {
        /// Example: methodology:release-check
        key: String,
        /// Reject edits if the item has changed since learning list.
        #[arg(long)]
        if_version: Option<String>,
        #[arg(long)]
        trigger: Option<String>,
        #[arg(long)]
        except: Option<String>,
        #[arg(long)]
        rationale: Option<String>,
        /// Replace the phrase list. Repeat up to six times.
        #[arg(long = "cue", conflicts_with = "clear_cues")]
        cues: Vec<String>,
        #[arg(long)]
        clear_cues: bool,
        #[arg(long)]
        paused: Option<bool>,
        #[arg(long, conflicts_with = "share_across_projects")]
        project_dir: Option<PathBuf>,
        #[arg(long)]
        share_across_projects: bool,
    },
    /// Delete local usage records and pending command traces, keeping the library intact
    Clear {
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Debug, Subcommand)]
enum InboxAction {
    List {
        #[arg(long)]
        all: bool,
    },
    Approve {
        id: String,
        /// Explicitly approve this candidate for every project in its scenes.
        #[arg(long)]
        share_across_projects: bool,
        /// Restrict this entry to the given repository (resolved locally).
        #[arg(long, conflicts_with = "share_across_projects")]
        project_dir: Option<PathBuf>,
        #[arg(long)]
        trigger: Option<String>,
        #[arg(long)]
        rationale: Option<String>,
        #[arg(long)]
        except: Option<String>,
        /// Replace this active item's contents and retain its ID
        #[arg(long, conflicts_with = "supersede")]
        update: Option<String>,
        /// Archive this item and create a new item with the candidate ID
        #[arg(long)]
        supersede: Option<String>,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
    },
    Dismiss {
        id: String,
    },
}

#[derive(Debug, Args)]
struct AttachArgs {
    /// Target tool ID from pcontext doctor, or a custom adapter ID
    harness: String,
    /// Comma-separated scenes to mount (e.g. core,coding)
    #[arg(long, value_delimiter = ',', default_value = "core")]
    scenes: Vec<String>,
    /// Vault access policy for this binding
    #[arg(long, value_enum, default_value_t = VaultArg::Deny)]
    vault: VaultArg,
    /// Explicitly grant only these directly mounted scenes when vault access is enabled.
    #[arg(long, value_delimiter = ',')]
    vault_scenes: Option<Vec<String>>,
    /// Max static prompt tokens compiled into instructions (preserves existing binding setting if omitted)
    #[arg(long)]
    max_tokens: Option<usize>,
    /// Enable/disable the managed instruction file (for example, disable shared GEMINI.md)
    #[arg(long, value_name = "true|false", action = clap::ArgAction::Set)]
    instructions: Option<bool>,
    /// Install or remove task-aware hooks (Codex and Claude Code only).
    #[arg(long, value_name="true|false",action=clap::ArgAction::Set)]
    recall: Option<bool>,
    /// Separately opt in to learning from allowlisted, successful command sequences.
    #[arg(long, value_name="true|false",action=clap::ArgAction::Set)]
    learn_workflows: Option<bool>,
    /// Show exact planned mutations without modifying any files
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum VaultArg {
    Deny,
    MetadataOnly,
    AskEachTime,
}

impl From<VaultArg> for VaultAccess {
    fn from(v: VaultArg) -> Self {
        match v {
            VaultArg::Deny => VaultAccess::Deny,
            VaultArg::MetadataOnly => VaultAccess::MetadataOnly,
            VaultArg::AskEachTime => VaultAccess::AskEachTime,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum VaultKindArg {
    Account,
    Preference,
    Identity,
    Secret,
}

impl From<VaultKindArg> for VaultItemKind {
    fn from(k: VaultKindArg) -> Self {
        match k {
            VaultKindArg::Preference => VaultItemKind::Preference,
            VaultKindArg::Account => VaultItemKind::Account,
            VaultKindArg::Identity => VaultItemKind::Identity,
            VaultKindArg::Secret => VaultItemKind::Secret,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PriorityArg {
    Critical,
    High,
    Normal,
    Low,
}

impl From<PriorityArg> for Priority {
    fn from(p: PriorityArg) -> Self {
        match p {
            PriorityArg::Critical => Priority::Critical,
            PriorityArg::High => Priority::High,
            PriorityArg::Normal => Priority::Normal,
            PriorityArg::Low => Priority::Low,
        }
    }
}

fn open_store(home_override: Option<PathBuf>) -> Result<PContextStore> {
    let path = match home_override {
        Some(path) => path,
        None => PContextStore::default_root()?,
    };
    Ok(PContextStore::new(std::path::absolute(path)?))
}

fn parse_kv_fields(raw: &[String]) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for entry in raw {
        let (key, value) = if let Some((k, v)) = entry.split_once('=') {
            (k.trim(), v.to_string())
        } else {
            let key = entry.trim();
            if !io::stdin().is_terminal() {
                bail!("Field values without '=' require an interactive terminal");
            }
            (
                key,
                rpassword::prompt_password(format!("Value for {key}: "))?,
            )
        };
        if key.is_empty() || map.insert(key.to_string(), value).is_some() {
            bail!("Missing or duplicate field name");
        }
    }
    Ok(map)
}

fn passphrase_prompt(label: &str, env: &str, confirm: bool) -> Result<Zeroizing<String>> {
    if let Ok(value) = std::env::var(env) {
        if !value.is_empty() {
            return Ok(Zeroizing::new(value));
        }
    }
    if !io::stdin().is_terminal() {
        bail!("Use an interactive terminal or supply {env} from your secret manager");
    }
    let value = Zeroizing::new(rpassword::prompt_password(format!("{label}: "))?);
    if confirm && value != Zeroizing::new(rpassword::prompt_password("Confirm passphrase: ")?) {
        bail!("Passphrases did not match. No changes made.");
    }
    Ok(value)
}

fn open_vault(store: &PContextStore, explicit: Option<String>) -> Result<VaultStore> {
    let pass = explicit.map(Zeroizing::new);
    match VaultStore::unlock_auto(store, pass.as_ref().map(|s| s.as_str())) {
        Err(pcontext_vault::VaultError::Locked) => {
            let pass = passphrase_prompt("Vault passphrase", "PCONTEXT_VAULT_PASSPHRASE", false)?;
            Ok(VaultStore::unlock_with_passphrase(store, &pass)?)
        }
        other => Ok(other?),
    }
}

fn resolve_home_dir() -> Result<PathBuf> {
    dirs::home_dir().context("could not resolve user home directory")
}

fn current_bin_str() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(String::from))
        .unwrap_or_else(|| "pcontext".to_string())
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", url]).spawn();
}

fn test_mcp(store: &PContextStore, binding: &str, as_json: bool) -> Result<()> {
    use serde_json::{json, Value};
    use std::io::Write;
    use std::process::Stdio;
    let b = store.get_binding(binding)?;
    let registry = AdapterRegistry::load_default(store)?;
    let compiled = registry.compile(store, &b)?;
    let mut issues = registry.projection_issues(store, &b, &compiled)?;
    if !b.projection.mcp || registry.get(binding)?.mcp.is_none() {
        issues.push("MCP projection is disabled or has no configuration path".into());
    }
    if b.last_projected_fingerprint.as_deref() != Some(&compiled.content_fingerprint) {
        issues.push("Projection has changed. Review with pcontext doctor and reapply.".into());
    }
    // An adapter file is user-editable. Never execute a command taken from it.
    let checked_bin = std::env::current_exe()?;
    let mut child = Command::new(&checked_bin)
        .arg("--home")
        .arg(store.root())
        .args(["mcp", "--binding", binding])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    {
        let mut input = child.stdin.take().context("No MCP stdin")?;
        for message in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"pcontext-check","version":env!("CARGO_PKG_VERSION")}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"pcontext_scenes","arguments":{}}}),
        ] {
            writeln!(input, "{message}")?;
        }
    }
    let output = child.wait_with_output()?;
    let replies: Vec<Value> = std::str::from_utf8(&output.stdout)?
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    if !output.status.success()
        || replies.len() != 3
        || replies[0]["result"]["serverInfo"]["name"] != "pcontext-mcp"
    {
        bail!("MCP initialization failed");
    }
    let names: Vec<_> = replies[1]["result"]["tools"]
        .as_array()
        .context("No tools returned")?
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    let scope: Value = serde_json::from_str(
        replies[2]["result"]["content"][0]["text"]
            .as_str()
            .context("No scope returned")?,
    )?;
    if scope["mounted_scenes"] != json!(compiled.resolved_scenes)
        || !names.contains(&"pcontext_search")
        || scope["vault_scope"] != json!(compiled.vault_scope)
        || names.contains(&"pcontext_vault_list")
            != (compiled.vault_scope.maximum() != VaultAccess::Deny)
        || names.contains(&"pcontext_vault_request")
            != (compiled.vault_scope.maximum() == VaultAccess::AskEachTime)
        || scope["private_assets"] != json!(compiled.private_assets)
        || names.contains(&"pcontext_moments_request")
            != (compiled.vault_scope.maximum() == VaultAccess::AskEachTime)
        || names.contains(&"pcontext_moments_propose")
            != (compiled.vault_scope.maximum() == VaultAccess::AskEachTime
                && b.write_policy == pcontext_core::WritePolicy::Propose)
        || names.contains(&"pcontext_memory_propose")
            != (b.write_policy == pcontext_core::WritePolicy::Propose)
    {
        bail!("MCP tools or scenes do not match the saved binding");
    }
    if as_json {
        println!(
            "{}",
            json!({"ok":issues.is_empty(),"stdio":true,"tested_executable":checked_bin,"configured_executable":b.last_projected_command,"tools":names,"scope":scope,"projection_issues":issues})
        );
    } else {
        println!(
            "MCP stdio OK · {binding} · scenes [{}]\nTools: {}\nDaemon endpoint: {}",
            compiled.resolved_scenes.join(", "),
            names.join(", "),
            scope["daemon_url"]
                .as_str()
                .unwrap_or("offline (local retrieval is available)")
        );
        println!("Tested executable: {}", checked_bin.display());
        if let Some(configured) = b.last_projected_command {
            println!("Configured executable: {configured}");
        }
        for issue in &issues {
            eprintln!("Warning: {issue}");
        }
    }
    if !issues.is_empty() {
        bail!("Review projection issues above");
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Commands::Demo {
        no_open,
        with_tools,
        memories,
        ref local_model,
        ref local_endpoint,
    } = cli.command
    {
        let model = local_model.as_deref().map(|name| {
            (
                name,
                local_endpoint
                    .as_deref()
                    .unwrap_or("http://127.0.0.1:8080/v1"),
            )
        });
        return demo::launch(no_open, with_tools, memories, model);
    }
    let store = open_store(cli.home)?;

    match cli.command {
        Commands::Demo { .. } => unreachable!(),
        Commands::Activity => {
            let rows = pcontext_core::operations::recent(&store)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                for row in rows {
                    let counts = row
                        .counts
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    println!(
                        "{}  {}  {}  {}ms  {}",
                        row.at, row.action, row.outcome, row.elapsed_ms, counts
                    );
                }
            }
        }
        Commands::Init => {
            let created = store.init()?;
            let mut idx = SearchIndex::open_for_store(&store)?;
            let indexed = idx.rebuild(&store)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "home": store.root(),
                        "newly_created": created,
                        "indexed_items": indexed,
                    }))?
                );
            } else {
                println!(
                    "{} PContext hub at {}",
                    if created { "Initialized" } else { "Verified" },
                    store.root().display()
                );
                let ids = store
                    .list_scenes()?
                    .into_iter()
                    .map(|s| s.id)
                    .collect::<Vec<_>>();
                println!("Scenes: {}", ids.join(", "));
                println!("FTS5 index ready ({indexed} active items).");
            }
        }

        Commands::Export {
            file,
            without_vault,
        } => {
            let vault = if !without_vault && VaultStore::is_initialized(&store) {
                Some(open_vault(&store, None)?)
            } else {
                None
            };
            let pass = passphrase_prompt(
                "New backup passphrase (8+ characters)",
                "PCONTEXT_BACKUP_PASSPHRASE",
                true,
            )?;
            let report = pcontext_vault::migration::export(&store, vault.as_ref(), &pass, &file)?;
            if cli.json {
                println!("{}", serde_json::to_string(&report)?);
            } else {
                println!(
                    "Exported {} files to {} (includes vault: {}).",
                    report.file_count,
                    file.display(),
                    report.with_vault
                );
            }
        }
        Commands::Import { file, verify } => {
            let pass = passphrase_prompt("Backup passphrase", "PCONTEXT_BACKUP_PASSPHRASE", false)?;
            let report = pcontext_vault::migration::import(&file, store.root(), &pass, verify)?;
            if cli.json {
                println!("{}", serde_json::to_string(&report)?);
            } else if verify {
                println!(
                    "Verified {} files. No changes published.",
                    report.file_count
                );
            } else {
                println!(
                    "Restored {} files to {}. Review tools and reattach on this machine.",
                    report.file_count,
                    store.root().display()
                );
                if report.with_vault {
                    println!("Unlock the restored vault with the backup passphrase.");
                }
            }
        }
        Commands::Status => {
            store.ensure_initialized()?;
            let snapshot = pcontext_core::CompilationSnapshot::load(&store)?;
            let memories = snapshot.item_count(ContextKind::Memory, false);
            let methodologies = snapshot.item_count(ContextKind::Methodology, false);
            let archived_memories = snapshot.item_count(ContextKind::Memory, true) - memories;
            let archived_methodologies =
                snapshot.item_count(ContextKind::Methodology, true) - methodologies;
            let inbox = store.list_inbox(true)?;
            let bindings = store.list_bindings()?;
            let vault_init = VaultStore::is_initialized(&store);
            let registry = AdapterRegistry::load_default(&store)?;
            let detected = registry.detect_all();

            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "home": store.root(),
                        "scenes": snapshot.scene_count(),
                        "memories": memories,
                        "archived_memories":archived_memories,
                        "archived_methodologies":archived_methodologies,
                        "methodologies": methodologies,
                        "skills": snapshot.skill_count(),
                        "pending_inbox": inbox.len(),
                        "vault_initialized": vault_init,
                        "bindings": bindings,
                        "detected_harnesses": detected,
                    }))?
                );
            } else {
                println!("PContext Hub: {}", store.root().display());
                println!(
                    "Assets: {} scenes · {} methodologies · {} memories · {} skills · {} pending inbox · L0 Vault: {}",
                    snapshot.scene_count(),
                    methodologies,
                    memories,
                    snapshot.skill_count(),
                    inbox.len(),
                    if vault_init { "initialized" } else { "not initialized" }
                );
                if archived_memories + archived_methodologies > 0 {
                    println!("Archived: {archived_methodologies} methodologies · {archived_memories} memories");
                }
                println!("\nBindings:");
                if bindings.is_empty() {
                    println!("  (none — run `pcontext attach <harness> --scenes core,coding`)");
                } else {
                    for b in &bindings {
                        let (sync_tag, effective_vault) = registry
                            .compile_snapshot(&snapshot, b)
                            .map(|c| {
                                let status = if b.last_projected_fingerprint.as_deref()
                                    == Some(c.content_fingerprint.as_str())
                                    && registry
                                        .projection_issues(&store, b, &c)
                                        .is_ok_and(|issues| issues.is_empty())
                                {
                                    "synced"
                                } else {
                                    "out-of-sync (run `pcontext reapply`)"
                                };
                                (status, c.vault_scope.maximum())
                            })
                            .unwrap_or(("unknown", VaultAccess::Deny));
                        println!(
                            "  - {:<14} scenes=[{}]  vault={}  [{}]",
                            b.harness,
                            b.scenes.join(", "),
                            effective_vault,
                            sync_tag
                        );
                    }
                }
                println!("\nDetected Harnesses:");
                for d in &detected {
                    let mark = if d.installed {
                        "installed"
                    } else {
                        "not found"
                    };
                    println!("  - {:<14} {:<26} [{}]", d.id, d.display_name, mark);
                }
            }
        }

        Commands::Doctor => {
            let initialized = store.is_initialized();
            let vault_init = VaultStore::is_initialized(&store);
            let registry = AdapterRegistry::load_default(&store)?;
            let detected = registry.detect_all();
            let bindings = if initialized {
                store.list_bindings()?
            } else {
                Vec::new()
            };

            let ui = pcontext_daemon::routes::has_embedded_ui();
            let endpoint = Endpoint::active(&store)?.map(|e| e.base());
            let mut issues = Vec::new();
            let snapshot = if initialized {
                Some(pcontext_core::CompilationSnapshot::load(&store)?)
            } else {
                None
            };
            if let Some(snapshot) = &snapshot {
                let cfg = store.load_config()?;
                issues.extend(
                    pcontext_adapters::projects::projection_issues(
                        &store,
                        &registry,
                        &cfg.projects,
                        snapshot,
                    )
                    .into_iter()
                    .map(|issue| format!("Project needs review: {issue}")),
                );
            }
            for b in &bindings {
                match registry
                    .compile_snapshot(snapshot.as_ref().context("Missing initialized profile")?, b)
                {
                    Err(e) => issues.push(format!("{}: {e}", b.harness)),
                    Ok(comp) => {
                        let mut found = registry
                            .projection_issues(&store, b, &comp)
                            .unwrap_or_else(|e| vec![e.to_string()]);
                        if found.is_empty()
                            && b.last_projected_fingerprint.as_deref()
                                != Some(&comp.content_fingerprint)
                        {
                            found.push("Projection stale. Run pcontext reapply.".into());
                        }
                        for issue in found {
                            issues.push(format!("{}: {issue}", b.harness));
                        }
                    }
                }
            }
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "home": store.root(),
                        "web_ui_embedded":ui,"daemon_url":endpoint,"issues":issues,
                        "initialized": initialized,
                        "vault_initialized": vault_init,
                        "bindings_count": bindings.len(),
                        "harnesses": detected,
                    }))?
                );
            } else {
                println!(
                    "[{}] PContext home: {}",
                    if initialized { "OK" } else { "WARN" },
                    store.root().display()
                );
                println!(
                    "[{}] L0 Encrypted Vault: {}",
                    if vault_init { "OK" } else { "INFO" },
                    if vault_init {
                        "initialized"
                    } else {
                        "optional. Run pcontext vault init for a hidden passphrase prompt or add --keychain"
                    }
                );
                println!(
                    "[{}] Web UI: {}",
                    if ui { "OK" } else { "WARN" },
                    if ui {
                        "embedded"
                    } else {
                        "missing. Build with ./scripts/build.sh"
                    }
                );
                if let Some(url) = endpoint {
                    println!("[OK] Local service: {url}");
                } else {
                    println!("[INFO] Run pcontext web to start the local console.");
                }
                for issue in &issues {
                    println!("[WARN] {issue}");
                }
                for d in &detected {
                    let state = if d.installed { "FOUND" } else { "MISS " };
                    println!(
                        "[{state}] {:<18} ({}) [{}] {:?}",
                        d.id,
                        d.display_name,
                        d.capabilities.join(", "),
                        d.detected_paths
                    );
                }
            }
        }

        Commands::Scene { action } => match action {
            SceneAction::List => {
                let scenes = store.list_scenes()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&scenes)?);
                } else {
                    for s in scenes {
                        let inh = if s.inherits.is_empty() {
                            String::new()
                        } else {
                            format!(" (inherits: {})", s.inherits.join(", "))
                        };
                        println!("- {:<14} {}{} — {}", s.id, s.name, inh, s.description);
                    }
                }
            }
            SceneAction::Add {
                id,
                name,
                description,
                inherits,
                token_budget,
                vault,
            } => {
                let name = name.trim().to_owned();
                let id = id.unwrap_or_else(|| slugify(&name));
                let scene = Scene {
                    id: id.clone(),
                    name,
                    description,
                    inherits,
                    token_budget,
                    defaults: SceneDefaults {
                        vault_access: vault.into(),
                    },
                };
                let path = store.create_scene(&scene)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&scene)?);
                } else {
                    println!("Saved scene '{id}' at {}", path.display());
                }
            }
            SceneAction::Edit {
                id,
                name,
                description,
                inherits,
                clear_inherits,
                token_budget,
                vault,
            } => {
                let current = store.get_scene(&id)?;
                let mut next = current.clone();
                if let Some(name) = name {
                    next.name = name.trim().to_owned();
                }
                if let Some(desc) = description {
                    next.description = desc.trim().to_owned();
                }
                if let Some(parents) = inherits {
                    next.inherits = parents;
                }
                if clear_inherits {
                    next.inherits.clear();
                }
                if let Some(tokens) = token_budget {
                    next.token_budget = tokens;
                }
                if let Some(limit) = vault {
                    next.defaults.vault_access = limit.into();
                }
                if next != current {
                    store.update_scene(&next, &current)?;
                }
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&next)?);
                } else {
                    println!(
                        "Scene '{id}' · {} · {} tokens · vault {}",
                        next.name, next.token_budget, next.defaults.vault_access
                    );
                }
            }
            SceneAction::Delete { id } => {
                let deleted = VaultStore::delete_scene_if_unused(&store, &id)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "id": id,
                            "deleted": deleted,
                        }))?
                    );
                } else if deleted {
                    println!("Deleted scene '{id}'.");
                } else {
                    println!("Scene '{id}' not found.");
                }
            }
        },

        Commands::Memory { action } => match action {
            MemoryAction::List { include_archived } => {
                let items: Vec<_> = store
                    .list_context_items(Some(ContextKind::Memory))?
                    .into_iter()
                    .filter(|i| include_archived || i.status == ItemStatus::Active)
                    .collect();
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(no memories yet)");
                } else {
                    for i in items {
                        let arch = if i.status == ItemStatus::Archived {
                            " [archived]"
                        } else {
                            ""
                        };
                        println!(
                            "- {:<24} [{}] ({:?}){} {}",
                            i.id,
                            i.scenes.join(","),
                            i.priority,
                            arch,
                            i.title
                        );
                    }
                }
            }
            MemoryAction::Add {
                title,
                body,
                scenes,
                priority,
                id,
            } => {
                let item_id = id.unwrap_or_else(|| slugify(&title));
                let item = new_context_item(
                    item_id.clone(),
                    ContextKind::Memory,
                    title,
                    scenes,
                    priority.into(),
                    body,
                );
                let path = store.create_context_item(&item)?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!("Saved memory '{item_id}' at {}", path.display());
                }
            }
            MemoryAction::Edit {
                id,
                title,
                body,
                scenes,
                priority,
            } => {
                let item = store.update_context_item(
                    ContextKind::Memory,
                    &id,
                    title,
                    body,
                    scenes,
                    priority.map(Into::into),
                    None,
                )?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!("Updated memory '{}': {}", item.id, item.title);
                }
            }
            MemoryAction::Archive { id, unarchive } => {
                let st = if unarchive {
                    ItemStatus::Active
                } else {
                    ItemStatus::Archived
                };
                let item = store.update_context_item(
                    ContextKind::Memory,
                    &id,
                    None,
                    None,
                    None,
                    None,
                    Some(st),
                )?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!(
                        "{} memory '{}'.",
                        if unarchive { "Restored" } else { "Archived" },
                        item.id
                    );
                }
            }
            MemoryAction::Delete { id } => {
                let deleted = store.delete_context_item(ContextKind::Memory, &id)?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "id": id,
                            "deleted": deleted,
                        }))?
                    );
                } else if deleted {
                    println!("Deleted memory '{id}'.");
                } else {
                    println!("Memory '{id}' not found.");
                }
            }
            MemoryAction::Search {
                query,
                scenes,
                limit,
            } => {
                let target_scenes = if scenes.is_empty() {
                    store
                        .list_scenes()?
                        .into_iter()
                        .map(|s| s.id)
                        .collect::<Vec<_>>()
                } else {
                    scenes
                };
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.sync_if_stale(&store)?;
                let hits = idx.search(&query, &target_scenes, None, limit)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&hits)?);
                } else if hits.is_empty() {
                    println!("(no matching items)");
                } else {
                    for h in hits {
                        println!(
                            "- [{}] {} ({}) — {}\n  {}",
                            h.kind,
                            h.title,
                            h.scenes.join(","),
                            h.id,
                            h.snippet
                        );
                    }
                }
            }
        },

        Commands::Methodology { action } => match action {
            MethodologyAction::List { include_archived } => {
                let items: Vec<_> = store
                    .list_context_items(Some(ContextKind::Methodology))?
                    .into_iter()
                    .filter(|i| include_archived || i.status == ItemStatus::Active)
                    .collect();
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(no methodologies yet)");
                } else {
                    for i in items {
                        let arch = if i.status == ItemStatus::Archived {
                            " [archived]"
                        } else {
                            ""
                        };
                        println!(
                            "- {:<24} [{}] ({:?}){} {}",
                            i.id,
                            i.scenes.join(","),
                            i.priority,
                            arch,
                            i.title
                        );
                    }
                }
            }
            MethodologyAction::Add {
                title,
                body,
                scenes,
                priority,
                id,
            } => {
                let item_id = id.unwrap_or_else(|| slugify(&title));
                let item = new_context_item(
                    item_id.clone(),
                    ContextKind::Methodology,
                    title,
                    scenes,
                    priority.into(),
                    body,
                );
                let path = store.create_context_item(&item)?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!("Saved methodology '{item_id}' at {}", path.display());
                }
            }
            MethodologyAction::Edit {
                id,
                title,
                body,
                scenes,
                priority,
            } => {
                let item = store.update_context_item(
                    ContextKind::Methodology,
                    &id,
                    title,
                    body,
                    scenes,
                    priority.map(Into::into),
                    None,
                )?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!("Updated methodology '{}': {}", item.id, item.title);
                }
            }
            MethodologyAction::Archive { id, unarchive } => {
                let st = if unarchive {
                    ItemStatus::Active
                } else {
                    ItemStatus::Archived
                };
                let item = store.update_context_item(
                    ContextKind::Methodology,
                    &id,
                    None,
                    None,
                    None,
                    None,
                    Some(st),
                )?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!(
                        "{} methodology '{}'.",
                        if unarchive { "Restored" } else { "Archived" },
                        item.id
                    );
                }
            }
            MethodologyAction::Delete { id } => {
                let deleted = store.delete_context_item(ContextKind::Methodology, &id)?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "id": id,
                            "deleted": deleted,
                        }))?
                    );
                } else if deleted {
                    println!("Deleted methodology '{id}'.");
                } else {
                    println!("Methodology '{id}' not found.");
                }
            }
        },

        Commands::Skill { action } => match action {
            SkillAction::List => {
                let skills = store.list_skills()?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&skills)?);
                } else if skills.is_empty() {
                    println!("(no skills yet)");
                } else {
                    for s in skills {
                        println!(
                            "- {:<20} [{}] {}",
                            s.name,
                            s.scenes.join(","),
                            s.description
                        );
                    }
                }
            }
            SkillAction::Show { name } => {
                let (meta, content) = store.load_skill_body(&name)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "skill": meta,
                            "content": content,
                        }))?
                    );
                } else {
                    println!("{content}");
                }
            }
            SkillAction::Add {
                name,
                description,
                scenes,
                body,
            } => {
                let path = store.create_skill(&name, &description, &scenes, &body)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "name": name,
                            "scenes": scenes,
                            "path": path,
                        }))?
                    );
                } else {
                    println!("Created skill '{name}' at {}", path.display());
                }
            }
            SkillAction::Delete { name } => {
                let deleted = store.delete_skill(&name)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "name": name,
                            "deleted": deleted,
                        }))?
                    );
                } else if deleted {
                    println!("Deleted skill '{name}'.");
                } else {
                    println!("Skill '{name}' not found.");
                }
            }
            SkillAction::Edit {
                name,
                description,
                scenes,
                body,
                body_file,
            } => {
                let body = if let Some(path) = body_file {
                    Some(std::fs::read_to_string(path)?)
                } else {
                    body
                };
                let updated = store.update_skill(&name, description, scenes, body)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&updated)?);
                } else {
                    println!("Updated {}", updated.skill_md_path.display());
                }
            }
            SkillAction::Release { source } => {
                pcontext_adapters::release_skill(&store, &source)?;
                if cli.json {
                    println!("{}", serde_json::json!({"restored":source}));
                } else {
                    println!("Restored {}", source.display());
                }
            }
            SkillAction::Adopt {
                name,
                scenes,
                all,
                overwrite,
                take_over,
                source,
            } => {
                store.ensure_initialized()?;
                let home_dir = resolve_home_dir()?;
                let registry = AdapterRegistry::load(&store, home_dir.clone(), current_bin_str())?;
                let discovered = scan_external_skills(&store, &registry, &home_dir);
                let selections: Vec<(PathBuf, Vec<String>)> = if all {
                    discovered
                        .into_iter()
                        .filter(|s| overwrite || take_over || !s.already_in_pcontext)
                        .map(|s| (s.source_dir, scenes.clone()))
                        .collect()
                } else {
                    if name.is_none() && source.is_none() {
                        bail!("Specify a skill name, --source or --all");
                    }
                    let mut matching = discovered.into_iter().filter(|s| {
                        name.as_ref().is_none_or(|n| &s.name == n)
                            && source.as_ref().is_none_or(|p| p == &s.source_dir)
                    });
                    let found = matching
                        .next()
                        .context("External skill not found. Run pcontext scan.")?;
                    if matching.next().is_some() {
                        bail!("Multiple sources. Use --source with an absolute path shown by pcontext scan.");
                    }
                    vec![(found.source_dir, scenes)]
                };
                let report = pcontext_adapters::adopt_skills(
                    &store,
                    &registry,
                    &home_dir,
                    &selections,
                    overwrite,
                    take_over,
                )?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    for p in &report.linked {
                        println!("Linked {}", p.display());
                    }
                    if take_over && !report.skipped.is_empty() {
                        println!("Copy only (link or alias): {}", report.skipped.join(", "));
                    }
                    for p in &report.backups {
                        println!("Backup {}", p.display());
                    }
                    println!(
                        "Adopted {} skill(s): [{}] (skipped: {})",
                        report.adopted.len(),
                        report.adopted.join(", "),
                        report.skipped.len()
                    );
                }
            }
        },

        Commands::Vault { action } => match action {
            VaultAction::Init {
                keychain,
                passphrase,
            } => {
                if !store.is_initialized() {
                    store.init()?;
                }
                if VaultStore::is_initialized(&store) {
                    bail!("Vault already initialized. Existing data was left intact.");
                }
                let vault = if keychain {
                    VaultStore::init_with_keychain(&store)?
                } else {
                    let pass = match passphrase {
                        Some(p) => Zeroizing::new(p),
                        None => passphrase_prompt(
                            "New vault passphrase (8+ characters)",
                            "PCONTEXT_VAULT_PASSPHRASE",
                            true,
                        )?,
                    };
                    VaultStore::init_with_passphrase(&store, &pass)?
                };
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(vault.header())?);
                } else {
                    println!(
                        "Initialized L0 Encrypted Vault (mode: {:?}, id: {})",
                        vault.header().unlock_mode,
                        vault.header().vault_id
                    );
                }
            }
            VaultAction::List { passphrase } => {
                let vault = open_vault(&store, passphrase)?;
                let items = vault.list_metadata(None)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(vault is empty)");
                } else {
                    for it in items {
                        let blob = if it.has_blob {
                            format!(" +blob({})", it.blob_filename.as_deref().unwrap_or("asset"))
                        } else {
                            String::new()
                        };
                        println!(
                            "- {:<20} [{}] ({}) scenes=[{}] fields=[{}]{}",
                            it.id,
                            it.kind,
                            it.policy,
                            it.scenes.join(","),
                            it.field_names.join(","),
                            blob
                        );
                    }
                }
            }
            VaultAction::AddRecord {
                id,
                kind,
                label,
                scenes,
                policy,
                fields,
                notes,
                passphrase,
            } => {
                let vault = open_vault(&store, passphrase)?;
                store.validate_scenes(&scenes)?;
                vault.ensure_new_item(&id)?;
                let kv = parse_kv_fields(&fields)?;
                let meta = vault.write_record(
                    &id,
                    kind.into(),
                    &label,
                    &scenes,
                    policy.into(),
                    kv,
                    notes,
                    pcontext_vault::RecordWrite::Create,
                )?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&meta)?);
                } else {
                    println!(
                        "Encrypted & stored '{}' ({}) in scenes [{}].",
                        meta.id,
                        meta.kind,
                        meta.scenes.join(", ")
                    );
                }
            }
            VaultAction::AddAsset {
                id,
                file,
                label,
                scenes,
                policy,
                fields,
                notes,
                passphrase,
            } => {
                let vault = open_vault(&store, passphrase)?;
                store.validate_scenes(&scenes)?;
                vault.ensure_new_item(&id)?;
                let kv = parse_kv_fields(&fields)?;
                let meta =
                    vault.put_asset(&id, &label, &scenes, policy.into(), &file, kv, notes)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&meta)?);
                } else {
                    println!(
                        "Encrypted binary asset '{}' ({}, {} bytes) into L0 Vault [scenes: {}].",
                        meta.id,
                        meta.blob_mime
                            .as_deref()
                            .unwrap_or("application/octet-stream"),
                        meta.blob_size.unwrap_or(0),
                        meta.scenes.join(", ")
                    );
                }
            }
            VaultAction::Edit {
                id,
                label,
                scenes,
                policy,
                fields,
                remove,
                notes,
                passphrase,
            } => {
                let vault = open_vault(&store, passphrase)?;
                let old = vault.get_metadata(&id)?;
                let mut secret = vault.reveal_secret(&id)?;
                for field in remove {
                    if secret.fields.remove(&field).is_none() {
                        bail!("Unknown field: {field}");
                    }
                }
                secret.fields.extend(parse_kv_fields(&fields)?);
                let scenes = scenes.unwrap_or(old.scenes);
                store.validate_scenes(&scenes)?;
                let meta = vault.write_record(
                    &id,
                    old.kind,
                    &label.unwrap_or(old.label),
                    &scenes,
                    policy.map(Into::into).unwrap_or(old.policy),
                    secret.fields,
                    notes.or(secret.notes),
                    pcontext_vault::RecordWrite::Update(old.updated_at),
                )?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&meta)?);
                } else {
                    println!("Updated vault item '{}'.", meta.id);
                }
            }
            VaultAction::Reveal {
                id,
                fields,
                passphrase,
                allow_non_tty,
            } => {
                if !io::stdout().is_terminal() && !allow_non_tty {
                    bail!("Secret output requires a terminal. Use --allow-non-tty for intentional redirection.");
                }
                let vault = open_vault(&store, passphrase)?;
                let selected = vault.reveal_fields(&id, &fields)?;
                if cli.json {
                    println!("{}", serde_json::to_string(&selected)?);
                } else {
                    for (field, val) in selected {
                        println!("{field}: {val}");
                    }
                }
            }
            VaultAction::Delete { id, passphrase } => {
                let vault = open_vault(&store, passphrase)?;
                let deleted = vault.delete_item(&id)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "id": id,
                            "deleted": deleted,
                        }))?
                    );
                } else if deleted {
                    println!("Deleted and zeroized vault item '{id}'.");
                } else {
                    println!("Vault item '{id}' not found.");
                }
            }
        },

        Commands::Hook { binding } => pcontext_core::hooks::run(&store, &binding),
        Commands::Recall {
            binding,
            cwd,
            task,
            detail,
        } => {
            let b = store.get_binding(&binding)?;
            if let Some(version) = detail {
                let text =
                    pcontext_core::recall::detail(&store, &b, &std::env::current_dir()?, &version)?;
                if cli.json {
                    println!("{}", serde_json::json!({"text":text}));
                } else {
                    println!("{text}");
                }
                return Ok(());
            }
            let dir = cwd.unwrap_or(std::env::current_dir()?).canonicalize()?;
            let hits = pcontext_core::recall::select(
                &store,
                &b,
                Some(&dir),
                &task.context("Provide a task")?,
                None,
            )?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&hits)?)
            } else {
                if hits.is_empty() {
                    println!("No relevant approved context.")
                }
                for hit in hits {
                    println!("{} ({})", hit.text, hit.reason);
                }
            }
        }
        Commands::Learning { action } => {
            use pcontext_core::{learning::Journal, recall};
            let result = match action {
                LearningAction::List => {
                    let rows = recall::library(&store)?;
                    serde_json::json!({"shared":recall::shared_ideas(&store,&rows)?,"lessons":rows})
                }
                LearningAction::Feedback { version, vote } => {
                    recall::rate(
                        &store,
                        &version,
                        serde_json::from_value(serde_json::json!(vote))?,
                    )?;
                    serde_json::json!({"ok":true})
                }
                LearningAction::Propose { version } => {
                    serde_json::json!({"queued":recall::propose_shared(&store,&version)?})
                }
                LearningAction::Tune {
                    key,
                    if_version,
                    trigger,
                    except,
                    rationale,
                    cues,
                    clear_cues,
                    paused,
                    project_dir,
                    share_across_projects,
                } => {
                    let version = match if_version {
                        Some(v) => v,
                        None => {
                            recall::library(&store)?
                                .into_iter()
                                .find(|r| r.key == key)
                                .context("Unknown lesson. Run pcontext learning list.")?
                                .version
                        }
                    };
                    let cues = (clear_cues || !cues.is_empty()).then_some(cues);
                    let project_dir = project_dir.map(std::fs::canonicalize).transpose()?;
                    recall::tune(
                        &store,
                        recall::Tune {
                            key,
                            version,
                            trigger,
                            except,
                            rationale,
                            cues,
                            paused,
                            project_dir,
                            share_across_projects,
                        },
                    )?;
                    SearchIndex::open_for_store(&store)?.rebuild(&store)?;
                    serde_json::json!({"ok":true,"next":"pcontext reapply"})
                }
                LearningAction::Clear { confirm } => {
                    if !confirm {
                        bail!("Add --confirm to clear feedback and workflow history")
                    }
                    Journal::open(&store)?.clear()?;
                    serde_json::json!({"cleared":true})
                }
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        Commands::Distill { inference, test } => {
            use std::io::Read;
            store.ensure_initialized()?;
            let cfg = match inference.config(&store, false)? {
                Some(c) => c,
                None => pcontext_distill::LlmDistillConfig::configured(
                    &store,
                    &store.load_config()?.distill,
                )?,
            };
            let output = if test {
                serde_json::json!({"reply":pcontext_distill::test_llm_connection(&cfg)?,"model":cfg.label()})
            } else {
                let mut input = String::new();
                io::stdin().lock().take(14_001).read_to_string(&mut input)?;
                serde_json::to_value(pcontext_distill::distill_text(
                    &input,
                    &cfg.scenes(&store)?,
                    &cfg,
                )?)?
            };
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        Commands::Sync(args) => {
            store.ensure_initialized()?;
            let home_dir = resolve_home_dir()?;
            let registry = AdapterRegistry::load(&store, home_dir.clone(), current_bin_str())?;
            let opts = SyncOptions {
                harnesses: args.from,
                offline_only: args.offline,
                dry_run: args.dry_run,
                max_sessions_per_harness: args.max_sessions,
                rescan: args.rescan,
                llm_config: args.inference.config(&store, args.use_env)?,
            };
            let report = run_sync(&store, &registry, &home_dir, &opts)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Sync complete (mode: {}, dry-run: {})",
                    if report.used_llm {
                        "llm"
                    } else {
                        "no successful model calls"
                    },
                    args.dry_run
                );
                println!(
                    "  Harnesses scanned:  {}",
                    report.harnesses_scanned.join(", ")
                );
                println!("  Sessions scanned:   {}", report.sessions_scanned);
                println!("  Message batches:    {}", report.message_batches);
                println!("  User messages sent: {}", report.messages_sent);
                println!("  Failed sessions:    {}", report.llm_failed_sessions);
                println!("  Turns processed:    {}", report.turns_processed);
                println!("  Secrets scrubbed:   {}", report.secrets_scrubbed);
                if args.dry_run {
                    println!(
                        "  Candidates found:   {} (preview only)",
                        report.candidates_queued
                    );
                } else {
                    println!("  Candidates queued:  {}", report.candidates_queued);
                }
                println!("  Duplicates skipped: {}", report.duplicates_skipped);
                if report.workflows_processed > 0 || report.filtered > 0 {
                    println!("  Workflows checked:  {}", report.workflows_processed);
                    println!("  Filtered by model:  {}", report.filtered);
                }
                for w in &report.warnings {
                    println!("  [WARN] {w}");
                }
                if !report.candidates.is_empty() {
                    println!(
                        "\n{}",
                        if args.dry_run {
                            "Preview (no changes):"
                        } else {
                            "Review Inbox additions:"
                        }
                    );
                    for c in &report.candidates {
                        let scope = c
                            .guidance
                            .project
                            .as_ref()
                            .map(|p| {
                                format!(
                                    " · {} ({})",
                                    p.name,
                                    p.id.chars().take(6).collect::<String>()
                                )
                            })
                            .unwrap_or_default();
                        let evidence = if c.guidance.origin == "workflow" {
                            " · inferred from activity"
                        } else if c.guidance.reviewed {
                            " · reviewed by model"
                        } else {
                            ""
                        };
                        println!(
                            "  - [{}] ({}) {}{}{}",
                            if c.skill_name.is_some() {
                                "skill".to_owned()
                            } else {
                                c.kind.to_string()
                            },
                            c.scenes.join(","),
                            c.title,
                            scope,
                            evidence
                        );
                    }
                    if !args.dry_run {
                        println!(
                            "\nUse pcontext inbox list or pcontext web to review suggestions."
                        );
                    }
                }
            }
            if report.llm_failed_sessions > 0 {
                bail!(
                    "{} session(s) need another model attempt. Progress retained for retry.",
                    report.llm_failed_sessions
                );
            }
        }

        Commands::Inbox { action } => match action {
            InboxAction::List { all } => {
                let items = store.list_inbox(!all)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(review inbox is empty)");
                } else {
                    for c in items {
                        println!(
                            "- {:<28} [{:?}] ({}) [{}] {}",
                            c.id,
                            c.status,
                            c.kind,
                            c.scenes.join(","),
                            c.title
                        );
                    }
                }
            }
            InboxAction::Approve {
                id,
                share_across_projects,
                project_dir,
                trigger,
                rationale,
                except,
                scenes,
                update,
                supersede,
            } => {
                use pcontext_core::{ApprovedOutcome, ReviewAction, ReviewEdit};
                let action = if update.is_some() {
                    ReviewAction::Update
                } else if supersede.is_some() {
                    ReviewAction::Supersede
                } else {
                    ReviewAction::Create
                };
                let outcome = store.review(
                    &id,
                    ReviewEdit {
                        action,
                        share_across_projects,
                        project_dir,
                        trigger,
                        rationale,
                        except,
                        scenes,
                        target_id: update.or(supersede),
                        ..Default::default()
                    },
                )?;
                let (target, id, scenes) = match outcome {
                    ApprovedOutcome::Context(item) => {
                        SearchIndex::open_for_store(&store)?.sync_if_stale(&store)?;
                        (item.kind.to_string(), item.id, item.scenes)
                    }
                    ApprovedOutcome::Skill(s) => ("skill".into(), s.name, s.scenes),
                };
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({"target":target,"id":id,"scenes":scenes,"action":action})
                    );
                } else {
                    println!("Approved {target} '{id}' (scenes: {}).", scenes.join(", "));
                }
            }
            InboxAction::Dismiss { id } => {
                store.dismiss_inbox_candidate(&id)?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "dismissed": id
                        }))?
                    );
                } else {
                    println!("Dismissed candidate '{id}'.");
                }
            }
        },

        Commands::Project { action } => {
            use pcontext_adapters::projects::{project, ProjectAction};
            let registry = AdapterRegistry::load_default(&store)?;
            let (path, scenes, max_tokens, action) = match action {
                ProjectCommand::List => {
                    let projects = store.load_config()?.projects;
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&projects)?);
                    } else {
                        for p in projects {
                            println!(
                                "{} [{}] max {}",
                                p.path.display(),
                                p.scenes.join(", "),
                                p.max_tokens
                            );
                        }
                    }
                    return Ok(());
                }
                ProjectCommand::Detach { file } => (file, vec![], 0, ProjectAction::Detach),
                ProjectCommand::Attach {
                    file,
                    scenes,
                    max_tokens,
                    dry_run,
                } => (
                    file,
                    scenes,
                    max_tokens,
                    if dry_run {
                        ProjectAction::Preview
                    } else {
                        ProjectAction::Apply
                    },
                ),
            };
            let target = pcontext_core::ProjectBinding {
                path: std::path::absolute(path)?,
                scenes,
                max_tokens,
            };
            let report = project(&store, &registry, target, action, None)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "{action:?} {} · +{} -{} · {} deferred",
                    report.path.display(),
                    report.diff.added,
                    report.diff.removed,
                    report.omitted_items
                );
                if action == ProjectAction::Preview {
                    println!("{}", report.diff.proposed_raw);
                }
            }
        }

        Commands::Attach(args) => {
            store.ensure_initialized()?;
            let mut binding = store.get_binding(&args.harness).unwrap_or_else(|_| {
                HarnessBinding::new(args.harness.clone(), args.scenes.clone(), args.vault.into())
            });
            if let Some(grants) = &args.vault_scenes {
                if matches!(args.vault, VaultArg::Deny)
                    || grants.iter().any(|id| !args.scenes.contains(id))
                {
                    bail!("--vault-scenes requires an enabled --vault policy and a subset of --scenes");
                }
            }
            binding.set_scene_scope(args.scenes, args.vault.into(), args.vault_scenes);
            if let Some(v) = args.recall {
                binding.recall = v;
            }
            if let Some(v) = args.learn_workflows {
                if v && !binding.recall {
                    bail!("--learn-workflows true requires --recall true")
                }
                binding.learn_workflows = v;
            }
            if let Some(max_tok) = args.max_tokens {
                binding.projection.max_static_tokens = max_tok.clamp(200, 16_000);
            }

            let registry = AdapterRegistry::load_default(&store)?;
            if let Some(enabled) = args.instructions {
                binding.projection.static_instructions = enabled;
            }
            registry.constrain_binding(&mut binding)?;
            if binding.harness == "gemini" && binding.projection.static_instructions && !cli.json {
                eprintln!("GEMINI.md can also be read by Antigravity. Use --instructions false to skip it.");
            }
            let compiled = registry.compile(&store, &binding)?;
            if args.dry_run {
                let plan = registry.plan_attach(&store, &binding, &compiled)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&plan)?);
                } else {
                    println!(
                        "Dry-run attach plan for {} ({}):",
                        plan.display_name, plan.harness
                    );
                    println!(
                        "  Resolved scenes: [{}] (~{} tokens)",
                        plan.resolved_scenes.join(", "),
                        plan.estimated_tokens
                    );
                    for act in &plan.actions {
                        match act {
                            PlannedAction::UpdateHooks {
                                path,
                                recall,
                                learn_workflows,
                            } => println!(
                                "  - Hooks {} (recall={recall}, learn_workflows={learn_workflows})",
                                path.display()
                            ),
                            PlannedAction::UpdateInstructions {
                                path,
                                mode,
                                estimated_tokens,
                            } => println!(
                                "  - Instructions ({mode:?}, ~{estimated_tokens} tok): {}",
                                path.display()
                            ),
                            PlannedAction::LinkSkill {
                                name, link_path, ..
                            } => println!("  - Link skill '{name}' -> {}", link_path.display()),
                            PlannedAction::ReuseSkill { name, path } => {
                                println!("  - Keep matching skill '{name}' at {}", path.display())
                            }
                            PlannedAction::SkipSkillConflict { name, path } => println!(
                                "  - Skip skill '{name}' (existing non-managed path: {})",
                                path.display()
                            ),
                            PlannedAction::RemoveStaleSkillLink { name, link_path } => {
                                println!("  - Prune stale skill '{name}': {}", link_path.display())
                            }
                            PlannedAction::RemoveLegacyInstructions { path } => println!(
                                "  - Remove managed instruction block only: {}",
                                path.display()
                            ),
                            PlannedAction::RemoveLegacyMcp { path } => println!(
                                "  - Remove old PContext server entry only: {}",
                                path.display()
                            ),
                            PlannedAction::UpsertMcpConfig {
                                path,
                                format,
                                key_path,
                                ..
                            } => println!("  - MCP ({format:?} @ {key_path}): {}", path.display()),
                        }
                    }
                }
                return Ok(());
            }

            let report = registry.attach_and_save(&store, &mut binding, &compiled)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Attached '{}' (scenes: [{}], vault: {})",
                    report.harness,
                    report.resolved_scenes.join(", "),
                    compiled.vault_scope.maximum()
                );
                if let Some(p) = &report.instructions_path {
                    println!("  Instructions: {}", p.display());
                }
                if !report.skills_linked.is_empty() {
                    println!("  Skills linked: {}", report.skills_linked.join(", "));
                }
                if !report.skills_reused.is_empty() {
                    println!(
                        "  Matching skills kept in place: {}",
                        report.skills_reused.join(", ")
                    );
                }
                if !report.skills_skipped_conflicts.is_empty() {
                    println!(
                        "  Skills skipped (user-owned conflict): {}",
                        report.skills_skipped_conflicts.join(", ")
                    );
                }
                if let Some(p) = &report.mcp_config_path {
                    println!("  MCP config:   {}", p.display());
                }
                if !report.backups_created.is_empty() {
                    println!(
                        "  Backups:      {} file(s) saved",
                        report.backups_created.len()
                    );
                }
            }
        }

        Commands::Detach { harness } => {
            store.ensure_initialized()?;
            let registry = AdapterRegistry::load_default(&store)?;
            let report = registry.detach_and_forget(&store, &harness)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("Detached '{}':", report.harness);
                println!("  Instructions cleaned: {}", report.instructions_cleaned);
                println!("  Skills removed:       {}", report.skills_removed.len());
                println!("  MCP entry removed:    {}", report.mcp_removed);
            }
        }

        Commands::Reapply => {
            store.ensure_initialized()?;
            let registry = AdapterRegistry::load_default(&store)?;
            let bindings = store.list_bindings()?;
            let mut reprojected = Vec::new();
            let mut errors = Vec::new();
            for mut b in bindings.into_iter().filter(|b| b.enabled) {
                let result = registry
                    .compile(&store, &b)
                    .and_then(|c| registry.attach_and_save(&store, &mut b, &c));
                match result {
                    Ok(rep) if rep.skills_skipped_conflicts.is_empty() => {
                        reprojected.push(b.harness)
                    }
                    Ok(rep) => errors.push(format!(
                        "{}: Skill conflict: {}",
                        b.harness,
                        rep.skills_skipped_conflicts.join(", ")
                    )),
                    Err(e) => errors.push(format!("{}: {e}", b.harness)),
                }
            }
            pcontext_adapters::projects::sync_projects(
                &store,
                &registry,
                &mut reprojected,
                &mut errors,
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "reprojected": reprojected, "errors": errors,
                    }))?
                );
            } else if reprojected.is_empty() && errors.is_empty() {
                println!("(no harnesses bound yet — run `pcontext attach <harness>`)");
            } else {
                println!(
                    "Re-projected {} harness(es): {}",
                    reprojected.len(),
                    reprojected.join(", ")
                );
            }
            if !errors.is_empty() {
                bail!("Incomplete sync: {}", errors.join(" | "));
            }
        }

        Commands::Mcp { binding, action } => match (action, binding) {
            (Some(McpAction::Test { binding }), None) => test_mcp(&store, &binding, cli.json)?,
            (None, Some(binding)) => {
                let mut server = McpServer::new(store, &binding)
                    .with_context(|| format!("Failed to start MCP for '{binding}'"))?;
                server.run_io(io::stdin().lock(), io::stdout().lock())?;
            }
            _ => bail!("Use pcontext mcp --binding <id> or pcontext mcp test --binding <id>"),
        },

        Commands::Daemon {
            host,
            port,
            show_token,
        } => {
            if !store.is_initialized() {
                store.init()?;
            }
            let cfg = store.load_config()?;
            let addr = SocketAddr::new(
                host.unwrap_or(cfg.daemon_host).parse()?,
                port.unwrap_or(cfg.daemon_port),
            );
            let state = AppState::new(store.clone(), resolve_home_dir()?, current_bin_str());
            let daemon = LocalDaemon::bind(state.clone(), addr)?;
            println!("PContext daemon listening on {}", daemon.endpoint()?.base());
            println!("Open the console with pcontext web");
            if show_token {
                println!("Session token (keep private): {}", state.admin_token());
            }
            tokio::runtime::Runtime::new()?.block_on(daemon.serve())?;
        }

        Commands::Web { port, no_open } => {
            if !store.is_initialized() {
                store.init()?;
            }
            let cfg = store.load_config()?;
            let daemon = if let Some(endpoint) = Endpoint::active(&store)? {
                if port.is_some_and(|p| p != 0 && p != endpoint.addr.port()) {
                    bail!(
                        "This PContext home already uses {}. Omit --port to reuse it.",
                        endpoint.base()
                    );
                }
                println!("Reusing PContext at {}", endpoint.base());
                None
            } else {
                let addr =
                    SocketAddr::new(cfg.daemon_host.parse()?, port.unwrap_or(cfg.daemon_port));
                let state = AppState::new(store.clone(), resolve_home_dir()?, current_bin_str());
                let daemon = if port.is_some() {
                    LocalDaemon::bind(state, addr)?
                } else {
                    LocalDaemon::bind_preferred(state, addr)?
                };
                println!("PContext Web UI at {}", daemon.endpoint()?.base());
                Some(daemon)
            };
            let url = launch_url(&store)?;
            if no_open {
                println!("One-time login URL (90 seconds): {url}");
            } else {
                open_in_browser(&url);
            }
            if let Some(daemon) = daemon {
                tokio::runtime::Runtime::new()?.block_on(daemon.serve())?;
            }
        }

        Commands::Audit { limit } => {
            store.ensure_initialized()?;
            let audit = AuditLog::open(&store.runtime_dir().join("audit.sqlite"))?;
            let events = audit.list_recent(limit)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&events)?);
            } else if events.is_empty() {
                println!("(no vault audit events recorded yet)");
            } else {
                for ev in events {
                    println!(
                        "{}  [{:<17}]  {:<12} ({})  item={}  fields=[{}]  reason={}",
                        ev.timestamp.to_rfc3339(),
                        ev.outcome.to_string(),
                        ev.harness,
                        ev.scene,
                        ev.item_id,
                        ev.fields.join(","),
                        ev.reason
                    );
                }
            }
        }

        Commands::Scan { workspaces } => {
            store.ensure_initialized()?;
            let mut cfg = store.load_config()?;
            let home_dir = resolve_home_dir()?;
            let mut changed = false;
            for w in workspaces {
                let root = pcontext_adapters::surgical::expand_home(&w, &home_dir);
                if !root.is_dir() {
                    bail!("Workspace directory does not exist: {w}");
                }
                let w = root.canonicalize()?.display().to_string();
                if !cfg.workspace_roots.contains(&w) {
                    cfg.workspace_roots.push(w);
                    changed = true;
                }
            }
            if changed {
                store.save_config(&cfg)?;
            }
            let registry = AdapterRegistry::load(&store, home_dir.clone(), current_bin_str())?;
            let files = scan_agent_files(&registry, &home_dir, &cfg.workspace_roots);
            let ext_skills = scan_external_skills(&store, &registry, &home_dir);

            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "agent_files": files,
                        "external_skills": ext_skills,
                    }))?
                );
            } else {
                println!("Agent Instruction Files ({}):", files.len());
                for f in &files {
                    let state = if !f.exists {
                        "missing"
                    } else if f.has_managed_block {
                        "managed"
                    } else {
                        "user-only"
                    };
                    println!(
                        "  - [{:<9}] {:<12} {:<44} (~{} tok)",
                        state, f.harness, f.display_path, f.estimated_tokens
                    );
                }
                println!("\nExternal Skills Discovered ({}):", ext_skills.len());
                for s in &ext_skills {
                    let mark = if s.already_in_pcontext {
                        "adopted"
                    } else {
                        "ready"
                    };
                    println!(
                        "  - [{:<7}] {:<24} ({:<13}) {}",
                        mark, s.name, s.source_harness, s.display_path
                    );
                }
            }
        }

        Commands::Absorb {
            file,
            scenes,
            auto_approve,
        } => {
            store.ensure_initialized()?;
            let report = absorb_agent_file(&store, &file, &scenes, auto_approve)?;
            if auto_approve {
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Absorbed '{}' -> {} candidates (scrubbed {} secret(s), skipped {} duplicates).",
                    report.source_path.display(),
                    report.candidates_created,
                    report.secrets_scrubbed,
                    report.duplicates_skipped
                );
                for c in &report.candidates {
                    println!("  - [{}] {}", c.scenes.join(","), c.title);
                }
            }
        }
    }

    Ok(())
}
