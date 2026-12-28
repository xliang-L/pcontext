use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::{DateTime, Utc};
use pcontext_core::PContextStore;
use pcontext_vault::VaultStore;
use rand::RngCore;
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
    ApprovalRequested {
        approval: PendingApprovalView,
    },
    ApprovalResolved {
        request_id: String,
        outcome: String,
    },
    VaultUnlockRequired {
        harness: String,
        item_id: String,
        reason: String,
    },
    InboxUpdated {
        pending_count: usize,
    },
    VaultStateChanged {
        unlocked: bool,
    },
    ContextChanged,
}

#[derive(Clone)]
pub struct AppState {
    pub store: PContextStore,
    pub demo_end: Option<Arc<tokio::sync::Notify>>,
    /// Explicit --with-tools trial. Only direct passage previews are permitted.
    pub demo_tools: bool,
    pub demo_memories: bool,
    pub(crate) personal: Arc<Mutex<crate::moments::Session>>,
    pub(crate) moments_token: Arc<String>,
    pub home_dir: PathBuf,
    pub pcontext_bin: String,
    pub vault: Arc<Mutex<Option<VaultStore>>>,
    pub last_vault_activity: Arc<Mutex<Instant>>,
    pub(crate) transfer: Arc<AsyncMutex<Option<crate::transfer::PendingTransfer>>>,
    pub(crate) calls: crate::distill_preview::Calls,
    pub(crate) distill_preview: Arc<AsyncMutex<Option<crate::distill_preview::Preview>>>,
    pub pending_approvals: Arc<AsyncMutex<HashMap<String, PendingApprovalEntry>>>,
    pub events_tx: broadcast::Sender<DaemonEvent>,
    pub(crate) instance: String,
    admin_token: Arc<String>,
    listen_port: Arc<AtomicU16>,
}

impl AppState {
    pub fn stop_distillation(&self) {
        if let Ok(mut session) = self.personal.lock() {
            session.clear();
        }
        if let Ok(calls) = self.calls.lock() {
            for job in calls.values().filter_map(std::sync::Weak::upgrade) {
                job.cancel();
            }
        }
    }

    pub fn new(store: PContextStore, home_dir: PathBuf, pcontext_bin: String) -> Self {
        let (events_tx, _) = broadcast::channel(128);
        // Attempt auto-unlock (keychain or $PCONTEXT_VAULT_PASSPHRASE) without failing startup if locked.
        let initial_vault = VaultStore::unlock_auto(&store, None).ok();
        let default_port = store.load_config().map(|c| c.daemon_port).unwrap_or(4720);

        Self {
            store,
            demo_end: None,
            demo_tools: false,
            demo_memories: false,
            personal: Default::default(),
            moments_token: Arc::new(generate_session_token()),
            home_dir,
            pcontext_bin,
            vault: Arc::new(Mutex::new(initial_vault)),
            last_vault_activity: Arc::new(Mutex::new(Instant::now())),
            transfer: Arc::new(AsyncMutex::new(None)),
            calls: Default::default(),
            distill_preview: Arc::new(AsyncMutex::new(None)),
            pending_approvals: Arc::new(AsyncMutex::new(HashMap::new())),
            events_tx,
            instance: uuid::Uuid::new_v4().simple().to_string(),
            admin_token: Arc::new(generate_session_token()),
            listen_port: Arc::new(AtomicU16::new(default_port)),
        }
    }

    pub fn set_listen_port(&self, port: u16) {
        self.listen_port.store(port, Ordering::Relaxed);
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port.load(Ordering::Relaxed)
    }

    pub fn admin_token(&self) -> &str {
        self.admin_token.as_str()
    }

    /// Constant-time comparison against the per-boot cryptographic admin session token.
    pub fn verify_admin_token(&self, candidate: &str) -> bool {
        Self::token_matches(&self.admin_token, candidate)
    }

    pub(crate) fn verify_moments_token(&self, candidate: &str) -> bool {
        Self::token_matches(&self.moments_token, candidate)
    }

    fn token_matches(expected: &str, candidate: &str) -> bool {
        let a = expected.as_bytes();
        let b = candidate.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&x, &y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    pub fn touch_vault_activity(&self) {
        if let Ok(mut guard) = self.last_vault_activity.lock() {
            *guard = Instant::now();
        }
    }

    pub fn is_vault_unlocked(&self) -> bool {
        self.vault.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn emit(&self, ev: DaemonEvent) {
        if matches!(ev, DaemonEvent::VaultStateChanged { .. }) {
            if let Ok(mut session) = self.personal.lock() {
                session.clear();
            }
        }
        let _ = self.events_tx.send(ev);
    }
}

pub(crate) fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
