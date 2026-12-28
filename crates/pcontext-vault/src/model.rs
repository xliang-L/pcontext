use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use pcontext_core::VaultAccess;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VaultItemKind {
    Account,
    Preference,
    Identity,
    Asset,
    Secret,
}

impl std::fmt::Display for VaultItemKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultItemKind::Preference => write!(f, "preference"),
            VaultItemKind::Account => write!(f, "account"),
            VaultItemKind::Identity => write!(f, "identity"),
            VaultItemKind::Asset => write!(f, "asset"),
            VaultItemKind::Secret => write!(f, "secret"),
        }
    }
}

/// Non-sensitive catalog entry safe to return from `vault_list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultItemMeta {
    pub id: String,
    pub kind: VaultItemKind,
    pub label: String,
    pub scenes: Vec<String>,
    pub field_names: Vec<String>,
    pub has_blob: bool,
    pub blob_filename: Option<String>,
    pub blob_mime: Option<String>,
    pub blob_size: Option<u64>,
    pub policy: VaultAccess,
    pub updated_at: DateTime<Utc>,
}

/// Encrypted payload stored inside `vault.enc.db`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultItemSecret {
    pub fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuditOutcome {
    Approved,
    Denied,
    Expired,
    BlockedByPolicy,
}

impl std::fmt::Display for AuditOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuditOutcome::Approved => write!(f, "approved"),
            AuditOutcome::Denied => write!(f, "denied"),
            AuditOutcome::Expired => write!(f, "expired"),
            AuditOutcome::BlockedByPolicy => write!(f, "blocked-by-policy"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub harness: String,
    pub scene: String,
    pub item_id: String,
    pub fields: Vec<String>,
    pub reason: String,
    pub outcome: AuditOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral_lease_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EphemeralLease {
    pub lease_id: String,
    pub path: PathBuf,
    pub expires_at: DateTime<Utc>,
}
