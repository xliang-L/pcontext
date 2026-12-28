use crate::types::{
    AdapterSpec, ConfigFormat, HarvestSpec, InstructionMode, InstructionsSpec, McpConfigSpec,
    SkillsSpec,
};

/// Tier-1 built-in harness specifications:
/// Claude Code, Codex, Antigravity, and DeepSeek Harness (`dsh`).
pub fn builtin_specs() -> Vec<AdapterSpec> {
    vec![
        claude_code_spec(),
        codex_spec(),
        antigravity_spec(),
        dsh_spec(),
    ]
}

pub fn claude_code_spec() -> AdapterSpec {
    AdapterSpec {
        id: "claude-code".to_string(),
        display_name: "Claude Code".to_string(),
        detect_paths: vec!["~/.claude".to_string()],
        instructions: Some(InstructionsSpec {
            path: "~/.claude/CLAUDE.md".to_string(),
            mode: InstructionMode::ManagedFence,
        }),
        skills: Some(SkillsSpec {
            dir: "~/.claude/skills".to_string(),
        }),
        mcp: Some(McpConfigSpec {
            path: "~/.claude.json".to_string(),
            format: ConfigFormat::Json,
            key_path: "mcpServers.pcontext".to_string(),
            include_transport_field: false,
        }),
        harvest: Some(HarvestSpec {
            globs: vec![
                "~/.claude/projects/**/*.jsonl".to_string(),
                "~/.claude/sessions/**/*.jsonl".to_string(),
            ],
            compression: "none".to_string(),
            format: "jsonl".to_string(),
        }),
    }
}

pub fn codex_spec() -> AdapterSpec {
    AdapterSpec {
        id: "codex".to_string(),
        display_name: "Codex".to_string(),
        detect_paths: vec!["~/.codex".to_string()],
        instructions: Some(InstructionsSpec {
            path: "~/.codex/AGENTS.md".to_string(),
            mode: InstructionMode::ManagedFence,
        }),
        skills: Some(SkillsSpec {
            dir: "~/.codex/skills".to_string(),
        }),
        mcp: Some(McpConfigSpec {
            path: "~/.codex/config.toml".to_string(),
            format: ConfigFormat::Toml,
            key_path: "mcp_servers.pcontext".to_string(),
            include_transport_field: false,
        }),
        harvest: Some(HarvestSpec {
            globs: vec![
                "~/.codex/sessions/**/*.jsonl".to_string(),
                "~/.codex/archived_sessions/**/*.jsonl".to_string(),
            ],
            compression: "none".to_string(),
            format: "jsonl".to_string(),
        }),
    }
}

pub fn antigravity_spec() -> AdapterSpec {
    AdapterSpec {
        id: "antigravity".to_string(),
        display_name: "Antigravity".to_string(),
        detect_paths: vec!["~/.gemini/antigravity".into(), "~/.gemini/antigravity-cli".into(), "~/.gemini/config".into()],
        instructions: Some(InstructionsSpec {
            path: "~/.gemini/config/AGENTS.md".to_string(),
            mode: InstructionMode::ManagedFence,
        }),
        skills: Some(SkillsSpec {
            dir: "~/.gemini/config/skills".to_string(),
        }),
        mcp: Some(McpConfigSpec {
            path: "~/.gemini/config/mcp_config.json".to_string(),
            format: ConfigFormat::Json,
            key_path: "mcpServers.pcontext".to_string(),
            include_transport_field: false,
        }),
        harvest: Some(HarvestSpec {
            globs: vec![
                "~/.gemini/antigravity/brain/**/.system_generated/logs/transcript.jsonl"
                    .to_string(),
                "~/.t3/userdata/providers/antigravity/*/antigravity-acp/brain/*/.system_generated/logs/transcript.jsonl"
                    .to_string(),
            ],
            compression: "none".to_string(),
            format: "jsonl".to_string(),
        }),
    }
}

pub fn dsh_spec() -> AdapterSpec {
    AdapterSpec {
        id: "dsh".to_string(),
        display_name: "DeepSeek Harness (dsh)".to_string(),
        detect_paths: vec!["~/.dsh".to_string()],
        instructions: Some(InstructionsSpec {
            path: "~/.dsh/skills/pcontext-core/SKILL.md".to_string(),
            mode: InstructionMode::SkillBundle,
        }),
        skills: Some(SkillsSpec {
            dir: "~/.dsh/skills".to_string(),
        }),
        mcp: Some(McpConfigSpec {
            path: "~/.dsh/cordis.patch.yml".to_string(),
            format: ConfigFormat::Yaml,
            key_path: crate::dsh::KEY.to_string(),
            include_transport_field: true,
        }),
        harvest: Some(HarvestSpec {
            globs: vec!["~/.dsh/sessions/*/*".to_string()],
            compression: "zstd".to_string(),
            format: "jsonl".to_string(),
        }),
    }
}

/// One-click declarative adapter presets for popular AI coding harnesses beyond Tier-1 built-ins.
pub fn harness_templates() -> Vec<AdapterSpec> {
    harness_templates_for_home(
        dirs::home_dir()
            .as_deref()
            .unwrap_or(std::path::Path::new(".")),
    )
}

pub fn harness_templates_for_home(home: &std::path::Path) -> Vec<AdapterSpec> {
    let cline_path = select_mcp_path("cline", home);
    let mut presets = vec![
        AdapterSpec {
            id: "cursor".to_string(),
            display_name: "Cursor".to_string(),
            detect_paths: vec!["~/.cursor".to_string()],
            // Cursor reads AGENTS.md at project scope. Global user rules live in its settings.
            instructions: None,
            skills: Some(SkillsSpec {
                dir: "~/.cursor/skills".to_string(),
            }),
            mcp: Some(McpConfigSpec {
                path: "~/.cursor/mcp.json".to_string(),
                format: ConfigFormat::Json,
                key_path: "mcpServers.pcontext".to_string(),
                include_transport_field: false,
            }),
            harvest: None,
        },
        AdapterSpec {
            id: "windsurf".to_string(),
            display_name: "Windsurf".to_string(),
            detect_paths: vec!["~/.codeium/windsurf".to_string()],
            instructions: Some(InstructionsSpec {
                path: "~/.codeium/windsurf/memories/global_rules.md".to_string(),
                mode: InstructionMode::ManagedFence,
            }),
            skills: Some(SkillsSpec {
                dir: "~/.codeium/windsurf/skills".to_string(),
            }),
            mcp: Some(McpConfigSpec {
                path: "~/.codeium/windsurf/mcp_config.json".to_string(),
                format: ConfigFormat::Json,
                key_path: "mcpServers.pcontext".to_string(),
                include_transport_field: false,
            }),
            harvest: None,
        },
        AdapterSpec {
            id: "opencode".to_string(),
            display_name: "OpenCode".to_string(),
            detect_paths: vec!["~/.config/opencode".to_string()],
            instructions: Some(InstructionsSpec {
                path: "~/.config/opencode/AGENTS.md".to_string(),
                mode: InstructionMode::ManagedFence,
            }),
            skills: Some(SkillsSpec {
                dir: "~/.config/opencode/skills".to_string(),
            }),
            mcp: Some(McpConfigSpec {
                path: select_mcp_path("opencode", home).into(),
                format: ConfigFormat::Json,
                key_path: "mcp.pcontext".to_string(),
                include_transport_field: false,
            }),
            harvest: None,
        },
        AdapterSpec {
            id: "cline".to_string(),
            display_name: "Cline".to_string(),
            detect_paths: vec!["~/.cline".to_string(), cline_path.to_string()],
            instructions: Some(InstructionsSpec {
                path: "~/.cline/rules/pcontext.md".to_string(),
                mode: InstructionMode::ManagedFence,
            }),
            skills: Some(SkillsSpec {
                dir: "~/.cline/skills".to_string(),
            }),
            mcp: Some(McpConfigSpec {
                path: cline_path.to_string(),
                format: ConfigFormat::Json,
                key_path: "mcpServers.pcontext".to_string(),
                include_transport_field: false,
            }),
            harvest: None,
        },
        AdapterSpec {
            id: "copilot".to_string(),
            display_name: "GitHub Copilot CLI".to_string(),
            detect_paths: vec!["~/.copilot".to_string()],
            instructions: Some(InstructionsSpec {
                path: "~/.copilot/copilot-instructions.md".to_string(),
                mode: InstructionMode::ManagedFence,
            }),
            skills: Some(SkillsSpec {
                dir: "~/.copilot/skills".to_string(),
            }),
            mcp: Some(McpConfigSpec {
                path: "~/.copilot/mcp-config.json".to_string(),
                format: ConfigFormat::Json,
                key_path: "mcpServers.pcontext".to_string(),
                include_transport_field: false,
            }),
            harvest: None,
        },
    ];
    presets.extend(agent_clients());
    presets.extend(crate::cc_clients::specs(home));
    presets.extend(crate::editor_clients::specs(home));
    for preset in &mut presets {
        preset.harvest = session_source(&preset.id);
    }
    presets.sort_by_key(|p| p.display_name.to_ascii_lowercase());
    presets
}

fn agent_clients() -> Vec<AdapterSpec> {
    let desktop = if cfg!(target_os = "macos") {
        "~/Library/Application Support/Claude"
    } else if cfg!(windows) {
        "~/AppData/Roaming/Claude"
    } else {
        "~/.config/Claude"
    };
    let hermes = if cfg!(windows) {
        "~/AppData/Local/hermes"
    } else {
        "~/.hermes"
    };
    let mut specs = Vec::new();
    for (id, name, root, instructions, config, key) in [
        (
            "claude-desktop",
            "Claude Desktop",
            desktop,
            None,
            "claude_desktop_config.json",
            "mcpServers",
        ),
        (
            "gemini",
            "Gemini CLI",
            "~/.gemini",
            Some("GEMINI.md"),
            "settings.json",
            "mcpServers",
        ),
        (
            "grokbuild",
            "Grok Build",
            "~/.grok",
            Some("AGENTS.md"),
            "config.toml",
            "mcp_servers",
        ),
        (
            "openclaw",
            "OpenClaw",
            "~/.openclaw",
            Some("workspace/AGENTS.md"),
            "openclaw.json",
            "mcp.servers",
        ),
        (
            "hermes",
            "Hermes Agent",
            hermes,
            Some("SOUL.md"),
            "config.yaml",
            "mcp_servers",
        ),
        (
            "pi",
            "Pi",
            "~/.pi/agent",
            Some("AGENTS.md"),
            "mcp.json",
            "mcpServers",
        ),
        (
            "omp",
            "Oh My Pi",
            "~/.omp/agent",
            Some("AGENTS.md"),
            "mcp.json",
            "mcpServers",
        ),
    ] {
        let detect_paths = if id == "gemini" {
            // Antigravity also creates ~/.gemini. Look for CLI-specific state.
            [
                "settings.json",
                "tmp",
                "skills",
                "GEMINI.md",
                "oauth_creds.json",
            ]
            .map(|file| format!("{root}/{file}"))
            .to_vec()
        } else {
            vec![root.to_owned()]
        };
        specs.push(AdapterSpec {
            id: id.into(),
            display_name: name.into(),
            detect_paths,
            instructions: instructions.map(|file| InstructionsSpec {
                path: format!("{root}/{file}"),
                mode: InstructionMode::ManagedFence,
            }),
            skills: (id != "claude-desktop").then(|| SkillsSpec {
                dir: format!("{root}/skills"),
            }),
            mcp: Some(McpConfigSpec {
                path: format!("{root}/{config}"),
                format: match id {
                    "grokbuild" => ConfigFormat::Toml,
                    "hermes" => ConfigFormat::Yaml,
                    _ => ConfigFormat::Json,
                },
                key_path: format!("{key}.pcontext"),
                include_transport_field: false,
            }),
            harvest: None,
        });
    }
    specs
}

fn session_source(id: &str) -> Option<HarvestSpec> {
    let globs: &[&str] = match id {
        "pi" => &["~/.pi/agent/sessions/*/*.jsonl"],
        "omp" => &["~/.omp/agent/sessions/*/*.jsonl"],
        "stepcode" => &["~/.stepcode/agent/sessions/*/*.jsonl"],
        "openclaw" => &["~/.openclaw/agents/*/sessions/*.jsonl"],
        "kimi" => &["~/.kimi-code/sessions/*/*/agents/main/wire.jsonl"],
        "kimi-cli" => &["~/.kimi/sessions/*/*/context.jsonl"],
        "gemini" => &[
            "~/.gemini/tmp/*/chats/session-*.jsonl",
            "~/.gemini/tmp/*/chats/session-*.json",
        ],
        "copilot" => &["~/.copilot/session-state/*/events.jsonl"],
        "grokbuild" => &[
            "~/.grok/sessions/**/chat_history.jsonl",
            "~/.grok/archived_sessions/**/chat_history.jsonl",
        ],
        "hermes" if cfg!(windows) => &["~/AppData/Local/hermes/sessions/*.jsonl"],
        "hermes" => &["~/.hermes/sessions/*.jsonl"],
        "codebuddy" => &["~/.codebuddy/projects/*/*.jsonl"],
        "workbuddy" => &["~/.workbuddy/projects/*/*.jsonl"],
        "workbuddy-ai" => &["~/.workbuddy-ai/projects/*/*.jsonl"],
        "qoder" => &["~/.qoder/projects/*/*.jsonl"],
        "qoder-cn" => &["~/.qoder-cn/projects/*/*.jsonl"],
        "qwen" | "qwen-code" => &["~/.qwen/projects/*/chats/*.jsonl"],
        "cline" => &["~/.cline/data/sessions/*/*.messages.json"],
        _ => return None,
    };
    Some(HarvestSpec {
        globs: globs.iter().map(|s| s.to_string()).collect(),
        compression: "none".into(),
        format: match id {
            "gemini" => "gemini",
            "cline" => "json",
            _ => "jsonl",
        }
        .into(),
    })
}

pub(crate) fn mcp_candidates(id: &str) -> &'static [&'static str] {
    const SHARED: &str = "~/.cline/data/settings/cline_mcp_settings.json";
    const LEGACY: &str = if cfg!(target_os = "macos") {
        "~/Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else if cfg!(windows) {
        "~/AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else {
        "~/.config/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    };
    match id {
        "cline" => &[SHARED, LEGACY],
        "codebuddy" => &[
            "~/.codebuddy/.mcp.json",
            "~/.codebuddy/mcp.json",
            "~/.codebuddy.json",
        ],
        "opencode" => &[
            "~/.config/opencode/opencode.jsonc",
            "~/.config/opencode/opencode.json",
        ],
        "kilo" => &["~/.config/kilo/kilo.jsonc", "~/.config/kilo/kilo.json"],
        "codearts" => &[
            "~/.codeartsdoer/codearts_cli.jsonc",
            "~/.codeartsdoer/codearts_cli.json",
        ],
        _ => &[],
    }
}

pub(crate) fn select_mcp_path(id: &str, home: &std::path::Path) -> &'static str {
    let candidates = mcp_candidates(id);
    candidates
        .iter()
        .copied()
        .find(|p| crate::surgical::expand_home(p, home).is_file())
        .unwrap_or_else(|| {
            if id == "opencode" {
                candidates[1]
            } else {
                candidates[0]
            }
        })
}
