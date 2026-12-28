use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::{Duration as ChronoDuration, Utc};
use futures_core::Stream;
use pcontext_adapters::AdapterRegistry;
use pcontext_core::{
    compile_for_binding, new_context_item, resolve_scenes, slugify, ContextKind, HarnessBinding,
    Priority, Scene, SceneDefaults, SearchIndex, VaultAccess,
};
use pcontext_distill::{run_sync, SyncOptions};
use pcontext_vault::{zeroize_and_remove_file, AuditLog, AuditOutcome, VaultItemKind, VaultStore};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use tower_http::cors::CorsLayer;
use uuid::Uuid;

use crate::state::{
    AppState, ApprovalDecision, DaemonEvent, PendingApprovalEntry, PendingApprovalView,
};

#[derive(Embed)]
#[folder = "ui-dist/"]
struct UiAssets;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        // Overview & health
        .route("/api/health", get(health))
        .route("/api/overview", get(overview))
        // Scenes
        .route("/api/scenes", get(list_scenes).post(create_scene))
        // Memories & Methodologies (L1 / L2)
        .route("/api/items", get(list_items).post(create_item))
        .route("/api/search", get(search_items))
        // Skills (L3)
        .route("/api/skills", get(list_skills).post(create_skill))
        // Harnesses & Bindings
        .route("/api/harnesses", get(list_harnesses))
        .route("/api/harnesses/:id/attach", post(attach_harness))
        .route("/api/harnesses/:id/detach", post(detach_harness))
        // Cross-Harness Sync / Distillation & Review Inbox
        .route("/api/sync", post(trigger_sync))
        .route("/api/inbox", get(list_inbox))
        .route("/api/inbox/:id/approve", post(approve_inbox))
        .route("/api/inbox/:id/dismiss", post(dismiss_inbox))
        // L0 Encrypted Vault
        .route("/api/vault/status", get(vault_status))
        .route("/api/vault/init", post(vault_init))
        .route("/api/vault/unlock", post(vault_unlock))
        .route("/api/vault/lock", post(vault_lock))
        .route(
            "/api/vault/items",
            get(vault_list_items).post(vault_put_record),
        )
        .route("/api/vault/assets", post(vault_put_asset))
        .route("/api/vault/items/:id", delete(vault_delete_item))
        // JIT Vault Approval Broker + Real-Time SSE
        .route("/api/approvals/pending", get(list_pending_approvals))
        .route("/api/approvals/request", post(request_vault_approval))
        .route("/api/approvals/:id/decide", post(decide_vault_approval))
        .route("/api/audit", get(list_audit_events))
        .route("/api/events", get(sse_events))
        // Embedded Rust Leptos WASM Web UI
        .fallback(serve_ui)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "home": state.store.root(),
        "vault_initialized": VaultStore::is_initialized(&state.store),
        "vault_unlocked": state.is_vault_unlocked(),
    }))
}

async fn overview(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state
        .store
        .ensure_initialized()
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let scenes = state
        .store
        .list_scenes()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let memories = state
        .store
        .list_context_items(Some(ContextKind::Memory))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let methodologies = state
        .store
        .list_context_items(Some(ContextKind::Methodology))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let skills = state
        .store
        .list_skills()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let inbox = state
        .store
        .list_inbox(true)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bindings = state
        .store
        .list_bindings()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let detected = registry.detect_all();
    let pending_approvals = state.pending_approvals.lock().await.len();
    let vault_items_count = state
        .vault
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .and_then(|v| v.list_metadata(None).ok())
                .map(|m| m.len())
        })
        .unwrap_or(0);

    Ok(Json(json!({
        "home": state.store.root(),
        "counts": {
            "scenes": scenes.len(),
            "memories": memories.len(),
            "methodologies": methodologies.len(),
            "skills": skills.len(),
            "pending_inbox": inbox.len(),
            "bindings": bindings.len(),
            "vault_items": vault_items_count,
            "pending_approvals": pending_approvals,
        },
        "vault": {
            "initialized": VaultStore::is_initialized(&state.store),
            "unlocked": state.is_vault_unlocked(),
        },
        "harnesses": detected,
        "bindings": bindings,
    })))
}

// ---- Scenes ----

async fn list_scenes(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scenes = state
        .store
        .list_scenes()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "scenes": scenes })))
}

#[derive(Deserialize)]
struct CreateSceneReq {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    inherits: Vec<String>,
    #[serde(default = "default_budget")]
    token_budget: usize,
    #[serde(default)]
    vault_access: VaultAccess,
}

fn default_budget() -> usize {
    1800
}

async fn create_scene(
    State(state): State<AppState>,
    Json(req): Json<CreateSceneReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scene = Scene {
        id: req.id,
        name: req.name,
        description: req.description,
        inherits: req.inherits,
        token_budget: req.token_budget,
        defaults: SceneDefaults {
            vault_access: req.vault_access,
        },
    };
    state
        .store
        .save_scene(&scene)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "scene": scene })))
}

// ---- Context Items (L1/L2) ----

#[derive(Deserialize)]
struct ItemsQuery {
    kind: Option<String>,
}

async fn list_items(
    State(state): State<AppState>,
    Query(q): Query<ItemsQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let kind = match q.kind.as_deref() {
        Some("memory") => Some(ContextKind::Memory),
        Some("methodology") => Some(ContextKind::Methodology),
        _ => None,
    };
    let items = state
        .store
        .list_context_items(kind)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // Include body explicitly in API response (since ContextItem skips body for YAML frontmatter)
    let dtos: Vec<Value> = items
        .into_iter()
        .map(|i| {
            json!({
                "id": i.id,
                "kind": i.kind,
                "title": i.title,
                "scenes": i.scenes,
                "priority": i.priority,
                "status": i.status,
                "updated_at": i.updated_at,
                "body": i.body,
            })
        })
        .collect();
    Ok(Json(json!({ "items": dtos })))
}

#[derive(Deserialize)]
struct CreateItemReq {
    kind: ContextKind,
    title: String,
    body: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    priority: Priority,
    #[serde(default)]
    id: Option<String>,
}

async fn create_item(
    State(state): State<AppState>,
    Json(req): Json<CreateItemReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let id = req.id.unwrap_or_else(|| slugify(&req.title));
    let scenes = if req.scenes.is_empty() {
        vec!["core".to_string()]
    } else {
        req.scenes
    };
    let item = new_context_item(id, req.kind, req.title, scenes, req.priority, req.body);
    state
        .store
        .save_context_item(&item)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
        let _ = idx.rebuild(&state.store);
    }
    Ok(Json(
        json!({ "id": item.id, "title": item.title, "scenes": item.scenes }),
    ))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    scenes: Option<String>,
}

async fn search_items(
    State(state): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scenes: Vec<String> = match q.scenes {
        Some(csv) if !csv.trim().is_empty() => {
            csv.split(',').map(|s| s.trim().to_string()).collect()
        }
        _ => state
            .store
            .list_scenes()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .into_iter()
            .map(|s| s.id)
            .collect(),
    };
    let mut idx = SearchIndex::open_for_store(&state.store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    idx.rebuild(&state.store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let hits = idx
        .search(&q.q, &scenes, None, 25)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "hits": hits })))
}

// ---- Skills (L3) ----

async fn list_skills(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let skills = state
        .store
        .list_skills()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "skills": skills })))
}

#[derive(Deserialize)]
struct CreateSkillReq {
    name: String,
    description: String,
    #[serde(default)]
    scenes: Vec<String>,
    body: String,
}

async fn create_skill(
    State(state): State<AppState>,
    Json(req): Json<CreateSkillReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scenes = if req.scenes.is_empty() {
        vec!["core".to_string()]
    } else {
        req.scenes
    };
    let path = state
        .store
        .create_skill(&req.name, &req.description, &scenes, &req.body)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(
        json!({ "name": req.name, "scenes": scenes, "path": path }),
    ))
}

// ---- Harnesses & Bindings ----

async fn list_harnesses(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let detected = registry.detect_all();
    let bindings = state
        .store
        .list_bindings()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "harnesses": detected, "bindings": bindings })))
}

#[derive(Deserialize)]
struct AttachReq {
    scenes: Vec<String>,
    #[serde(default)]
    vault: VaultAccess,
    #[serde(default)]
    dry_run: bool,
}

async fn attach_harness(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AttachReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let binding = HarnessBinding::new(id, req.scenes, req.vault);
    let compiled = compile_for_binding(&state.store, &binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if req.dry_run {
        let plan = registry
            .plan_attach(&state.store, &binding, &compiled)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        return Ok(Json(json!({ "plan": plan })));
    }
    state
        .store
        .save_binding(&binding)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let report = registry
        .attach(&state.store, &binding, &compiled)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "report": report, "binding": binding })))
}

async fn detach_harness(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let report = registry
        .detach(&state.store, &id)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let _ = state.store.delete_binding(&id);
    Ok(Json(json!({ "report": report })))
}

// ---- Sync / Distillation & Review Inbox ----

#[derive(Deserialize, Default)]
struct SyncReq {
    #[serde(default)]
    harnesses: Vec<String>,
    #[serde(default)]
    offline_only: bool,
    #[serde(default)]
    dry_run: bool,
}

async fn trigger_sync(
    State(state): State<AppState>,
    Json(req): Json<SyncReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let store = state.store.clone();
    let home = state.home_dir.clone();
    let bin = state.pcontext_bin.clone();
    let opts = SyncOptions {
        harnesses: req.harnesses,
        offline_only: req.offline_only,
        dry_run: req.dry_run,
        ..Default::default()
    };

    let report = tokio::task::spawn_blocking(move || {
        let registry = AdapterRegistry::load(&store, home.clone(), bin)?;
        run_sync(&store, &registry, &home, &opts)
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    if let Ok(pending) = state.store.list_inbox(true) {
        state.emit(DaemonEvent::InboxUpdated {
            pending_count: pending.len(),
        });
    }

    Ok(Json(json!({ "report": report })))
}

#[derive(Deserialize)]
struct InboxQuery {
    #[serde(default)]
    all: bool,
}

async fn list_inbox(
    State(state): State<AppState>,
    Query(q): Query<InboxQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let items = state
        .store
        .list_inbox(!q.all)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "candidates": items })))
}

#[derive(Deserialize, Default)]
struct ApproveInboxReq {
    scenes: Option<Vec<String>>,
}

async fn approve_inbox(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ApproveInboxReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let item = state
        .store
        .approve_inbox_candidate(&id, req.scenes)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
        let _ = idx.rebuild(&state.store);
    }
    if let Ok(pending) = state.store.list_inbox(true) {
        state.emit(DaemonEvent::InboxUpdated {
            pending_count: pending.len(),
        });
    }
    Ok(Json(
        json!({ "approved": item.id, "kind": item.kind, "scenes": item.scenes }),
    ))
}

async fn dismiss_inbox(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state
        .store
        .dismiss_inbox_candidate(&id)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(pending) = state.store.list_inbox(true) {
        state.emit(DaemonEvent::InboxUpdated {
            pending_count: pending.len(),
        });
    }
    Ok(Json(json!({ "dismissed": id })))
}

// ---- L0 Encrypted Vault ----

async fn vault_status(State(state): State<AppState>) -> Json<Value> {
    let initialized = VaultStore::is_initialized(&state.store);
    let unlock_mode = VaultStore::load_header(&state.store)
        .ok()
        .map(|h| h.unlock_mode);
    Json(json!({
        "initialized": initialized,
        "unlocked": state.is_vault_unlocked(),
        "unlock_mode": unlock_mode,
    }))
}

#[derive(Deserialize)]
struct VaultInitReq {
    passphrase: Option<String>,
    #[serde(default)]
    use_keychain: bool,
}

async fn vault_init(
    State(state): State<AppState>,
    Json(req): Json<VaultInitReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let vault = if req.use_keychain {
        VaultStore::init_with_keychain(&state.store)
    } else {
        let pass = req
            .passphrase
            .as_deref()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "passphrase required"))?;
        VaultStore::init_with_passphrase(&state.store, pass)
    }
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let mode = vault.header().unlock_mode;
    *state.vault.lock().unwrap() = Some(vault);
    state.emit(DaemonEvent::VaultStateChanged { unlocked: true });
    Ok(Json(
        json!({ "initialized": true, "unlocked": true, "unlock_mode": mode }),
    ))
}

#[derive(Deserialize)]
struct VaultUnlockReq {
    passphrase: Option<String>,
}

async fn vault_unlock(
    State(state): State<AppState>,
    Json(req): Json<VaultUnlockReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let vault = VaultStore::unlock_auto(&state.store, req.passphrase.as_deref())
        .map_err(|e| api_err(StatusCode::UNAUTHORIZED, e.to_string()))?;
    *state.vault.lock().unwrap() = Some(vault);
    state.emit(DaemonEvent::VaultStateChanged { unlocked: true });
    Ok(Json(json!({ "unlocked": true })))
}

async fn vault_lock(State(state): State<AppState>) -> Json<Value> {
    *state.vault.lock().unwrap() = None;
    state.emit(DaemonEvent::VaultStateChanged { unlocked: false });
    Json(json!({ "unlocked": false }))
}

#[derive(Deserialize)]
struct VaultListQuery {
    binding: Option<String>,
}

async fn vault_list_items(
    State(state): State<AppState>,
    Query(q): Query<VaultListQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let allowed_scenes = if let Some(ref binding_name) = q.binding {
        let binding = state
            .store
            .get_binding(binding_name)
            .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
        if binding.vault.policy == VaultAccess::Deny {
            return Err(api_err(
                StatusCode::FORBIDDEN,
                format!("vault access denied for binding '{binding_name}'"),
            ));
        }
        let resolved = resolve_scenes(&state.store, &binding.scenes)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let allowed_set: HashSet<&str> = binding
            .vault
            .allowed_scenes
            .iter()
            .map(String::as_str)
            .collect();
        let scoped: Vec<String> = if allowed_set.is_empty() {
            resolved
        } else {
            resolved
                .into_iter()
                .filter(|s| allowed_set.contains(s.as_str()))
                .collect()
        };
        Some(scoped)
    } else {
        None
    };

    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let items = vault
        .list_metadata(allowed_scenes.as_deref())
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
struct VaultPutRecordReq {
    id: String,
    kind: VaultItemKind,
    label: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default = "default_ask")]
    policy: VaultAccess,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    notes: Option<String>,
}

fn default_ask() -> VaultAccess {
    VaultAccess::AskEachTime
}

async fn vault_put_record(
    State(state): State<AppState>,
    Json(req): Json<VaultPutRecordReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scenes = if req.scenes.is_empty() {
        vec!["life-admin".to_string()]
    } else {
        req.scenes
    };
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let meta = vault
        .put_record(
            &req.id, req.kind, &req.label, &scenes, req.policy, req.fields, req.notes,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "item": meta })))
}

#[derive(Deserialize)]
struct VaultPutAssetReq {
    id: String,
    label: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default = "default_ask")]
    policy: VaultAccess,
    filename: String,
    content_base64: String,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    notes: Option<String>,
}

async fn vault_put_asset(
    State(state): State<AppState>,
    Json(req): Json<VaultPutAssetReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let bytes = B64
        .decode(req.content_base64.trim())
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("invalid base64: {e}")))?;
    let scenes = if req.scenes.is_empty() {
        vec!["life-admin".to_string()]
    } else {
        req.scenes
    };

    // Write briefly into mode-0700 ephemeral staging dir, encrypt into vault, then zeroize staging file
    let eph = state.store.runtime_dir().join("ephemeral");
    fs::create_dir_all(&eph)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let safe_name = std::path::Path::new(&req.filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset.bin");
    let staging = eph.join(format!("upload-{}-{safe_name}", Uuid::new_v4()));
    fs::write(&staging, &bytes)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let result = {
        let guard = state.vault.lock().unwrap();
        let Some(ref vault) = *guard else {
            let _ = zeroize_and_remove_file(&staging);
            return Err(api_err(StatusCode::LOCKED, "vault is locked"));
        };
        vault.put_asset(
            &req.id, &req.label, &scenes, req.policy, &staging, req.fields, req.notes,
        )
    };
    let _ = zeroize_and_remove_file(&staging);

    let meta = result.map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "item": meta })))
}

async fn vault_delete_item(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let deleted = vault
        .delete_item(&id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "deleted": deleted, "id": id })))
}

// ---- JIT Approval Broker & Audit Log ----

async fn list_pending_approvals(State(state): State<AppState>) -> Json<Value> {
    let map = state.pending_approvals.lock().await;
    let list: Vec<PendingApprovalView> = map.values().map(|e| e.view.clone()).collect();
    Json(json!({ "pending": list }))
}

#[derive(Deserialize)]
struct ApprovalRequestBody {
    harness: String,
    item_id: String,
    #[serde(default)]
    fields: Vec<String>,
    #[serde(default)]
    include_blob: bool,
    reason: String,
    #[serde(default = "default_timeout_secs")]
    timeout_seconds: u64,
}

fn default_timeout_secs() -> u64 {
    60
}

async fn request_vault_approval(
    State(state): State<AppState>,
    Json(req): Json<ApprovalRequestBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let audit = AuditLog::open(&state.store.runtime_dir().join("audit.sqlite"))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let binding = state
        .store
        .get_binding(&req.harness)
        .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;

    if binding.vault.policy != VaultAccess::AskEachTime {
        let _ = audit.record(
            &req.harness,
            "-",
            &req.item_id,
            &req.fields,
            &req.reason,
            AuditOutcome::BlockedByPolicy,
            None,
        );
        return Err(api_err(
            StatusCode::FORBIDDEN,
            format!("binding '{}' vault policy blocks requests", req.harness),
        ));
    }

    let resolved_scenes = resolve_scenes(&state.store, &binding.scenes)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let allowed_scenes: HashSet<&str> = if binding.vault.allowed_scenes.is_empty() {
        resolved_scenes.iter().map(String::as_str).collect()
    } else {
        binding
            .vault
            .allowed_scenes
            .iter()
            .map(String::as_str)
            .collect()
    };

    // Inspect item metadata under lock (never reveal yet!)
    let (item_label, matched_scene) = {
        let guard = state.vault.lock().unwrap();
        let Some(ref vault) = *guard else {
            return Err(api_err(
                StatusCode::LOCKED,
                "vault is locked; unlock in PContext Desktop or Web UI first",
            ));
        };
        let meta = vault
            .get_metadata(&req.item_id)
            .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
        let scene = meta
            .scenes
            .iter()
            .find(|s| allowed_scenes.contains(s.as_str()))
            .cloned();
        let Some(scene) = scene else {
            let _ = audit.record(
                &req.harness,
                "-",
                &req.item_id,
                &req.fields,
                &req.reason,
                AuditOutcome::BlockedByPolicy,
                None,
            );
            return Err(api_err(
                StatusCode::FORBIDDEN,
                format!(
                    "vault item '{}' is outside allowed scenes for '{}'",
                    req.item_id, req.harness
                ),
            ));
        };
        (meta.label, scene)
    };

    let request_id = Uuid::new_v4().to_string();
    let timeout_secs = req.timeout_seconds.clamp(5, 300);
    let now = Utc::now();
    let view = PendingApprovalView {
        request_id: request_id.clone(),
        harness: req.harness.clone(),
        scene: matched_scene.clone(),
        item_id: req.item_id.clone(),
        item_label,
        fields: req.fields.clone(),
        include_blob: req.include_blob,
        reason: req.reason.clone(),
        created_at: now,
        expires_at: now + ChronoDuration::seconds(timeout_secs as i64),
    };

    let (tx, rx) = oneshot::channel::<ApprovalDecision>();
    state.pending_approvals.lock().await.insert(
        request_id.clone(),
        PendingApprovalEntry {
            view: view.clone(),
            tx,
        },
    );
    state.emit(DaemonEvent::ApprovalRequested { approval: view });

    let decision = tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await;
    // Ensure cleanup from pending map
    state.pending_approvals.lock().await.remove(&request_id);

    match decision {
        Ok(Ok(dec)) if dec.approved => {
            let ttl = dec.ttl_seconds.clamp(1, 300);
            let (fields_map, lease_opt) = {
                let guard = state.vault.lock().unwrap();
                let Some(ref vault) = *guard else {
                    return Err(api_err(
                        StatusCode::LOCKED,
                        "vault was locked before release",
                    ));
                };
                let revealed = if !req.fields.is_empty() || !req.include_blob {
                    vault
                        .reveal_fields(&req.item_id, &req.fields)
                        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?
                } else {
                    BTreeMap::new()
                };
                let lease = if req.include_blob {
                    Some(
                        vault
                            .materialize_ephemeral_blob(&req.item_id, ttl)
                            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?,
                    )
                } else {
                    None
                };
                (revealed, lease)
            };

            let lease_id = lease_opt.as_ref().map(|l| l.lease_id.clone());
            let _ = audit.record(
                &req.harness,
                &matched_scene,
                &req.item_id,
                &req.fields,
                &req.reason,
                AuditOutcome::Approved,
                lease_id.clone(),
            );
            state.emit(DaemonEvent::ApprovalResolved {
                request_id,
                outcome: "approved".into(),
            });

            // Schedule automatic zeroize + unlink for ephemeral decrypted asset!
            if let Some(ref lease) = lease_opt {
                let path = lease.path.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(ttl)).await;
                    let _ = zeroize_and_remove_file(&path);
                });
            }

            Ok(Json(json!({
                "approved": true,
                "item_id": req.item_id,
                "scene": matched_scene,
                "fields": fields_map,
                "ephemeral_path": lease_opt.as_ref().map(|l| &l.path),
                "lease_id": lease_id,
                "expires_at": lease_opt.as_ref().map(|l| l.expires_at),
            })))
        }
        Ok(Ok(_)) | Ok(Err(_)) => {
            let _ = audit.record(
                &req.harness,
                &matched_scene,
                &req.item_id,
                &req.fields,
                &req.reason,
                AuditOutcome::Denied,
                None,
            );
            state.emit(DaemonEvent::ApprovalResolved {
                request_id,
                outcome: "denied".into(),
            });
            Err(api_err(
                StatusCode::FORBIDDEN,
                "user denied vault access request",
            ))
        }
        Err(_) => {
            let _ = audit.record(
                &req.harness,
                &matched_scene,
                &req.item_id,
                &req.fields,
                &req.reason,
                AuditOutcome::Expired,
                None,
            );
            state.emit(DaemonEvent::ApprovalResolved {
                request_id,
                outcome: "expired".into(),
            });
            Err(api_err(
                StatusCode::REQUEST_TIMEOUT,
                "vault approval request timed out",
            ))
        }
    }
}

async fn decide_vault_approval(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(decision): Json<ApprovalDecision>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let entry = state.pending_approvals.lock().await.remove(&id);
    let Some(entry) = entry else {
        return Err(api_err(
            StatusCode::NOT_FOUND,
            "approval request not found or already resolved",
        ));
    };
    let approved = decision.approved;
    let _ = entry.tx.send(decision);
    Ok(Json(json!({ "request_id": id, "approved": approved })))
}

async fn list_audit_events(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let audit = AuditLog::open(&state.store.runtime_dir().join("audit.sqlite"))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let events = audit
        .list_recent(100)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "events": events })))
}

async fn sse_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => {
            let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
            Some(Ok(SseEvent::default().event("pcontext").data(data)))
        }
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

// ---- Embedded Web UI (Leptos WASM compiled into ui-dist/) ----

async fn serve_ui(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let asset_path = if path.is_empty() { "index.html" } else { path };

    if let Some(file) = UiAssets::get(asset_path).or_else(|| UiAssets::get("index.html")) {
        let mime = mime_guess::from_path(asset_path).first_or_octet_stream();
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_ref().to_string())],
            file.data,
        )
            .into_response()
    } else {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            FALLBACK_INDEX_HTML,
        )
            .into_response()
    }
}

const FALLBACK_INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>PContext — Personal Context Hub</title>
  <style>
    body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; background:#0d1117; color:#e6edf3; max-width:760px; margin:48px auto; padding:0 20px; line-height:1.6; }
    code { background:#161b22; padding:2px 6px; border-radius:4px; }
    .card { background:#161b22; border:1px solid #30363d; border-radius:10px; padding:18px 20px; margin-top:18px; }
  </style>
</head>
<body>
  <h1>PContext Daemon Running</h1>
  <p>The local Rust daemon API is active at <code>/api/overview</code>.</p>
  <div class="card">
    <strong>Build the full Rust Leptos WASM Web UI:</strong>
    <pre><code>cd crates/pcontext-ui && trunk build --release</code></pre>
    <p>Then rebuild or restart <code>pcontext daemon</code> / <code>PContext Desktop</code>.</p>
  </div>
</body>
</html>
"#;
