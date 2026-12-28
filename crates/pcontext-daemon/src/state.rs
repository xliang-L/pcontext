use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use pcontext_core::PContextStore;
use pcontext_vault::VaultStore;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, oneshot, Mutex as AsyncMutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingApprovalView {
    pub request_id: String,
    pub harness: String,
    pub scene: String,
    pub item_id: String,
    pub item_label: String,
    pub fields: Vec<String>,
    pub include_blob: bool,
    pub reason: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalDecision {
    pub approved: bool,
    #[serde(default = "default_ttl")]
    pub ttl_seconds: u64,
}

fn default_ttl() -> u64 {
    60
}

pub struct PendingApprovalEntry {
    pub view: PendingApprovalView,
    pub tx: oneshot::Sender<ApprovalDecision>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum DaemonEvent {
    ApprovalRequested { approval: PendingApprovalView },
    ApprovalResolved { request_id: String, outcome: String },
    InboxUpdated { pending_count: usize },
    VaultStateChanged { unlocked: bool },
}

#[derive(Clone)]
pub struct AppState {
    pub store: PContextStore,
    pub home_dir: PathBuf,
    pub pcontext_bin: String,
    pub vault: Arc<Mutex<Option<VaultStore>>>,
    pub pending_approvals: Arc<AsyncMutex<HashMap<String, PendingApprovalEntry>>>,
    pub events_tx: broadcast::Sender<DaemonEvent>,
}

impl AppState {
    pub fn new(store: PContextStore, home_dir: PathBuf, pcontext_bin: String) -> Self {
        let (events_tx, _) = broadcast::channel(128);
        // Attempt auto-unlock (keychain or $PCONTEXT_VAULT_PASSPHRASE) without failing startup if locked.
        let initial_vault = VaultStore::unlock_auto(&store, None).ok();
        Self {
            store,
            home_dir,
            pcontext_bin,
            vault: Arc::new(Mutex::new(initial_vault)),
            pending_approvals: Arc::new(AsyncMutex::new(HashMap::new())),
            events_tx,
        }
    }

    pub fn is_vault_unlocked(&self) -> bool {
        self.vault.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn emit(&self, ev: DaemonEvent) {
        let _ = self.events_tx.send(ev);
    }
}
