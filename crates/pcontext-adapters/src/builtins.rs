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
            path: "~/.gemini/antigravity/mcp_config.json".to_string(),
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
            key_path: "mcp.servers.pcontext".to_string(),
            include_transport_field: true,
        }),
        harvest: Some(HarvestSpec {
            globs: vec!["~/.dsh/sessions/*/*".to_string()],
            compression: "zstd".to_string(),
            format: "jsonl".to_string(),
        }),
    }
}
