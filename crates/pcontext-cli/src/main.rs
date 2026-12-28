use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use pcontext_adapters::{AdapterRegistry, PlannedAction};
use pcontext_core::{
    compile_for_binding, new_context_item, slugify, ContextKind, HarnessBinding, PContextStore,
    Priority, Scene, SceneDefaults, SearchIndex, VaultAccess,
};
use pcontext_mcp::McpServer;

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

    /// Show hub overview, scenes, items, skills, inbox, and harness bindings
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

    /// Run scoped stdio MCP server for a specific harness binding
    Mcp {
        /// Harness binding id
        #[arg(long)]
        binding: String,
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
}

#[derive(Debug, Subcommand)]
enum MemoryAction {
    List,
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
    List,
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
}

#[derive(Debug, Subcommand)]
enum SkillAction {
    List,
    Add {
        name: String,
        #[arg(long)]
        description: String,
        #[arg(long, value_delimiter = ',', default_value = "core")]
        scenes: Vec<String>,
        #[arg(long)]
        body: String,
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
    /// Max static prompt tokens compiled into instructions
    #[arg(long, default_value_t = 2400)]
    max_tokens: usize,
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
                        "bindings": bindings,
                        "detected_harnesses": detected,
                    }))?
                );
            } else {
                println!("PContext Hub: {}", store.root().display());
                println!(
                    "Assets: {} scenes · {} methodologies · {} memories · {} skills · {} pending inbox",
                    scenes.len(),
                    methodologies.len(),
                    memories.len(),
                    skills.len(),
                    inbox.len()
                );
                println!("\nBindings:");
                if bindings.is_empty() {
                    println!("  (none — run `pcontext attach <harness> --scenes core,coding`)");
                } else {
                    for b in &bindings {
                        println!(
                            "  - {:<14} scenes=[{}]  vault={}",
                            b.harness,
                            b.scenes.join(", "),
                            b.vault.policy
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
                if !initialized {
                    println!("     Run `pcontext init` to create the hub.");
                }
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
        },

        Commands::Memory { action } => match action {
            MemoryAction::List => {
                let items = store.list_context_items(Some(ContextKind::Memory))?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(no memories yet)");
                } else {
                    for i in items {
                        println!(
                            "- {:<24} [{}] ({:?}) {}",
                            i.id,
                            i.scenes.join(","),
                            i.priority,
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
                idx.rebuild(&store)?;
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
            MethodologyAction::List => {
                let items = store.list_context_items(Some(ContextKind::Methodology))?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&items)?);
                } else if items.is_empty() {
                    println!("(no methodologies yet)");
                } else {
                    for i in items {
                        println!(
                            "- {:<24} [{}] ({:?}) {}",
                            i.id,
                            i.scenes.join(","),
                            i.priority,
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
        },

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
            let mut binding =
                HarnessBinding::new(args.harness.clone(), args.scenes, args.vault.into());
            binding.projection.max_static_tokens = args.max_tokens;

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

        Commands::Mcp { binding } => {
            let mut server = McpServer::new(store, &binding)
                .with_context(|| format!("failed to start scoped MCP server for '{binding}'"))?;
            let stdin = io::stdin();
            let stdout = io::stdout();
            server.run_io(stdin.lock(), stdout.lock())?;
        }
    }

    Ok(())
}
