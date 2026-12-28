use std::collections::BTreeMap;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::Utc;
use clap::{Args, Parser, Subcommand, ValueEnum};
use pcontext_adapters::{
    absorb_agent_file, adopt_external_skills_with_options, scan_agent_files, scan_external_skills,
    AdapterRegistry, PlannedAction,
};
use pcontext_core::{
    compile_for_binding, new_context_item, slugify, ContextKind, HarnessBinding, ItemStatus,
    PContextStore, Priority, Scene, SceneDefaults, SearchIndex, VaultAccess,
};
use pcontext_daemon::{serve_with_state, AppState};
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
    /// Initialize ~/.pcontext hub, starter scenes, and FTS5 index
    Init,

    /// Show hub overview, scenes, items, skills, inbox, vault status, and harness bindings
    Status,

    /// Inspect local environment, detect installed harnesses, and verify bindings
    Doctor,

    /// Manage context scenes (core, coding, life-admin, ...)
    Scene {
        #[command(subcommand)]
        action: SceneAction,
    },

    /// Manage L1 long-term memories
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

    /// Manage L0 encrypted vault (accounts, passwords, identity fields, ID photos)
    Vault {
        #[command(subcommand)]
        action: VaultAction,
    },

    /// Harvest & distill recent sessions across harnesses into Review Inbox (scrubs secrets first)
    Sync(SyncArgs),

    /// Review candidate memories/methodologies queued from harnesses
    Inbox {
        #[command(subcommand)]
        action: InboxAction,
    },

    /// Selectively attach PContext to a harness by scene (claude-code, codex, antigravity, dsh, or custom)
    Attach(AttachArgs),

    /// Cleanly detach PContext from a harness and remove managed artifacts
    Detach {
        /// Target harness id (e.g. claude-code, codex, antigravity, dsh)
        harness: String,
    },

    /// Re-compile and re-project all currently bound harnesses so they match latest context & skills
    Reapply,

    /// Run scoped stdio MCP server for a specific harness binding
    Mcp {
        /// Harness binding id
        #[arg(long)]
        binding: String,
    },

    /// Start the local loopback Rust daemon (127.0.0.1) serving API, SSE JIT approvals, and embedded Web UI
    Daemon {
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

    /// View immutable L0 Vault access audit trail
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
        id: String,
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
    },
}

#[derive(Debug, Subcommand)]
enum VaultAction {
    /// Initialize the encrypted L0 Vault using OS Keychain or a passphrase
    Init {
        #[arg(long)]
        keychain: bool,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// List non-sensitive metadata catalog of stored encrypted vault items
    List {
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Encrypt and store an account, identity record, or secret
    AddRecord {
        id: String,
        #[arg(long, value_enum, default_value_t = VaultKindArg::Identity)]
        kind: VaultKindArg,
        #[arg(long)]
        label: String,
        #[arg(long, value_delimiter = ',', default_value = "life-admin")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = VaultArg::AskEachTime)]
        policy: VaultArg,
        /// Key=value field pairs (repeatable, e.g. --field phone=138...)
        #[arg(long = "field")]
        fields: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Encrypt and store a binary identity/document image (ID card, passport, signature)
    AddAsset {
        id: String,
        file: PathBuf,
        #[arg(long)]
        label: String,
        #[arg(long, value_delimiter = ',', default_value = "life-admin")]
        scenes: Vec<String>,
        #[arg(long, value_enum, default_value_t = VaultArg::AskEachTime)]
        policy: VaultArg,
        #[arg(long = "field")]
        fields: Vec<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        passphrase: Option<String>,
    },
    /// Delete and zeroize a stored vault item
    Delete {
        id: String,
        #[arg(long)]
        passphrase: Option<String>,
    },
}

#[derive(Debug, Args)]
struct SyncArgs {
    /// Comma-separated harness ids (default: all detected harnesses)
    #[arg(long, value_delimiter = ',')]
    from: Vec<String>,
    /// Use offline deterministic extractor only (no LLM API calls)
    #[arg(long)]
    offline: bool,
    /// Preview extracted candidates without queuing into Inbox or updating cursors
    #[arg(long)]
    dry_run: bool,
    /// Max recent sessions to scan per harness
    #[arg(long, default_value_t = 20)]
    max_sessions: usize,
}

#[derive(Debug, Subcommand)]
enum InboxAction {
    List {
        #[arg(long)]
        all: bool,
    },
    Approve {
        id: String,
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<String>>,
    },
    Dismiss {
        id: String,
    },
}

#[derive(Debug, Args)]
struct AttachArgs {
    /// Target harness id: claude-code | codex | antigravity | dsh | <custom adapter.toml id>
    harness: String,
    /// Comma-separated scenes to mount (e.g. core,coding)
    #[arg(long, value_delimiter = ',', default_value = "core")]
    scenes: Vec<String>,
    /// Vault access policy for this binding
    #[arg(long, value_enum, default_value_t = VaultArg::Deny)]
    vault: VaultArg,
    /// Max static prompt tokens compiled into instructions (preserves existing binding setting if omitted)
    #[arg(long)]
    max_tokens: Option<usize>,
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
    Identity,
    Secret,
}

impl From<VaultKindArg> for VaultItemKind {
    fn from(k: VaultKindArg) -> Self {
        match k {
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
    match home_override {
        Some(path) => Ok(PContextStore::new(path)),
        None => Ok(PContextStore::open_default()?),
    }
}

fn parse_kv_fields(raw: &[String]) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for entry in raw {
        let Some((k, v)) = entry.split_once('=') else {
            bail!("invalid --field '{entry}': expected KEY=VALUE");
        };
        map.insert(k.trim().to_string(), v.to_string());
    }
    Ok(map)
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    let store = open_store(cli.home)?;

    match cli.command {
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
                println!("Starter scenes: core, coding, life-admin");
                println!("FTS5 index ready ({indexed} active items).");
            }
        }

        Commands::Status => {
            store.ensure_initialized()?;
            let scenes = store.list_scenes()?;
            let memories = store.list_context_items(Some(ContextKind::Memory))?;
            let methodologies = store.list_context_items(Some(ContextKind::Methodology))?;
            let skills = store.list_skills()?;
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
                        "scenes": scenes.len(),
                        "memories": memories.len(),
                        "methodologies": methodologies.len(),
                        "skills": skills.len(),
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
                    scenes.len(),
                    methodologies.len(),
                    memories.len(),
                    skills.len(),
                    inbox.len(),
                    if vault_init { "initialized" } else { "not initialized" }
                );
                println!("\nBindings:");
                if bindings.is_empty() {
                    println!("  (none — run `pcontext attach <harness> --scenes core,coding`)");
                } else {
                    for b in &bindings {
                        let sync_tag = compile_for_binding(&store, b)
                            .map(|c| {
                                if b.last_projected_fingerprint.as_deref()
                                    == Some(c.content_fingerprint.as_str())
                                {
                                    "synced"
                                } else {
                                    "out-of-sync (run `pcontext reapply`)"
                                }
                            })
                            .unwrap_or("unknown");
                        println!(
                            "  - {:<14} scenes=[{}]  vault={}  [{}]",
                            b.harness,
                            b.scenes.join(", "),
                            b.vault.policy,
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

            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "home": store.root(),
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
                        "not initialized (run `pcontext vault init`)"
                    }
                );
                for d in &detected {
                    let state = if d.installed { "FOUND" } else { "MISS " };
                    println!(
                        "[{state}] {:<12} ({}) {:?}",
                        d.id, d.display_name, d.detected_paths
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
                let path = store.save_scene(&scene)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&scene)?);
                } else {
                    println!("Saved scene '{id}' at {}", path.display());
                }
            }
            SceneAction::Delete { id } => {
                let deleted = store.delete_scene(&id)?;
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
                let path = store.save_context_item(&item)?;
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
                let path = store.save_context_item(&item)?;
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
            SkillAction::Adopt {
                name,
                scenes,
                all,
                overwrite,
            } => {
                store.ensure_initialized()?;
                let home_dir = resolve_home_dir()?;
                let registry = AdapterRegistry::load(&store, home_dir.clone(), current_bin_str())?;
                let discovered = scan_external_skills(&store, &registry, &home_dir);
                let selections: Vec<(PathBuf, Vec<String>)> = if all {
                    discovered
                        .into_iter()
                        .filter(|s| overwrite || !s.already_in_pcontext)
                        .map(|s| (s.source_dir, scenes.clone()))
                        .collect()
                } else if let Some(target_name) = name {
                    let found = discovered
                        .into_iter()
                        .find(|s| s.name == target_name)
                        .with_context(|| format!("external skill '{target_name}' not found"))?;
                    vec![(found.source_dir, scenes)]
                } else {
                    bail!("specify a skill name or pass --all");
                };
                let report = adopt_external_skills_with_options(
                    &store,
                    &registry,
                    &home_dir,
                    &selections,
                    overwrite,
                )?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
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
                let vault = if keychain {
                    VaultStore::init_with_keychain(&store)?
                } else {
                    let pass = passphrase
                        .or_else(|| std::env::var("PCONTEXT_VAULT_PASSPHRASE").ok())
                        .context("provide --passphrase <PASS>, --keychain, or set PCONTEXT_VAULT_PASSPHRASE")?;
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
                let vault = VaultStore::unlock_auto(&store, passphrase.as_deref())?;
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
                let vault = VaultStore::unlock_auto(&store, passphrase.as_deref())?;
                let kv = parse_kv_fields(&fields)?;
                let meta = vault.put_record(
                    &id,
                    kind.into(),
                    &label,
                    &scenes,
                    policy.into(),
                    kv,
                    notes,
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
                let vault = VaultStore::unlock_auto(&store, passphrase.as_deref())?;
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
            VaultAction::Delete { id, passphrase } => {
                let vault = VaultStore::unlock_auto(&store, passphrase.as_deref())?;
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

        Commands::Sync(args) => {
            store.ensure_initialized()?;
            let home_dir = resolve_home_dir()?;
            let registry = AdapterRegistry::load(&store, home_dir.clone(), current_bin_str())?;
            let opts = SyncOptions {
                harnesses: args.from,
                offline_only: args.offline,
                dry_run: args.dry_run,
                max_sessions_per_harness: args.max_sessions,
                llm_config: None,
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
                        "offline-heuristic"
                    },
                    args.dry_run
                );
                println!(
                    "  Harnesses scanned:  {}",
                    report.harnesses_scanned.join(", ")
                );
                println!("  Sessions scanned:   {}", report.sessions_scanned);
                println!("  Turns processed:    {}", report.turns_processed);
                println!("  Secrets scrubbed:   {}", report.secrets_scrubbed);
                println!("  Candidates queued:  {}", report.candidates_queued);
                println!("  Duplicates skipped: {}", report.duplicates_skipped);
                for w in &report.warnings {
                    println!("  [WARN] {w}");
                }
                if !report.candidates.is_empty() {
                    println!("\nReview Inbox additions:");
                    for c in &report.candidates {
                        println!("  - [{}] ({}) {}", c.kind, c.scenes.join(","), c.title);
                    }
                    println!("\nRun `pcontext inbox list` or `pcontext web` to review & approve.");
                }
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
            InboxAction::Approve { id, scenes } => {
                let item = store.approve_inbox_candidate(&id, scenes)?;
                let mut idx = SearchIndex::open_for_store(&store)?;
                idx.rebuild(&store)?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&item)?);
                } else {
                    println!(
                        "Approved '{}' into {}s (scenes: {}).",
                        item.id,
                        item.kind,
                        item.scenes.join(", ")
                    );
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

        Commands::Attach(args) => {
            store.ensure_initialized()?;
            let mut binding = store.get_binding(&args.harness).unwrap_or_else(|_| {
                HarnessBinding::new(args.harness.clone(), args.scenes.clone(), args.vault.into())
            });
            binding.scenes = args.scenes;
            binding.vault.policy = args.vault.into();
            if binding.vault.policy == VaultAccess::Deny {
                binding.vault.allowed_scenes.clear();
            } else if binding.vault.allowed_scenes.is_empty() {
                binding.vault.allowed_scenes = binding.scenes.clone();
            }
            if let Some(max_tok) = args.max_tokens {
                binding.projection.max_static_tokens = max_tok;
            }

            let compiled = compile_for_binding(&store, &binding)?;
            let registry = AdapterRegistry::load_default(&store)?;
            let plan = registry.plan_attach(&store, &binding, &compiled)?;

            if args.dry_run {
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
                            PlannedAction::SkipSkillConflict { name, path } => println!(
                                "  - Skip skill '{name}' (existing non-managed path: {})",
                                path.display()
                            ),
                            PlannedAction::RemoveStaleSkillLink { name, link_path } => {
                                println!("  - Prune stale skill '{name}': {}", link_path.display())
                            }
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

            binding.last_projected_fingerprint = Some(compiled.content_fingerprint.clone());
            binding.last_projected_at = Some(Utc::now());
            store.save_binding(&binding)?;
            let report = registry.attach(&store, &binding, &compiled)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Attached '{}' (scenes: [{}], vault: {})",
                    report.harness,
                    report.resolved_scenes.join(", "),
                    binding.vault.policy
                );
                if let Some(p) = &report.instructions_path {
                    println!("  Instructions: {}", p.display());
                }
                if !report.skills_linked.is_empty() {
                    println!("  Skills linked: {}", report.skills_linked.join(", "));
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
            let report = registry.detach(&store, &harness)?;
            store.delete_binding(&harness)?;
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
            for mut b in bindings {
                let compiled = compile_for_binding(&store, &b)?;
                registry.attach(&store, &b, &compiled)?;
                b.last_projected_fingerprint = Some(compiled.content_fingerprint);
                b.last_projected_at = Some(Utc::now());
                store.save_binding(&b)?;
                reprojected.push(b.harness);
            }
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "reprojected": reprojected,
                    }))?
                );
            } else if reprojected.is_empty() {
                println!("(no harnesses bound yet — run `pcontext attach <harness>`)");
            } else {
                println!(
                    "Re-projected {} harness(es): {}",
                    reprojected.len(),
                    reprojected.join(", ")
                );
            }
        }

        Commands::Mcp { binding } => {
            let mut server = McpServer::new(store, &binding)
                .with_context(|| format!("failed to start scoped MCP server for '{binding}'"))?;
            let stdin = io::stdin();
            let stdout = io::stdout();
            server.run_io(stdin.lock(), stdout.lock())?;
        }

        Commands::Daemon { host, port } => {
            store.ensure_initialized()?;
            let cfg = store.load_config()?;
            let host = host.unwrap_or(cfg.daemon_host);
            let port = port.unwrap_or(cfg.daemon_port);
            let addr: SocketAddr = format!("{host}:{port}").parse()?;
            let home_dir = resolve_home_dir()?;
            let state = AppState::new(store, home_dir, current_bin_str());
            let auth_url = format!("http://{addr}/auth?token={}", state.admin_token());
            println!("PContext daemon listening on http://{addr}");
            println!("Authenticated Web UI URL (one-click login):\n  {auth_url}");
            println!("Session token (keep private): {}", state.admin_token());
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve_with_state(state, addr))?;
        }

        Commands::Web { port, no_open } => {
            store.ensure_initialized()?;
            let cfg = store.load_config()?;
            let host = cfg.daemon_host;
            let port = port.unwrap_or(cfg.daemon_port);
            let addr: SocketAddr = format!("{host}:{port}").parse()?;
            let url = format!("http://{addr}");

            if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                println!("PContext daemon already running at {url}");
                println!("Tip: if prompted for a session token, open via PContext Menu Bar → 'Open Web UI in Browser', or paste the token from your running `pcontext daemon` terminal.");
                if !no_open {
                    open_in_browser(&url);
                }
                return Ok(());
            }

            let home_dir = resolve_home_dir()?;
            let state = AppState::new(store, home_dir, current_bin_str());
            let auth_url = format!("{url}/auth?token={}", state.admin_token());
            println!("Starting PContext Web UI at {url}");
            println!("Authenticated URL: {auth_url}");
            if !no_open {
                let open_url = auth_url.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(400));
                    open_in_browser(&open_url);
                });
            }
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve_with_state(state, addr))?;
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
            for w in workspaces {
                if !cfg.workspace_roots.contains(&w) {
                    cfg.workspace_roots.push(w);
                }
            }
            let home_dir = resolve_home_dir()?;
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
