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
        detect_paths: vec!["~/.gemini".to_string()],
        instructions: Some(InstructionsSpec {
            path: "~/.gemini/GEMINI.md".to_string(),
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
    const SHARED: &str = "~/.cline/data/settings/cline_mcp_settings.json";
    let legacy = if cfg!(target_os = "macos") {
        "~/Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else if cfg!(windows) {
        "~/AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else {
        "~/.config/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    };
    let exists = |s: &str| crate::surgical::expand_home(s, home).is_file();
    let cline_path = if !exists(SHARED) && exists(legacy) {
        legacy
    } else {
        SHARED
    };
    vec![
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
                path: "~/.config/opencode/opencode.json".to_string(),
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
    ]
}
