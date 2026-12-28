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

#[derive(Debug, Serialize)]
pub struct EmptyJson {}
