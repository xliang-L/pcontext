use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AdapterSource {
    BuiltIn,
    Preset,
    Declarative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstructionMode {
    ManagedFence,
    SkillBundle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstructionsSpec {
    pub path: String,
    #[serde(default = "default_instruction_mode")]
    pub mode: InstructionMode,
}

fn default_instruction_mode() -> InstructionMode {
    InstructionMode::ManagedFence
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsSpec {
    pub dir: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigFormat {
    Json,
    Toml,
    Yaml,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfigSpec {
    pub path: String,
    pub format: ConfigFormat,
    /// Dot-separated key path in TOML, e.g. "mcpServers.pcontext" or "mcp.servers.pcontext".
    pub key_path: String,
    #[serde(default)]
    pub include_transport_field: bool,
}

impl McpConfigSpec {
    pub fn key_segments(&self) -> Vec<String> {
        // Amp uses one literal dotted setting name, not two nested objects.
        if self.key_path == "amp.mcpServers.pcontext" {
            return vec!["amp.mcpServers".into(), "pcontext".into()];
        }
        self.key_path
            .split('.')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestSpec {
    #[serde(default)]
    pub globs: Vec<String>,
    #[serde(default = "default_compression")]
    pub compression: String,
    #[serde(default = "default_harvest_format")]
    pub format: String,
}

fn default_compression() -> String {
    "none".to_string()
}

fn default_harvest_format() -> String {
    "jsonl".to_string()
}

/// Unified specification shared by both Tier-1 built-in harnesses and user `adapter.toml` definitions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterSpec {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub detect_paths: Vec<String>,
    #[serde(default)]
    pub instructions: Option<InstructionsSpec>,
    #[serde(default)]
    pub skills: Option<SkillsSpec>,
    #[serde(default)]
    pub mcp: Option<McpConfigSpec>,
    #[serde(default)]
    pub harvest: Option<HarvestSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessDetection {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
    pub detected_paths: Vec<PathBuf>,
    pub source: AdapterSource,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PlannedAction {
    UpdateHooks {
        path: PathBuf,
        recall: bool,
        learn_workflows: bool,
    },
    UpdateInstructions {
        path: PathBuf,
        mode: InstructionMode,
        estimated_tokens: usize,
    },
    LinkSkill {
        name: String,
        link_path: PathBuf,
        target: PathBuf,
    },
    ReuseSkill {
        name: String,
        path: PathBuf,
    },
    SkipSkillConflict {
        name: String,
        path: PathBuf,
    },
    RemoveStaleSkillLink {
        name: String,
        link_path: PathBuf,
    },
    RemoveLegacyInstructions {
        path: PathBuf,
    },
    RemoveLegacyMcp {
        path: PathBuf,
    },
    UpsertMcpConfig {
        path: PathBuf,
        format: ConfigFormat,
        key_path: String,
        command: String,
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachPlan {
    pub harness: String,
    pub display_name: String,
    pub resolved_scenes: Vec<String>,
    pub estimated_tokens: usize,
    pub actions: Vec<PlannedAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachReport {
    pub harness: String,
    pub resolved_scenes: Vec<String>,
    pub backups_created: Vec<PathBuf>,
    pub instructions_path: Option<PathBuf>,
    pub skills_linked: Vec<String>,
    #[serde(default)]
    pub skills_reused: Vec<String>,
    pub skills_skipped_conflicts: Vec<String>,
    pub stale_skills_removed: Vec<String>,
    pub mcp_config_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetachReport {
    pub harness: String,
    pub backups_created: Vec<PathBuf>,
    pub instructions_cleaned: bool,
    pub skills_removed: Vec<String>,
    pub mcp_removed: bool,
}
