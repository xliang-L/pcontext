use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OverviewCounts {
    pub scenes: usize,
    pub memories: usize,
    pub methodologies: usize,
    pub skills: usize,
    pub pending_inbox: usize,
    pub bindings: usize,
    #[serde(default)]
    pub out_of_sync: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HarnessDto {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProjectionConfigDto {
    pub static_instructions: bool,
    #[serde(default = "default_max_tokens")]
    pub max_static_tokens: usize,
}

fn default_max_tokens() -> usize {
    2400
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct VaultPolicyDto {
    #[serde(default)]
    pub policy: String,
    #[serde(default)]
    pub allowed_scenes: Vec<String>,
    #[serde(default = "default_ttl")]
    pub ephemeral_ttl_seconds: u64,
}

fn default_ttl() -> u64 {
    60
}

#[derive(Debug, Clone, Deserialize)]
pub struct BindingDto {
    pub enabled: bool,
    pub last_projected_at: Option<String>,
    #[serde(default)]
    pub recall: bool,
    #[serde(default)]
    pub learn_workflows: bool,
    pub harness: String,
    pub scenes: Vec<String>,
    #[serde(default = "default_write_policy")]
    pub write_policy: String,
    #[serde(default)]
    pub projection: ProjectionConfigDto,
    #[serde(default)]
    pub vault: VaultPolicyDto,
}

fn default_write_policy() -> String {
    "propose".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterInstructionsDto {
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterSkillsDto {
    pub dir: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterMcpDto {
    pub path: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub key_path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterHarvestDto {
    #[serde(default)]
    pub globs: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterSpecDto {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub detect_paths: Vec<String>,
    #[serde(default)]
    pub instructions: Option<AdapterInstructionsDto>,
    #[serde(default)]
    pub skills: Option<AdapterSkillsDto>,
    #[serde(default)]
    pub mcp: Option<AdapterMcpDto>,
    #[serde(default)]
    pub harvest: Option<AdapterHarvestDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PendingApprovalDto {
    pub request_id: String,
    pub harness: String,
    pub scene: String,
    pub item_id: String,
    pub item_label: String,
    pub fields: Vec<String>,
    pub include_blob: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InboxCandidateDto {
    #[serde(default)]
    pub guidance: GuidanceDto,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub scenes: Vec<String>,
    pub priority: String,
    pub proposed_by: String,
    #[serde(default = "default_pending")]
    pub status: String,
    #[serde(default)]
    pub skill_name: Option<String>,
    #[serde(default)]
    pub is_vault_hint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_model: Option<String>,
}

impl InboxCandidateDto {
    pub fn batchable(&self) -> bool {
        self.status == "pending"
            && !self.is_vault_hint
            && !self.proposed_by.starts_with("scrubber:")
            && !self
                .guidance
                .project
                .as_ref()
                .is_some_and(ProjectDto::unassigned)
    }
}

fn default_pending() -> String {
    "pending".to_string()
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SceneDefaultsDto {
    #[serde(default = "default_deny")]
    pub vault_access: String,
}

fn default_deny() -> String {
    "deny".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct SceneDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub inherits: Vec<String>,
    pub token_budget: usize,
    #[serde(default)]
    pub defaults: SceneDefaultsDto,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContextItemDto {
    pub updated_at: String,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub scenes: Vec<String>,
    pub priority: String,
    #[serde(default = "default_active")]
    pub status: String,
    pub body: String,
}

fn default_active() -> String {
    "active".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct SearchHitDto {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub scenes: Vec<String>,
    pub priority: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkillMetaDto {
    pub name: String,
    pub description: String,
    pub scenes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VaultItemMetaDto {
    pub updated_at: String,
    pub id: String,
    pub kind: String,
    pub label: String,
    pub scenes: Vec<String>,
    pub field_names: Vec<String>,
    pub has_blob: bool,
    pub blob_filename: Option<String>,
    pub blob_mime: Option<String>,
    pub blob_size: Option<u64>,
    pub policy: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VaultRevealDto {
    pub meta: VaultItemMetaDto,
    pub secret: VaultSecretPayloadDto,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VaultSecretPayloadDto {
    pub fields: BTreeMap<String, String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OperationDto {
    pub at: String,
    pub action: String,
    pub outcome: String,
    pub elapsed_ms: u64,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuditEventDto {
    pub id: String,
    pub timestamp: String,
    pub harness: String,
    pub scene: String,
    pub item_id: String,
    pub fields: Vec<String>,
    pub reason: String,
    pub outcome: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompiledPreviewDto {
    pub harness: String,
    pub resolved_scenes: Vec<String>,
    #[serde(default)]
    pub vault_scope: BTreeMap<String, String>,
    pub static_markdown: String,
    pub estimated_tokens: usize,
    pub included_items: usize,
    #[serde(default)]
    pub existing_items: usize,
    pub omitted_items: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DistillSettingsDto {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub via_binding: bool,
    #[serde(default)]
    pub cli_model: String,
    #[serde(default)]
    pub semantic_review: bool,
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub api_key_env: String,
    pub auto_sync_interval_minutes: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AssetCountDto {
    pub kind: String,
    pub total: usize,
    pub requestable: usize,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DirectoryDto {
    pub categories: Vec<AssetCountDto>,
    pub unavailable: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TokenBudgetDto {
    #[serde(default)]
    pub asset_instructions: String,
    #[serde(default)]
    pub asset_in_file: bool,
    #[serde(default)]
    pub short_asset_instructions: String,
    #[serde(default)]
    pub private_assets: DirectoryDto,
    #[serde(default)]
    pub resolved_scenes: Vec<String>,
    #[serde(default)]
    pub vault_scope: BTreeMap<String, String>,
    #[serde(default = "default_deny")]
    pub vault_policy: String,
    pub used: usize,
    pub max: usize,
    pub included_items: usize,
    #[serde(default)]
    pub existing_items: usize,
    pub omitted_items: usize,
    #[serde(default)]
    pub out_of_sync: bool,
    #[serde(default)]
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveredAgentFileDto {
    pub path: String,
    pub is_link: bool,
    pub display_path: String,
    pub harness: String,
    pub scope: String,
    pub project_name: Option<String>,
    pub kind: String,
    pub exists: bool,
    pub estimated_tokens: usize,
    pub has_managed_block: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BackupSnapshotDto {
    pub filename: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InspectedAgentFileDto {
    pub path: String,
    pub link_target: Option<String>,
    pub display_path: String,
    pub exists: bool,
    pub user_content: String,
    pub raw_content: String,
    pub read_only: bool,
    pub managed_block: Option<String>,
    pub managed_scenes: Vec<String>,
    pub estimated_tokens: usize,
    pub duplicate_lines: Vec<String>,
    pub backups: Vec<BackupSnapshotDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiffLineDto {
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiffPreviewDto {
    pub added: usize,
    pub removed: usize,
    pub changed: bool,
    pub lines: Vec<DiffLineDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveredExternalSkillDto {
    pub name: String,
    pub description: String,
    pub source_harness: String,
    pub source_dir: String,
    pub display_path: String,
    pub already_in_pcontext: bool,
    pub can_take_over: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RouteSkillDto {
    pub name: String,
    pub highlighted: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RouteCheckResultDto {
    #[serde(default)]
    pub draft: bool,
    pub resolved_scenes: Vec<String>,
    #[serde(default)]
    pub vault_scope: BTreeMap<String, String>,
    pub vault_policy: String,
    pub token_budget: TokenBudgetDto,
    pub matched_items: Vec<SearchHitDto>,
    pub mounted_skills: Vec<RouteSkillDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SyncReportDto {
    #[serde(default)]
    pub filtered: usize,
    #[serde(default)]
    pub workflows_processed: usize,
    #[serde(default)]
    pub sessions_scanned: usize,
    #[serde(default)]
    pub message_batches: usize,
    #[serde(default)]
    pub messages_sent: usize,
    #[serde(default)]
    pub skipped_sessions: usize,
    #[serde(default)]
    pub duplicates_skipped: usize,
    #[serde(default)]
    pub llm_failed_sessions: usize,
    #[serde(default)]
    pub secrets_scrubbed: usize,
    #[serde(default)]
    pub candidates_queued: usize,
    #[serde(default)]
    pub llm_succeeded_sessions: usize,
    #[serde(default)]
    pub rejected: usize,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct EmptyJson {}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GuidanceDto {
    pub project: Option<ProjectDto>,
    pub trigger: String,
    pub except: String,
    pub rationale: String,
    pub cues: Vec<String>,
    pub reviewed: bool,
    pub replaces: String,
    pub origin: String,
    pub paused: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct ProjectDto {
    pub id: String,
    pub name: String,
}
impl ProjectDto {
    pub fn unassigned(&self) -> bool {
        // Matches the reserved display name in pcontext_core::guidance.
        self.name == "Unassigned / 待指定"
    }

    pub fn label(&self) -> String {
        format!(
            "{} · {}",
            self.name,
            self.id.chars().take(6).collect::<String>()
        )
    }
}
pub const NATIVE_TOOLS: [&str; 3] = ["codex", "claude-code", "antigravity"];

pub fn provider_name(id: &str) -> &'static str {
    match id {
        "codex" => "Codex CLI",
        "claude-code" => "Claude Code",
        "antigravity" => "Antigravity",
        _ => "API",
    }
}

impl DistillSettingsDto {
    pub fn cli(&self) -> bool {
        NATIVE_TOOLS.contains(&self.provider.as_str())
    }
    pub fn endpoint(&self) -> &str {
        match self.provider.as_str() {
            "codex" if self.via_binding => "harness://codex",
            "claude-code" if self.via_binding => "harness://claude-code",
            "antigravity" if self.via_binding => "harness://antigravity",
            "antigravity" => "cli://antigravity",
            "codex" => "cli://codex",
            "claude-code" => "cli://claude-code",
            _ => &self.base_url,
        }
    }
    pub fn active_model(&self) -> &str {
        if self.cli() {
            &self.cli_model
        } else {
            &self.model
        }
    }
    pub fn connection_id(&self) -> String {
        format!("{}\n{}", self.endpoint(), self.active_model())
    }
    pub fn display(&self) -> String {
        if !self.cli() {
            return format!("{} · {}", self.model, self.base_url);
        }
        let name = provider_name(&self.provider);
        if self.cli_model.is_empty() {
            name.to_string()
        } else {
            format!("{} · {}", name, self.cli_model)
        }
    }
}
