use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::{Duration as ChronoDuration, Utc};
use futures_core::Stream;
use pcontext_adapters::{
    harness_templates, AdapterRegistry, AdapterSource, AdapterSpec, ConfigFormat, InstructionMode,
};
use pcontext_core::{
    compile_for_binding, new_context_item, resolve_scenes, slugify, ApprovedOutcome, ContextKind,
    CoreError, DistillSettings, HarnessBinding, ItemStatus, Priority, Scene, SceneDefaults,
    SearchIndex, VaultAccess, WritePolicy,
};
use pcontext_distill::{run_sync, test_llm_connection, LlmDistillConfig, SyncOptions};
use pcontext_vault::{zeroize_and_remove_file, AuditLog, AuditOutcome, VaultItemKind, VaultStore};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::agent_files_api;
use crate::state::{
    AppState, ApprovalDecision, DaemonEvent, PendingApprovalEntry, PendingApprovalView,
};

const SESSION_COOKIE_NAME: &str = "pcontext_session";
const TOKEN_HEADER_NAME: &str = "x-pcontext-token";

#[derive(Embed)]
#[folder = "ui-dist/"]
struct UiAssets;

pub fn build_router(state: AppState) -> Router {
    let public_and_mcp_api = Router::new()
        .route("/health", get(health))
        .route("/auth/status", get(auth_status))
        .route("/auth/session", post(auth_session))
        // GET /vault/items?binding=<id> is MCP-callable (metadata only, strictly scoped);
        // GET /vault/items (without binding) and POST /vault/items enforce Admin Session Token inline.
        .route("/vault/items", get(vault_list_items).post(vault_put_record))
        // MCP JIT approval request: never reveals data without human approval in authenticated UI.
        .route("/approvals/request", post(request_vault_approval));

    let admin_api = Router::new()
        // Overview & settings
        .route("/overview", get(overview))
        .route("/settings", get(get_settings).post(save_settings))
        .route("/settings/test-llm", post(test_llm_settings))
        // Scenes (Full CRUD)
        .route("/scenes", get(list_scenes).post(create_scene))
        .route("/scenes/:id", put(update_scene).delete(delete_scene))
        // Memories & Methodologies (L1 / L2 Full CRUD + Archive)
        .route("/items", get(list_items).post(create_item))
        .route("/items/:kind/:id", put(update_item).delete(delete_item))
        .route("/search", get(search_items))
        // Skills (L3 Full CRUD) & External Skills Radar
        .route("/skills", get(list_skills).post(create_skill))
        .route(
            "/skills/discover",
            get(agent_files_api::discover_external_skills),
        )
        .route("/skills/adopt", post(agent_files_api::adopt_skills))
        .route(
            "/skills/:name",
            get(get_skill).put(update_skill).delete(delete_skill),
        )
        // Agent Files Radar, Visual Split Editor, Diff, Backup Restore & Absorb
        .route("/agent-files", get(agent_files_api::list_agent_files))
        .route("/agent-files/inspect", post(agent_files_api::inspect_file))
        .route("/agent-files/diff", post(agent_files_api::diff_file))
        .route("/agent-files/save", post(agent_files_api::save_file))
        .route("/agent-files/restore", post(agent_files_api::restore_file))
        .route("/agent-files/absorb", post(agent_files_api::absorb_file))
        // Context Routing & Token Health Diagnostic
        .route("/route-check", post(agent_files_api::route_check))
        // Harnesses, Custom Adapters & Bindings
        .route("/harnesses", get(list_harnesses))
        .route("/harnesses/reproject-all", post(reproject_all_harnesses))
        .route("/harnesses/:id/preview", post(preview_harness))
        .route("/harnesses/:id/attach", post(attach_harness))
        .route("/harnesses/:id/detach", post(detach_harness))
        .route("/adapters", get(list_adapters).post(create_custom_adapter))
        .route(
            "/adapters/:id",
            put(update_custom_adapter).delete(delete_custom_adapter),
        )
        // Cross-Harness Sync / Distillation & Review Inbox
        .route("/sync", post(trigger_sync))
        .route("/inbox", get(list_inbox))
        .route("/inbox/batch", post(batch_inbox))
        .route("/inbox/:id/approve", post(approve_inbox))
        .route("/inbox/:id/dismiss", post(dismiss_inbox))
        // L0 Encrypted Vault Admin Endpoints
        .route("/vault/status", get(vault_status))
        .route("/vault/init", post(vault_init))
        .route("/vault/unlock", post(vault_unlock))
        .route("/vault/lock", post(vault_lock))
        .route(
            "/vault/items/:id",
            put(vault_update_record).delete(vault_delete_item),
        )
        .route("/vault/items/:id/secret", get(vault_reveal_secret))
        .route("/vault/items/:id/blob", get(vault_preview_blob))
        .route("/vault/assets", post(vault_put_asset))
        // JIT Vault Approval Admin & Real-Time SSE
        .route("/approvals/pending", get(list_pending_approvals))
        .route("/approvals/simulate", post(simulate_vault_approval))
        .route("/approvals/:id/decide", post(decide_vault_approval))
        .route("/audit", get(list_audit_events))
        .route("/events", get(sse_events))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            enforce_admin_auth,
        ));

    let api = public_and_mcp_api
        .merge(admin_api)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            enforce_loopback_origin,
        ));

    Router::new()
        .route("/auth", get(auth_redirect))
        .nest("/api", api)
        .fallback(serve_ui)
        .with_state(state)
}

// ---- Security Guards & Session Auth ----

/// Hard-block cross-site browser requests and unrelated localhost origins (e.g. dev servers on
/// another port) from touching the PContext loopback API.
async fn enforce_loopback_origin(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if let Some(site) = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
    {
        if site.eq_ignore_ascii_case("cross-site") {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "cross-site request blocked by PContext loopback guard" })),
            )
                .into_response();
        }
    }

    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if !is_allowed_loopback_origin(origin, state.listen_port()) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": format!("origin '{origin}' is not allowed on PContext loopback API") })),
            )
                .into_response();
        }
    }

    next.run(req).await
}

fn is_allowed_loopback_origin(origin: &str, listen_port: u16) -> bool {
    let lower = origin.trim().to_ascii_lowercase();
    if lower == "tauri://localhost"
        || lower == "http://tauri.localhost"
        || lower == "https://tauri.localhost"
    {
        return true;
    }
    if listen_port == 0 {
        return false;
    }
    lower == format!("http://127.0.0.1:{listen_port}")
        || lower == format!("http://localhost:{listen_port}")
}

/// Enforce the per-boot Admin Session Token (via `HttpOnly` cookie or `X-PContext-Token` header)
/// so unauthenticated local processes or prompt-injected shell agents (`curl 127.0.0.1:4720/...`)
/// cannot read vault secrets, alter context bindings, or self-approve JIT requests.
async fn enforce_admin_auth(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !is_admin_authenticated(&state, req.headers()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "authentication required: open via `pcontext web`, PContext Desktop, or supply X-PContext-Token"
            })),
        )
            .into_response();
    }
    state.touch_vault_activity();
    next.run(req).await
}

fn is_admin_authenticated(state: &AppState, headers: &HeaderMap) -> bool {
    if let Some(tok) = headers.get(TOKEN_HEADER_NAME).and_then(|v| v.to_str().ok()) {
        if state.verify_admin_token(tok.trim()) {
            return true;
        }
    }
    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == SESSION_COOKIE_NAME && state.verify_admin_token(v.trim()) {
                    return true;
                }
            }
        }
    }
    false
}

fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<(), (StatusCode, Json<Value>)> {
    if is_admin_authenticated(state, headers) {
        state.touch_vault_activity();
        Ok(())
    } else {
        Err(api_err(
            StatusCode::UNAUTHORIZED,
            "authentication required: open via `pcontext web`, PContext Desktop, or supply X-PContext-Token",
        ))
    }
}

fn session_cookie_header(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[derive(Deserialize)]
struct AuthQuery {
    token: Option<String>,
}

async fn auth_redirect(State(state): State<AppState>, Query(q): Query<AuthQuery>) -> Response {
    let Some(token) = q.token else {
        return Redirect::to("/").into_response();
    };
    if !state.verify_admin_token(token.trim()) {
        return (
            StatusCode::UNAUTHORIZED,
            "Invalid or expired PContext session token.",
        )
            .into_response();
    }
    let mut resp = Redirect::to("/").into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie_header(state.admin_token()),
    );
    resp
}

async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    Json(json!({
        "authenticated": is_admin_authenticated(&state, &headers),
    }))
}

#[derive(Deserialize)]
struct AuthSessionReq {
    token: String,
}

async fn auth_session(State(state): State<AppState>, Json(req): Json<AuthSessionReq>) -> Response {
    if !state.verify_admin_token(req.token.trim()) {
        return api_err(StatusCode::UNAUTHORIZED, "invalid session token").into_response();
    }
    let mut resp = Json(json!({ "authenticated": true })).into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie_header(state.admin_token()),
    );
    resp
}

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

// ---- Projection Sync Helper ----

pub(crate) fn maybe_auto_reproject(state: &AppState) {
    let auto = state
        .store
        .load_config()
        .map(|c| c.auto_reproject)
        .unwrap_or(false);
    if auto {
        let _ = reproject_all_sync(&state.store, &state.home_dir, &state.pcontext_bin);
    }
    state.emit(DaemonEvent::ContextChanged);
}

fn reproject_all_sync(
    store: &pcontext_core::PContextStore,
    home_dir: &std::path::Path,
    pcontext_bin: &str,
) -> Result<(Vec<String>, Vec<String>), String> {
    let registry = AdapterRegistry::load(store, home_dir.to_path_buf(), pcontext_bin.to_string())
        .map_err(|e| e.to_string())?;
    let bindings = store.list_bindings().map_err(|e| e.to_string())?;
    let mut reprojected = Vec::new();
    let mut errors = Vec::new();

    for mut b in bindings {
        match compile_for_binding(store, &b) {
            Ok(compiled) => match registry.attach(store, &b, &compiled) {
                Ok(_) => {
                    b.last_projected_fingerprint = Some(compiled.content_fingerprint);
                    b.last_projected_at = Some(Utc::now());
                    let _ = store.save_binding(&b);
                    reprojected.push(b.harness);
                }
                Err(e) => errors.push(format!("{}: {e}", b.harness)),
            },
            Err(e) => errors.push(format!("{}: {e}", b.harness)),
        }
    }
    Ok((reprojected, errors))
}

// ---- Health & Overview ----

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

    let cfg = state.store.load_config().unwrap_or_default();
    let scenes = state
        .store
        .list_scenes()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let memories = state
        .store
        .list_context_items(Some(ContextKind::Memory))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let active_memories = memories
        .iter()
        .filter(|i| i.status == ItemStatus::Active)
        .count();
    let methodologies = state
        .store
        .list_context_items(Some(ContextKind::Methodology))
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let active_methodologies = methodologies
        .iter()
        .filter(|i| i.status == ItemStatus::Active)
        .count();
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
    let custom_adapters: Vec<AdapterSpec> = registry
        .list_specs()
        .into_iter()
        .filter(|(_, src)| *src == AdapterSource::Declarative)
        .map(|(spec, _)| spec)
        .collect();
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

    let mut binding_budgets = serde_json::Map::new();
    let mut out_of_sync_harnesses = Vec::new();
    for b in &bindings {
        if let Ok(comp) = compile_for_binding(&state.store, b) {
            let is_stale =
                b.last_projected_fingerprint.as_deref() != Some(&comp.content_fingerprint);
            if is_stale {
                out_of_sync_harnesses.push(b.harness.clone());
            }
            binding_budgets.insert(
                b.harness.clone(),
                json!({
                    "used": comp.estimated_tokens,
                    "max": b.projection.max_static_tokens,
                    "included_items": comp.included_items,
                    "omitted_items": comp.omitted_items,
                    "out_of_sync": is_stale,
                }),
            );
        }
    }

    Ok(Json(json!({
        "home": state.store.root(),
        "counts": {
            "scenes": scenes.len(),
            "memories": active_memories,
            "methodologies": active_methodologies,
            "skills": skills.len(),
            "pending_inbox": inbox.len(),
            "bindings": bindings.len(),
            "vault_items": vault_items_count,
            "pending_approvals": pending_approvals,
            "out_of_sync": out_of_sync_harnesses.len(),
        },
        "vault": {
            "initialized": VaultStore::is_initialized(&state.store),
            "unlocked": state.is_vault_unlocked(),
            "unlock_mode": VaultStore::load_header(&state.store).ok().map(|h| h.unlock_mode),
            "auto_lock_minutes": cfg.vault_auto_lock_minutes,
        },
        "auto_reproject": cfg.auto_reproject,
        "out_of_sync_harnesses": out_of_sync_harnesses,
        "harnesses": detected,
        "bindings": bindings,
        "binding_budgets": binding_budgets,
        "custom_adapters": custom_adapters,
        "harness_templates": harness_templates(),
    })))
}

// ---- Settings ----

async fn get_settings(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state
        .store
        .load_config()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let env_key_present = !cfg.distill.api_key_env.trim().is_empty()
        && std::env::var(&cfg.distill.api_key_env)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
    Ok(Json(json!({
        "config": cfg,
        "env_key_present": env_key_present,
    })))
}

#[derive(Deserialize)]
struct SaveSettingsReq {
    #[serde(default)]
    distill: Option<DistillSettings>,
    #[serde(default)]
    workspace_roots: Option<Vec<String>>,
    #[serde(default)]
    vault_auto_lock_minutes: Option<u64>,
    #[serde(default)]
    auto_reproject: Option<bool>,
}

async fn save_settings(
    State(state): State<AppState>,
    Json(req): Json<SaveSettingsReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut cfg = state
        .store
        .load_config()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Some(d) = req.distill {
        cfg.distill = d;
    }
    if let Some(roots) = req.workspace_roots {
        cfg.workspace_roots = roots
            .into_iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
    }
    if let Some(mins) = req.vault_auto_lock_minutes {
        cfg.vault_auto_lock_minutes = mins.min(24 * 60);
    }
    if let Some(auto) = req.auto_reproject {
        cfg.auto_reproject = auto;
    }
    state
        .store
        .save_config(&cfg)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "config": cfg })))
}

#[derive(Deserialize, Default)]
struct TestLlmReq {
    distill: Option<DistillSettings>,
}

async fn test_llm_settings(
    State(state): State<AppState>,
    Json(req): Json<TestLlmReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut settings = req
        .distill
        .unwrap_or_else(|| state.store.load_config().unwrap_or_default().distill);
    settings.enabled = true;
    let Some(llm_cfg) = LlmDistillConfig::from_hub_or_env(&settings) else {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            format!(
                "missing API key environment variable '{}' (or provide a localhost base URL)",
                settings.api_key_env
            ),
        ));
    };
    let reply = tokio::task::spawn_blocking(move || test_llm_connection(&llm_cfg))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(json!({ "ok": true, "reply": reply })))
}

// ---- Scenes (Full CRUD + Reference Protection) ----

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

#[derive(Deserialize)]
struct UpdateSceneReq {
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
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "scene": scene })))
}

async fn update_scene(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateSceneReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    // Ensure scene exists first
    let _ = state
        .store
        .get_scene(&id)
        .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
    let inherits = if id == "core" {
        Vec::new()
    } else {
        req.inherits.into_iter().filter(|p| p != &id).collect()
    };
    let scene = Scene {
        id: id.clone(),
        name: req.name,
        description: req.description,
        inherits,
        token_budget: req.token_budget,
        defaults: SceneDefaults {
            vault_access: req.vault_access,
        },
    };
    state
        .store
        .save_scene(&scene)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    // Verify no inheritance cycle was introduced
    if let Err(e) = resolve_scenes(&state.store, &[id]) {
        return Err(api_err(StatusCode::BAD_REQUEST, e.to_string()));
    }
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "scene": scene })))
}

async fn delete_scene(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match state.store.delete_scene(&id) {
        Ok(deleted) => {
            maybe_auto_reproject(&state);
            Ok(Json(json!({ "deleted": deleted, "id": id })))
        }
        Err(CoreError::SceneInUse { id, references }) => Err((
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("scene '{id}' is still in use by: {}", references.join(", ")),
                "references": references,
            })),
        )),
        Err(e) => Err(api_err(StatusCode::BAD_REQUEST, e.to_string())),
    }
}

// ---- Context Items (L1/L2 Full CRUD + Archive) ----

#[derive(Deserialize)]
struct ItemsQuery {
    kind: Option<String>,
    #[serde(default)]
    include_archived: bool,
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
    let dtos: Vec<Value> = items
        .into_iter()
        .filter(|i| q.include_archived || i.status == ItemStatus::Active)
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
    maybe_auto_reproject(&state);
    Ok(Json(
        json!({ "id": item.id, "title": item.title, "scenes": item.scenes }),
    ))
}

#[derive(Deserialize)]
struct UpdateItemReq {
    title: Option<String>,
    body: Option<String>,
    scenes: Option<Vec<String>>,
    priority: Option<Priority>,
    status: Option<ItemStatus>,
}

async fn update_item(
    State(state): State<AppState>,
    AxumPath((kind_raw, id)): AxumPath<(String, String)>,
    Json(req): Json<UpdateItemReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let kind = parse_kind(&kind_raw)?;
    let updated = state
        .store
        .update_context_item(
            kind,
            &id,
            req.title,
            req.body,
            req.scenes,
            req.priority,
            req.status,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
        let _ = idx.rebuild(&state.store);
    }
    maybe_auto_reproject(&state);
    Ok(Json(json!({
        "id": updated.id,
        "kind": updated.kind,
        "title": updated.title,
        "scenes": updated.scenes,
        "priority": updated.priority,
        "status": updated.status,
        "body": updated.body,
    })))
}

async fn delete_item(
    State(state): State<AppState>,
    AxumPath((kind_raw, id)): AxumPath<(String, String)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let kind = parse_kind(&kind_raw)?;
    let deleted = state
        .store
        .delete_context_item(kind, &id)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
        let _ = idx.rebuild(&state.store);
    }
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "deleted": deleted, "id": id })))
}

fn parse_kind(raw: &str) -> Result<ContextKind, (StatusCode, Json<Value>)> {
    match raw {
        "memory" => Ok(ContextKind::Memory),
        "methodology" => Ok(ContextKind::Methodology),
        other => Err(api_err(
            StatusCode::BAD_REQUEST,
            format!("invalid kind '{other}'"),
        )),
    }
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
    idx.sync_if_stale(&state.store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let hits = idx
        .search(&q.q, &scenes, None, 25)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "hits": hits })))
}

// ---- Skills (L3 Full CRUD) ----

async fn list_skills(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let skills = state
        .store
        .list_skills()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "skills": skills })))
}

async fn get_skill(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (meta, content) = state
        .store
        .load_skill_body(&name)
        .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
    let body = pcontext_core::markdown::split_frontmatter(&content, &meta.skill_md_path)
        .map(|(_, b)| b.to_string())
        .unwrap_or_else(|_| content.clone());
    Ok(Json(
        json!({ "skill": meta, "content": content, "body": body }),
    ))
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
    maybe_auto_reproject(&state);
    Ok(Json(
        json!({ "name": req.name, "scenes": scenes, "path": path }),
    ))
}

#[derive(Deserialize)]
struct UpdateSkillReq {
    description: Option<String>,
    scenes: Option<Vec<String>>,
    body: Option<String>,
}

async fn update_skill(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
    Json(req): Json<UpdateSkillReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let meta = state
        .store
        .update_skill(&name, req.description, req.scenes, req.body)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "skill": meta })))
}

async fn delete_skill(
    State(state): State<AppState>,
    AxumPath(name): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let deleted = state
        .store
        .delete_skill(&name)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "deleted": deleted, "name": name })))
}

// ---- Harnesses, Custom Adapters & Bindings ----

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

async fn reproject_all_harnesses(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let store = state.store.clone();
    let home = state.home_dir.clone();
    let bin = state.pcontext_bin.clone();
    let (reprojected, errors) =
        tokio::task::spawn_blocking(move || reproject_all_sync(&store, &home, &bin))
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    state.emit(DaemonEvent::ContextChanged);
    Ok(Json(json!({
        "reprojected": reprojected,
        "errors": errors,
    })))
}

#[derive(Deserialize)]
struct AttachReq {
    scenes: Vec<String>,
    #[serde(default)]
    vault: VaultAccess,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    max_tokens: Option<usize>,
    #[serde(default)]
    write_policy: Option<WritePolicy>,
    #[serde(default)]
    allowed_scenes: Option<Vec<String>>,
    #[serde(default)]
    ephemeral_ttl_seconds: Option<u64>,
}

fn build_merged_binding(
    store: &pcontext_core::PContextStore,
    id: &str,
    req: &AttachReq,
) -> HarnessBinding {
    let mut binding = store
        .get_binding(id)
        .unwrap_or_else(|_| HarnessBinding::new(id.to_string(), req.scenes.clone(), req.vault));
    binding.scenes = req.scenes.clone();
    binding.vault.policy = req.vault;
    if req.vault == VaultAccess::Deny {
        binding.vault.allowed_scenes.clear();
    } else if let Some(ref allowed) = req.allowed_scenes {
        binding.vault.allowed_scenes = allowed.clone();
    } else if binding.vault.allowed_scenes.is_empty() {
        binding.vault.allowed_scenes = req.scenes.clone();
    }
    if let Some(max_tok) = req.max_tokens {
        binding.projection.max_static_tokens = max_tok.clamp(200, 16_000);
    }
    if let Some(wp) = req.write_policy {
        binding.write_policy = wp;
    }
    if let Some(ttl) = req.ephemeral_ttl_seconds {
        binding.vault.ephemeral_ttl_seconds = ttl.clamp(5, 300);
    }
    binding
}

async fn preview_harness(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AttachReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let binding = build_merged_binding(&state.store, &id, &req);
    let compiled = compile_for_binding(&state.store, &binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let plan = registry
        .plan_attach(&state.store, &binding, &compiled)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({
        "plan": plan,
        "compiled": compiled,
    })))
}

async fn attach_harness(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AttachReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut binding = build_merged_binding(&state.store, &id, &req);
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
        return Ok(Json(json!({ "plan": plan, "compiled": compiled })));
    }
    binding.last_projected_fingerprint = Some(compiled.content_fingerprint.clone());
    binding.last_projected_at = Some(Utc::now());
    state
        .store
        .save_binding(&binding)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let report = registry
        .attach(&state.store, &binding, &compiled)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    state.emit(DaemonEvent::ContextChanged);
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
    state.emit(DaemonEvent::ContextChanged);
    Ok(Json(json!({ "report": report })))
}

#[derive(Deserialize)]
struct CreateAdapterReq {
    id: String,
    display_name: String,
    #[serde(default)]
    detect_paths: Vec<String>,
    instructions_path: Option<String>,
    skills_dir: Option<String>,
    mcp_path: Option<String>,
    #[serde(default = "default_json_fmt")]
    mcp_format: ConfigFormat,
    #[serde(default = "default_mcp_key")]
    mcp_key_path: String,
    #[serde(default)]
    harvest_globs: Vec<String>,
}

fn default_json_fmt() -> ConfigFormat {
    ConfigFormat::Json
}

fn default_mcp_key() -> String {
    "mcpServers.pcontext".to_string()
}

fn req_to_adapter_spec(id: String, req: CreateAdapterReq) -> AdapterSpec {
    let globs: Vec<String> = req
        .harvest_globs
        .into_iter()
        .map(|g| g.trim().to_string())
        .filter(|g| !g.is_empty())
        .collect();
    AdapterSpec {
        id,
        display_name: req.display_name,
        detect_paths: req.detect_paths,
        instructions: req
            .instructions_path
            .filter(|s| !s.trim().is_empty())
            .map(|path| pcontext_adapters::types::InstructionsSpec {
                path,
                mode: InstructionMode::ManagedFence,
            }),
        skills: req
            .skills_dir
            .filter(|s| !s.trim().is_empty())
            .map(|dir| pcontext_adapters::types::SkillsSpec { dir }),
        mcp: req.mcp_path.filter(|s| !s.trim().is_empty()).map(|path| {
            pcontext_adapters::types::McpConfigSpec {
                path,
                format: req.mcp_format,
                key_path: req.mcp_key_path,
                include_transport_field: req.mcp_format == ConfigFormat::Yaml,
            }
        }),
        harvest: if globs.is_empty() {
            None
        } else {
            Some(pcontext_adapters::types::HarvestSpec {
                globs,
                compression: "none".to_string(),
                format: "jsonl".to_string(),
            })
        },
    }
}

async fn list_adapters(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let custom: Vec<AdapterSpec> = registry
        .list_specs()
        .into_iter()
        .filter(|(_, src)| *src == AdapterSource::Declarative)
        .map(|(spec, _)| spec)
        .collect();
    Ok(Json(json!({
        "custom": custom,
        "templates": harness_templates(),
    })))
}

async fn create_custom_adapter(
    State(state): State<AppState>,
    Json(req): Json<CreateAdapterReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let id = req.id.clone();
    let spec = req_to_adapter_spec(id, req);
    let path = AdapterRegistry::save_custom_adapter(&state.store, &spec)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "adapter": spec, "path": path })))
}

async fn update_custom_adapter(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CreateAdapterReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let spec = req_to_adapter_spec(id, req);
    let path = AdapterRegistry::save_custom_adapter(&state.store, &spec)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "adapter": spec, "path": path })))
}

async fn delete_custom_adapter(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let deleted = AdapterRegistry::delete_custom_adapter(&state.store, &id)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "deleted": deleted, "id": id })))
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
    title: Option<String>,
    body: Option<String>,
    scenes: Option<Vec<String>>,
    kind: Option<ContextKind>,
    priority: Option<Priority>,
    promote_as_skill: Option<String>,
}

async fn approve_inbox(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ApproveInboxReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let outcome = state
        .store
        .approve_inbox_full(
            &id,
            req.title,
            req.body,
            req.scenes,
            req.kind,
            req.priority,
            req.promote_as_skill,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
        let _ = idx.rebuild(&state.store);
    }
    if let Ok(pending) = state.store.list_inbox(true) {
        state.emit(DaemonEvent::InboxUpdated {
            pending_count: pending.len(),
        });
    }
    maybe_auto_reproject(&state);
    match outcome {
        ApprovedOutcome::Context(item) => Ok(Json(json!({
            "approved": item.id,
            "target": "context",
            "kind": item.kind,
            "scenes": item.scenes
        }))),
        ApprovedOutcome::Skill(meta) => Ok(Json(json!({
            "approved": meta.name,
            "target": "skill",
            "scenes": meta.scenes
        }))),
    }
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

#[derive(Deserialize)]
struct BatchInboxReq {
    ids: Vec<String>,
    /// "approve" | "dismiss"
    action: String,
}

async fn batch_inbox(
    State(state): State<AppState>,
    Json(req): Json<BatchInboxReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut processed = 0usize;
    let mut errors = Vec::new();
    let approve = req.action == "approve";
    for id in &req.ids {
        let res = if approve {
            state.store.approve_inbox_candidate(id, None).map(|_| ())
        } else {
            state.store.dismiss_inbox_candidate(id)
        };
        match res {
            Ok(()) => processed += 1,
            Err(e) => errors.push(format!("{id}: {e}")),
        }
    }
    if approve && processed > 0 {
        if let Ok(mut idx) = SearchIndex::open_for_store(&state.store) {
            let _ = idx.rebuild(&state.store);
        }
        maybe_auto_reproject(&state);
    }
    if let Ok(pending) = state.store.list_inbox(true) {
        state.emit(DaemonEvent::InboxUpdated {
            pending_count: pending.len(),
        });
    }
    Ok(Json(json!({ "processed": processed, "errors": errors })))
}

// ---- L0 Encrypted Vault ----

async fn vault_status(State(state): State<AppState>) -> Json<Value> {
    let initialized = VaultStore::is_initialized(&state.store);
    let unlock_mode = VaultStore::load_header(&state.store)
        .ok()
        .map(|h| h.unlock_mode);
    let auto_lock_minutes = state
        .store
        .load_config()
        .map(|c| c.vault_auto_lock_minutes)
        .unwrap_or(15);
    Json(json!({
        "initialized": initialized,
        "unlocked": state.is_vault_unlocked(),
        "unlock_mode": unlock_mode,
        "auto_lock_minutes": auto_lock_minutes,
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
    state.touch_vault_activity();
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
    state.touch_vault_activity();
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
    headers: HeaderMap,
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
        require_admin(&state, &headers)?;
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

#[derive(Deserialize)]
struct VaultUpdateRecordReq {
    kind: Option<VaultItemKind>,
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
    headers: HeaderMap,
    Json(req): Json<VaultPutRecordReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_admin(&state, &headers)?;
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

async fn vault_update_record(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<VaultUpdateRecordReq>,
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
    let existing = vault
        .get_metadata(&id)
        .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
    let effective_kind = if existing.has_blob {
        VaultItemKind::Asset
    } else {
        req.kind.unwrap_or(existing.kind)
    };
    let meta = vault
        .put_record(
            &id,
            effective_kind,
            &req.label,
            &scenes,
            req.policy,
            req.fields,
            req.notes,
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

async fn vault_reveal_secret(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let meta = vault
        .get_metadata(&id)
        .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
    let secret = vault
        .reveal_secret(&id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "meta": meta, "secret": secret })))
}

async fn vault_preview_blob(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return api_err(StatusCode::LOCKED, "vault is locked").into_response();
    };
    match vault.read_blob_bytes(&id) {
        Ok((bytes, mime)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (
                    header::CACHE_CONTROL,
                    "no-store, no-cache, must-revalidate".to_string(),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => api_err(StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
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

/// Queue a non-blocking demo JIT approval card so users can test real-time SSE + Desktop popups.
async fn simulate_vault_approval(State(state): State<AppState>) -> Json<Value> {
    let request_id = Uuid::new_v4().to_string();
    let now = Utc::now();
    let view = PendingApprovalView {
        request_id: request_id.clone(),
        harness: "dsh".to_string(),
        scene: "life-admin".to_string(),
        item_id: "demo-id-card".to_string(),
        item_label: "Simulated KYC Verification Request".to_string(),
        fields: vec!["full_name".into(), "phone".into()],
        include_blob: true,
        reason: "Self-test: verify real-time JIT approval popup & audit trail".to_string(),
        created_at: now,
        expires_at: now + ChronoDuration::seconds(60),
    };
    let (tx, rx) = oneshot::channel::<ApprovalDecision>();
    state.pending_approvals.lock().await.insert(
        request_id.clone(),
        PendingApprovalEntry {
            view: view.clone(),
            tx,
        },
    );
    state.emit(DaemonEvent::ApprovalRequested {
        approval: view.clone(),
    });

    let state_bg = state.clone();
    let req_id_bg = request_id.clone();
    tokio::spawn(async move {
        let decision = tokio::time::timeout(Duration::from_secs(60), rx).await;
        state_bg.pending_approvals.lock().await.remove(&req_id_bg);
        let outcome = match decision {
            Ok(Ok(d)) if d.approved => AuditOutcome::Approved,
            Ok(Ok(_)) | Ok(Err(_)) => AuditOutcome::Denied,
            Err(_) => AuditOutcome::Expired,
        };
        if let Ok(audit) = AuditLog::open(&state_bg.store.runtime_dir().join("audit.sqlite")) {
            let _ = audit.record(
                "dsh",
                "life-admin",
                "demo-id-card",
                &["full_name".into(), "phone".into()],
                "Self-test: JIT approval popup",
                outcome,
                None,
            );
        }
        state_bg.emit(DaemonEvent::ApprovalResolved {
            request_id: req_id_bg,
            outcome: outcome.to_string(),
        });
    });

    Json(json!({ "simulated": true, "approval": view }))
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

    let (item_label, matched_scene) = {
        let guard = state.vault.lock().unwrap();
        let Some(ref vault) = *guard else {
            // Proactively wake up Desktop App / Web UI so the user knows an agent is waiting!
            state.emit(DaemonEvent::VaultUnlockRequired {
                harness: req.harness.clone(),
                item_id: req.item_id.clone(),
                reason: req.reason.clone(),
            });
            return Err(api_err(
                StatusCode::LOCKED,
                "vault is locked; notified PContext Desktop/Web UI — unlock the vault and retry",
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
  <p>The local Rust daemon API is active at <code>/api/health</code>.</p>
  <div class="card">
    <strong>Build the full Rust Leptos WASM Web UI:</strong>
    <pre><code>cd crates/pcontext-ui && trunk build --release</code></pre>
    <p>Then rebuild or restart <code>pcontext daemon</code> / <code>PContext Desktop</code>.</p>
  </div>
</body>
</html>
"#;
