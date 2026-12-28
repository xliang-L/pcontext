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
    pub vault_items: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HarnessDto {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BindingDto {
    pub harness: String,
    pub scenes: Vec<String>,
    pub vault: VaultPolicyDto,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VaultPolicyDto {
    pub policy: String,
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
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub scenes: Vec<String>,
    pub priority: String,
    pub proposed_by: String,
    #[serde(default)]
    pub skill_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SceneDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub inherits: Vec<String>,
    pub token_budget: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContextItemDto {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub scenes: Vec<String>,
    pub priority: String,
    pub body: String,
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
    pub static_markdown: String,
    pub estimated_tokens: usize,
    pub included_items: usize,
    pub omitted_items: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DistillSettingsDto {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub api_key_env: String,
    pub auto_sync_interval_minutes: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TokenBudgetDto {
    pub used: usize,
    pub max: usize,
    pub included_items: usize,
    pub omitted_items: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DiscoveredAgentFileDto {
    pub path: String,
    pub display_path: String,
    pub harness: String,
    pub scope: String,
    pub project_name: Option<String>,
    pub kind: String,
    pub exists: bool,
    pub line_count: usize,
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
    pub display_path: String,
    pub exists: bool,
    pub user_content: String,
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
}

#[derive(Debug, Clone, Deserialize)]
pub struct RouteSkillDto {
    pub name: String,
    pub highlighted: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RouteCheckResultDto {
    pub resolved_scenes: Vec<String>,
    pub vault_policy: String,
    pub token_budget: TokenBudgetDto,
    pub matched_items: Vec<SearchHitDto>,
    pub mounted_skills: Vec<RouteSkillDto>,
}

#[derive(Debug, Serialize)]
pub struct EmptyJson {}
