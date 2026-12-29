use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Validate a safe identifier/slug used in filenames and TOML keys.
pub fn validate_id(id: &str) -> Result<()> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if !valid {
        return Err(CoreError::InvalidId(id.to_string()));
    }
    Ok(())
}

/// Convert freeform text (ASCII or Unicode/CJK) into a deterministic, valid lowercase slug.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 44 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty()
        || input.chars().any(|c| !c.is_ascii() && c.is_alphanumeric())
        || input.len() > 44
    {
        // Deterministic 64-bit FNV-1a hash for non-ASCII (e.g. Chinese) titles:
        // prevents same-second timestamp collisions while preserving deduplication.
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in input.trim().as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let prefix = if trimmed.is_empty() {
            "u"
        } else {
            trimmed.as_str()
        };
        format!("{prefix}-{hash:016x}")
    } else {
        trimmed
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelSource {
    #[default]
    Api,
    Codex,
    ClaudeCode,
    Antigravity,
}

impl ModelSource {
    pub const CLI: [Self; 3] = [Self::Codex, Self::ClaudeCode, Self::Antigravity];

    pub fn for_harness(id: &str) -> Option<Self> {
        Self::CLI.into_iter().find(|p| p.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Api => "API",
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::Antigravity => "Antigravity",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
            Self::Antigravity => "antigravity",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistillSettings {
    #[serde(default)]
    pub provider: ModelSource,
    /// Native generation follows the saved mount, including its scene limits.
    /// Legacy standalone CLI settings keep their original behavior.
    #[serde(default)]
    pub via_binding: bool,
    /// Keep the API endpoint / key and the CLI model choice independent.
    #[serde(default)]
    pub cli_model: String,
    /// Existing API profiles must not start incurring extra calls on upgrade.
    #[serde(default)]
    pub semantic_review: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_distill_base_url")]
    pub base_url: String,
    #[serde(default = "default_distill_model")]
    pub model: String,
    #[serde(default = "default_distill_api_key_env")]
    pub api_key_env: String,
    /// Opaque reference only. Credential material is stored by the OS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keychain_id: Option<String>,
    #[serde(default)]
    pub auto_sync_interval_minutes: u64,
}

fn default_distill_base_url() -> String {
    "https://api.deepseek.com/v1".to_string()
}

fn default_distill_model() -> String {
    "deepseek-chat".to_string()
}

fn default_distill_api_key_env() -> String {
    "DEEPSEEK_API_KEY".to_string()
}

impl DistillSettings {
    pub fn destination(&self) -> (&str, &str) {
        match self.provider {
            ModelSource::Api => (&self.base_url, &self.model),
            ModelSource::Codex if self.via_binding => ("harness://codex", &self.cli_model),
            ModelSource::ClaudeCode if self.via_binding => {
                ("harness://claude-code", &self.cli_model)
            }
            ModelSource::Antigravity if self.via_binding => {
                ("harness://antigravity", &self.cli_model)
            }
            ModelSource::Antigravity => ("cli://antigravity", &self.cli_model),
            ModelSource::Codex => ("cli://codex", &self.cli_model),
            ModelSource::ClaudeCode => ("cli://claude-code", &self.cli_model),
        }
    }
}

impl Default for DistillSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: ModelSource::Api,
            via_binding: false,
            cli_model: String::new(),
            semantic_review: false,
            base_url: default_distill_base_url(),
            model: default_distill_model(),
            api_key_env: default_distill_api_key_env(),
            keychain_id: None,
            auto_sync_interval_minutes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectBinding {
    pub path: PathBuf,
    pub scenes: Vec<String>,
    #[serde(default = "default_max_static_tokens")]
    pub max_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubConfig {
    pub version: u32,
    pub daemon_host: String,
    pub daemon_port: u16,
    #[serde(default = "default_core_scene")]
    pub default_scene: String,
    #[serde(default)]
    pub distill: DistillSettings,
    /// Workspace root directories scanned for project-level AGENTS.md / CLAUDE.md / GEMINI.md files.
    #[serde(default)]
    pub workspace_roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectBinding>,
    /// Idle minutes before automatically locking an unlocked L0 Vault (0 disables auto-lock).
    #[serde(default = "default_vault_auto_lock_minutes")]
    pub vault_auto_lock_minutes: u64,
    /// Automatically re-project all bound harnesses whenever canonical context/skills/scenes change.
    #[serde(default)]
    pub auto_reproject: bool,
}

fn default_core_scene() -> String {
    "core".to_string()
}

fn default_vault_auto_lock_minutes() -> u64 {
    15
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            version: 1,
            daemon_host: "127.0.0.1".to_string(),
            daemon_port: 4720,
            default_scene: default_core_scene(),
            distill: DistillSettings::default(),
            workspace_roots: Vec::new(),
            projects: Vec::new(),
            vault_auto_lock_minutes: default_vault_auto_lock_minutes(),
            auto_reproject: false,
        }
    }
}

/// Ordered from least to most access. Intersect independent limits with min().
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum VaultAccess {
    #[default]
    Deny,
    MetadataOnly,
    AskEachTime,
}

impl std::fmt::Display for VaultAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultAccess::Deny => write!(f, "deny"),
            VaultAccess::MetadataOnly => write!(f, "metadata-only"),
            VaultAccess::AskEachTime => write!(f, "ask-each-time"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum WritePolicy {
    ReadOnly,
    #[default]
    Propose,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SceneDefaults {
    #[serde(default)]
    pub vault_access: VaultAccess,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scene {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inherits: Vec<String>,
    #[serde(default = "default_scene_token_budget")]
    pub token_budget: usize,
    #[serde(default)]
    pub defaults: SceneDefaults,
}

fn default_scene_token_budget() -> usize {
    1800
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContextKind {
    Memory,
    Methodology,
}

impl std::fmt::Display for ContextKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContextKind::Memory => write!(f, "memory"),
            ContextKind::Methodology => write!(f, "methodology"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Priority {
    Critical = 0,
    High = 1,
    #[default]
    Normal = 2,
    Low = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ItemStatus {
    #[default]
    Active,
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemSource {
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extracted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextItem {
    #[serde(default, skip_serializing_if = "crate::Guidance::is_empty")]
    pub guidance: crate::Guidance,
    pub id: String,
    pub kind: ContextKind,
    pub title: String,
    #[serde(default)]
    pub scenes: Vec<String>,
    #[serde(default)]
    pub priority: Priority,
    #[serde(default = "default_confidence")]
    pub confidence: f32,
    #[serde(default)]
    pub status: ItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ItemSource>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip)]
    pub body: String,
}

fn default_confidence() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillMeta {
    #[serde(default, skip_serializing_if = "crate::Guidance::is_empty")]
    pub guidance: crate::Guidance,
    pub name: String,
    pub description: String,
    pub scenes: Vec<String>,
    pub dir: PathBuf,
    pub skill_md_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectionConfig {
    #[serde(default = "default_true")]
    pub static_instructions: bool,
    #[serde(default = "default_true")]
    pub skills: bool,
    #[serde(default = "default_true")]
    pub mcp: bool,
    #[serde(default = "default_max_static_tokens")]
    pub max_static_tokens: usize,
}

fn default_true() -> bool {
    true
}

fn default_max_static_tokens() -> usize {
    2400
}

impl Default for ProjectionConfig {
    fn default() -> Self {
        Self {
            static_instructions: true,
            skills: true,
            mcp: true,
            max_static_tokens: default_max_static_tokens(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultBindingPolicy {
    #[serde(default)]
    pub policy: VaultAccess,
    #[serde(default)]
    pub allowed_scenes: Vec<String>,
    #[serde(default = "default_ephemeral_ttl")]
    pub ephemeral_ttl_seconds: u64,
}

fn default_ephemeral_ttl() -> u64 {
    60
}

impl Default for VaultBindingPolicy {
    fn default() -> Self {
        Self {
            policy: VaultAccess::Deny,
            allowed_scenes: Vec::new(),
            ephemeral_ttl_seconds: default_ephemeral_ttl(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_scrub_secrets: bool,
}

impl Default for HarvestConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_scrub_secrets: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessBinding {
    /// Event hooks are opt-in per host. Learning can never be enabled by an upgrade.
    #[serde(default)]
    pub recall: bool,
    #[serde(default)]
    pub learn_workflows: bool,
    #[serde(default)]
    pub hooks_created: bool,
    /// Preserve pre-existing empty JSON containers when the last handler is removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks_empty: Vec<String>,
    pub harness: String,
    #[serde(default = "default_profile")]
    pub profile: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scenes: Vec<String>,
    #[serde(default)]
    pub write_policy: WritePolicy,
    #[serde(default)]
    pub projection: ProjectionConfig,
    #[serde(default)]
    pub vault: VaultBindingPolicy,
    #[serde(default)]
    pub harvest: HarvestConfig,
    /// Content fingerprint of the last compiled projection written to this harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_projected_fingerprint: Option<String>,
    /// Absolute CLI or desktop launcher used by the last successful projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_projected_command: Option<String>,
    /// A preset may support several config filenames. Preserve its initial target until detach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_projected_mcp_path: Option<String>,
    /// UTC timestamp when this harness was last projected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_projected_at: Option<DateTime<Utc>>,
}

fn default_profile() -> String {
    "default".to_string()
}

impl HarnessBinding {
    /// Changing ordinary mounts must not resurrect a revoked private grant.
    /// Only the initial opt-in or an explicit list can grant new scenes.
    pub fn set_scene_scope(
        &mut self,
        scenes: Vec<String>,
        policy: VaultAccess,
        allowed: Option<Vec<String>>,
    ) {
        if policy == VaultAccess::Deny {
            self.vault.allowed_scenes.clear();
        } else if let Some(allowed) = allowed {
            self.vault.allowed_scenes = allowed;
        } else if self.vault.policy == VaultAccess::Deny {
            self.vault.allowed_scenes = scenes.clone();
        }
        self.vault.allowed_scenes.retain(|id| scenes.contains(id));
        self.scenes = scenes;
        self.vault.policy = policy;
    }

    pub fn new(harness: impl Into<String>, scenes: Vec<String>, vault: VaultAccess) -> Self {
        let allowed_scenes = match vault {
            VaultAccess::Deny => Vec::new(),
            VaultAccess::MetadataOnly | VaultAccess::AskEachTime => scenes.clone(),
        };
        Self {
            recall: false,
            learn_workflows: false,
            hooks_created: false,
            hooks_empty: Vec::new(),
            harness: harness.into(),
            profile: default_profile(),
            enabled: true,
            scenes,
            write_policy: WritePolicy::Propose,
            projection: ProjectionConfig::default(),
            vault: VaultBindingPolicy {
                policy: vault,
                allowed_scenes,
                ephemeral_ttl_seconds: default_ephemeral_ttl(),
            },
            harvest: HarvestConfig::default(),
            last_projected_fingerprint: None,
            last_projected_at: None,
            last_projected_command: None,
            last_projected_mcp_path: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum CandidateStatus {
    #[default]
    Pending,
    Approved,
    Dismissed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxCandidate {
    #[serde(default, skip_serializing_if = "crate::Guidance::is_empty")]
    pub guidance: crate::Guidance,
    pub id: String,
    pub kind: ContextKind,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub scenes: Vec<String>,
    #[serde(default)]
    pub priority: Priority,
    pub proposed_by: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub status: CandidateStatus,
    /// Optional suggested L3 skill slug when this candidate represents a reusable Skill workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_name: Option<String>,
    /// True when emitted by secret scrubber as a prompt to store credentials safely in L0 Vault.
    #[serde(default)]
    pub is_vault_hint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_model: Option<String>,
}
