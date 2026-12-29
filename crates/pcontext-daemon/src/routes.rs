use std::collections::BTreeMap;
use std::convert::Infallible;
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
    AdapterRegistry, AdapterSource, AdapterSpec, ConfigFormat, InstructionMode,
};
use pcontext_core::{
    new_context_item, slugify, ApprovedOutcome, ContextKind, CoreError, DistillSettings,
    HarnessBinding, ItemStatus, Priority, Scene, SceneDefaults, SearchIndex, VaultAccess,
    VaultScope, WritePolicy,
};
use pcontext_distill::{run_sync, test_llm_connection, LlmDistillConfig, SyncOptions};
use pcontext_vault::{zeroize_and_remove_file, AuditLog, AuditOutcome, VaultItemKind, VaultStore};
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

include!(concat!(env!("OUT_DIR"), "/web.rs"));

pub fn build_router(state: AppState) -> Router {
    let public_and_mcp_api = Router::new()
        .route("/health", get(health))
        .route("/auth/status", get(auth_status))
        .route("/auth/session", post(auth_session))
        // GET /vault/items?binding=<id> is MCP-callable (metadata only, strictly scoped);
        // GET /vault/items (without binding) and POST /vault/items enforce Admin Session Token inline.
        .route("/vault/items", get(vault_list_items).post(vault_put_record))
        // MCP JIT approval request: never reveals data without human approval in authenticated UI.
        .route(
            "/moments/agent/request",
            post(crate::moments::agent::request),
        )
        .route(
            "/moments/agent/propose",
            post(crate::moments::agent::propose),
        )
        .route("/approvals/request", post(request_vault_approval));

    let admin_api = Router::new()
        // Overview & settings
        .route("/overview", get(overview))
        .route("/moments", get(crate::moments::list))
        .route(
            "/moments/write",
            post(crate::moments::write)
                .layer(axum::extract::DefaultBodyLimit::max(34 * 1024 * 1024)),
        )
        .route(
            "/moments/inspect",
            post(crate::moments::inspect)
                .layer(axum::extract::DefaultBodyLimit::max(17 * 1024 * 1024)),
        )
        .route("/moments/remove", post(crate::moments::delete))
        .route("/moments/:id/photo/:photo", get(crate::moments::image))
        .route("/moments/passages", post(crate::moments::passages))
        .route("/moments/generate", post(crate::moments::generate))
        .route("/moments/decide", post(crate::moments::agent::decide))
        .route("/demo/finish", post(finish_demo))
        .route("/settings", get(get_settings).post(save_settings))
        .route("/learning", get(crate::learning::overview))
        .route("/learning/preview", post(crate::learning::preview))
        .route("/learning/feedback", post(crate::learning::feedback))
        .route("/learning/tune", post(crate::learning::tune))
        .route("/learning/propose", post(crate::learning::propose))
        .route("/learning/clear", post(crate::learning::clear))
        .route("/settings/test-llm", post(test_llm_settings))
        .route("/backup", post(crate::migration::run))
        .route("/backup/send", post(crate::transfer::send))
        .route(
            "/backup/inspect",
            post(crate::transfer::inspect).layer(axum::extract::DefaultBodyLimit::max(
                crate::transfer::MAX_FILE + 8192,
            )),
        )
        .route("/backup/receive", post(crate::transfer::receive))
        // Scenes (Full CRUD)
        .route("/scenes", get(list_scenes).post(create_scene))
        .route("/scenes/:id/usage", get(scene_usage))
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
        .route("/agent-files/project", post(agent_files_api::project_file))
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
        .route("/distill/preview", post(crate::distill_preview::preview))
        .route("/distill/status", post(crate::distill_preview::status))
        .route("/distill/cancel", post(crate::distill_preview::cancel))
        .route("/distill/queue", post(crate::distill_preview::queue))
        .route(
            "/distill/private",
            post(crate::distill_preview::save_private),
        )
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
        .route(
            "/vault/assets",
            post(vault_put_asset).layer(axum::extract::DefaultBodyLimit::max(24 * 1024 * 1024)),
        )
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
    if state.demo_end.is_some() {
        let path = req.uri().path().trim_start_matches("/api/");
        let feature = path.trim_start_matches('/').split('/').next().unwrap_or("");
        let progress = state.demo_memories
            && matches!(
                path.trim_start_matches('/'),
                "distill/cancel" | "distill/status"
            );
        let passage_only = state.demo_tools
            && matches!(
                path.trim_start_matches('/'),
                "distill/preview" | "distill/status" | "distill/cancel" | "distill/queue"
            );
        if matches!(feature, "backup" | "vault" | "adapters" | "sync")
            || (feature == "moments"
                && (!state.demo_memories
                    || path.ends_with("/passages")
                    || path.contains("/agent/")))
            || (feature == "distill" && !passage_only && !progress)
            || (feature == "settings" && req.method() != axum::http::Method::GET)
        {
            return api_err(
                StatusCode::FORBIDDEN,
                "临时体验未开放此操作。 / This feature is disabled in the disposable demo.",
            )
            .into_response();
        }
    }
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

    let mut resp = next.run(req).await;
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate"),
    );
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp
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
        || lower == format!("http://[::1]:{listen_port}")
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
    if req.uri().path().starts_with("/vault/") && req.uri().path() != "/vault/status" {
        state.touch_vault_activity();
    }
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
                if k.trim() == format!("{SESSION_COOKIE_NAME}_{}", state.listen_port())
                    && state.verify_admin_token(v.trim())
                {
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

fn session_cookie_header(state: &AppState) -> HeaderValue {
    let token = state.admin_token();
    let port = state.listen_port();
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE_NAME}_{port}={token}; HttpOnly; SameSite=Strict; Path=/api"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[derive(Deserialize)]
struct AuthQuery {
    token: Option<String>,
    ticket: Option<String>,
}

async fn auth_redirect(State(state): State<AppState>, Query(q): Query<AuthQuery>) -> Response {
    if q.ticket.is_none() && q.token.is_none() {
        return Redirect::to("/").into_response();
    }
    if !(q
        .ticket
        .as_deref()
        .is_some_and(|t| crate::launch::consume_ticket(&state, t))
        || q.token
            .as_deref()
            .is_some_and(|t| state.verify_admin_token(t.trim())))
    {
        return (
            StatusCode::UNAUTHORIZED,
            "Invalid or expired PContext session token.",
        )
            .into_response();
    }
    let mut resp = Redirect::to("/").into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp.headers_mut()
        .insert(header::SET_COOKIE, session_cookie_header(&state));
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
    resp.headers_mut()
        .insert(header::SET_COOKIE, session_cookie_header(&state));
    resp
}

pub(crate) fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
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

/// A private edit can change *counts*, never a work rule, project file or
/// skill. Refresh only affected tools and leave their mount revision alone
/// when the generated instructions stay identical.
pub(crate) fn directory_changed(state: &AppState, affected: &[String]) {
    if !affected.is_empty() && state.store.load_config().is_ok_and(|c| c.auto_reproject) {
        let store = &state.store;
        if let (Ok(bindings), Ok(registry), Ok(snapshot)) = (
            store.list_bindings(),
            AdapterRegistry::load(store, state.home_dir.clone(), state.pcontext_bin.clone()),
            pcontext_core::CompilationSnapshot::load(store),
        ) {
            for mut b in bindings
                .into_iter()
                .filter(|b| b.enabled && b.projection.mcp)
            {
                let Ok(compiled) = registry.compile_snapshot(&snapshot, &b) else {
                    continue;
                };
                if b.last_projected_fingerprint.as_deref() == Some(&compiled.content_fingerprint)
                    || !affected
                        .iter()
                        .any(|id| compiled.vault_scope.access(id) != VaultAccess::Deny)
                {
                    continue;
                }
                // A failed automatic refresh remains visible as out of sync.
                let _ = registry.attach_and_save(store, &mut b, &compiled);
            }
        }
    }
    state.emit(DaemonEvent::ContextChanged);
}

fn visible_scenes(item: &pcontext_vault::VaultItemMeta) -> &[String] {
    if item.policy == VaultAccess::Deny {
        &[]
    } else {
        &item.scenes
    }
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

    for mut b in bindings.into_iter().filter(|b| b.enabled) {
        match registry.compile(store, &b) {
            Ok(compiled) => match registry.attach_and_save(store, &mut b, &compiled) {
                Ok(report) if report.skills_skipped_conflicts.is_empty() => {
                    reprojected.push(b.harness)
                }
                Ok(report) => errors.push(format!(
                    "{}: Skill conflict: {}",
                    b.harness,
                    report.skills_skipped_conflicts.join(", ")
                )),
                Err(e) => errors.push(format!("{}: {e}", b.harness)),
            },
            Err(e) => errors.push(format!("{}: {e}", b.harness)),
        }
    }
    pcontext_adapters::projects::sync_projects(store, &registry, &mut reprojected, &mut errors)
        .map_err(|e| e.to_string())?;
    Ok((reprojected, errors))
}

// ---- Health & Overview ----

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "instance": state.instance,
    }))
}

async fn finish_demo(State(state): State<AppState>) -> Response {
    if let Some(end) = &state.demo_end {
        state.stop_distillation();
        end.notify_one();
        Json(json!({"ending":true})).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn overview(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state
        .store
        .ensure_initialized()
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let cfg = state.store.load_config().unwrap_or_default();
    let snapshot = pcontext_core::CompilationSnapshot::load(&state.store)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let active_memories = snapshot.item_count(ContextKind::Memory, false);
    let active_methodologies = snapshot.item_count(ContextKind::Methodology, false);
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
    let harvest_sources: Vec<_> = detected
        .iter()
        .filter(|d| {
            d.installed
                && registry
                    .get(&d.id)
                    .is_ok_and(|s| s.harvest.as_ref().is_some_and(|h| !h.globs.is_empty()))
                && !bindings
                    .iter()
                    .any(|b| b.harness == d.id && (!b.enabled || !b.harvest.enabled))
        })
        .map(|d| (d.id.clone(), d.display_name.clone()))
        .collect();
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

    let project_issues = pcontext_adapters::projects::projection_issues(
        &state.store,
        &registry,
        &cfg.projects,
        &snapshot,
    );
    let mut binding_budgets = serde_json::Map::new();
    let mut out_of_sync_harnesses = Vec::new();
    for b in &bindings {
        match registry.compile_snapshot(&snapshot, b) {
            Err(e) => {
                out_of_sync_harnesses.push(b.harness.clone());
                binding_budgets.insert(b.harness.clone(),json!({"used":0,"max":b.projection.max_static_tokens,"included_items":0,"omitted_items":0,"out_of_sync":true,"issues":[e.to_string()]}));
            }
            Ok(comp) => {
                let issues = registry
                    .projection_issues(&state.store, b, &comp)
                    .unwrap_or_else(|e| vec![e.to_string()]);
                let is_stale = !issues.is_empty()
                    || b.last_projected_fingerprint.as_deref() != Some(&comp.content_fingerprint);
                if is_stale {
                    out_of_sync_harnesses.push(b.harness.clone());
                }
                let prompt = comp
                    .private_assets
                    .instructions(b, comp.vault_scope.maximum());
                let in_file = b.projection.static_instructions
                    && !prompt.is_empty()
                    && comp.static_markdown.contains(&prompt);
                let compact = comp.private_assets.compact(comp.vault_scope.maximum());
                let short_preview = if b.projection.static_instructions
                    && !in_file
                    && !compact.is_empty()
                    && comp.static_markdown.contains(&compact)
                {
                    compact
                } else {
                    String::new()
                };
                binding_budgets.insert(
                    b.harness.clone(),
                    json!({
                        "resolved_scenes": comp.resolved_scenes,
                        "vault_policy":comp.vault_scope.maximum(),
                        "vault_scope":comp.vault_scope,
                        "private_assets":comp.private_assets,
                        "asset_instructions":prompt,
                        "asset_in_file":in_file,
                        "short_asset_instructions":short_preview,
                        "used": comp.estimated_tokens,
                        "max": b.projection.max_static_tokens,
                        "included_items": comp.included_items,
                        "existing_items": comp.existing_items,
                        "omitted_items": comp.omitted_items,
                        "out_of_sync": is_stale,
                        "issues": issues,
                    }),
                );
            }
        }
    }

    Ok(Json(json!({
        "home": state.store.root(),
        "standard_home":state.store.root() == state.home_dir.join(".pcontext"),
        "demo":state.demo_end.is_some(),
        "demo_tools":state.demo_tools,
        "demo_memories":state.demo_memories,
        "counts": {
            "scenes":snapshot.scene_count(),
            "memories": active_memories,
            "methodologies": active_methodologies,
            "skills": snapshot.skill_count(),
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
        "project_issues":project_issues,
        "harvest_sources":harvest_sources,
        "harnesses": detected,
        "bindings": bindings,
        "binding_budgets": binding_budgets,
        "custom_adapters": custom_adapters,
        "harness_templates": pcontext_adapters::builtins::harness_templates_for_home(&state.home_dir),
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
    let env_key_present = cfg.distill.provider == pcontext_core::ModelSource::Api
        && !cfg.distill.api_key_env.trim().is_empty()
        && std::env::var(&cfg.distill.api_key_env)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
    let operations = pcontext_core::operations::recent(&state.store)
        .map_err(|e| {
            eprintln!("PContext operation history unavailable: {e}");
        })
        .ok();
    Ok(Json(json!({
        "config": cfg,
        "operations": operations,
        "env_key_present": env_key_present,
        "installed_cli": pcontext_core::ModelSource::CLI.into_iter()
            .map(|p|(p.id(),pcontext_distill::native::cli_path(p).is_some())).collect::<BTreeMap<_,_>>(),
        "keychain_configured":cfg.distill.keychain_id.is_some(),
    })))
}

#[derive(Deserialize)]
struct SaveSettingsReq {
    api_key: Option<String>,
    #[serde(default)]
    clear_key: bool,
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
    let _lock = state
        .store
        .lock("settings")
        .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
    let mut cfg = state
        .store
        .load_config()
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let saved = cfg.distill.clone();
    if let Some(mut d) = req.distill {
        d.model = d.model.trim().to_string();
        d.base_url = d.base_url.trim().trim_end_matches('/').to_string();
        d.api_key_env = d.api_key_env.trim().into();
        d.cli_model = d.cli_model.trim().into();
        if d.via_binding && d.provider == pcontext_core::ModelSource::Api {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "API mode cannot use a tool binding",
            ));
        }
        if d.enabled && d.via_binding {
            pcontext_distill::native::Mount::load(&state.store, d.provider)
                .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
        }
        if d.provider != pcontext_core::ModelSource::Api {
            if d.cli_model.starts_with('-')
                || d.cli_model.len() > 160
                || d.cli_model.chars().any(char::is_control)
            {
                return Err(api_err(StatusCode::BAD_REQUEST, "Invalid CLI model name"));
            }
            d.model = saved.model.clone();
            d.base_url = saved.base_url.clone();
            d.api_key_env = saved.api_key_env.clone();
        } else if d.enabled || req.api_key.as_ref().is_some_and(|key| !key.is_empty()) {
            LlmDistillConfig::validate_url(&d.base_url)
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
            if d.model.is_empty() {
                return Err(api_err(StatusCode::BAD_REQUEST, "Model name required"));
            }
        }
        // A UI request never chooses a Keychain item by ID.
        d.keychain_id = saved.keychain_id.clone();
        cfg.distill = d;
    }
    let roots_changed = req.workspace_roots.is_some();
    if let Some(roots) = req.workspace_roots {
        let mut validated = Vec::new();
        for root in roots {
            let root = root.trim();
            if root.is_empty() {
                continue;
            }
            let dir = pcontext_adapters::surgical::expand_home(root, &state.home_dir);
            if (!dir.is_absolute() || !dir.is_dir())
                && !cfg.workspace_roots.iter().any(|r| r == root)
            {
                return Err(api_err(StatusCode::BAD_REQUEST,"Directory unavailable. Use an absolute path or ~/… / 目录不存在，请使用绝对路径或 ~/…"));
            }
            if !validated.iter().any(|r| r == root) {
                validated.push(root.to_string());
            }
        }
        cfg.workspace_roots = validated;
    }
    if roots_changed
        && cfg.projects.iter().any(|p| {
            !cfg.workspace_roots.iter().any(|root| {
                pcontext_adapters::surgical::expand_home(root, &state.home_dir)
                    .canonicalize()
                    .is_ok_and(|root| p.path.starts_with(root))
            })
        })
    {
        return Err(api_err(
            StatusCode::CONFLICT,
            "Detach project rules before removing their workspace / 请先解除该工作区的项目挂载",
        ));
    }
    if let Some(mins) = req.vault_auto_lock_minutes {
        cfg.vault_auto_lock_minutes = mins.min(24 * 60);
    }
    if let Some(auto) = req.auto_reproject {
        cfg.auto_reproject = auto;
    }
    let replacement = req
        .api_key
        .map(zeroize::Zeroizing::new)
        .filter(|s| !s.trim().is_empty());
    if cfg.distill.provider != pcontext_core::ModelSource::Api
        && (req.clear_key || replacement.is_some())
    {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "CLI mode does not change API keys / CLI 模式不修改 API 密钥",
        ));
    }
    if req.clear_key && replacement.is_some() {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Choose save or remove, not both",
        ));
    }
    if saved.keychain_id.is_some()
        && cfg.distill.base_url != saved.base_url.trim_end_matches('/')
        && !req.clear_key
        && replacement.is_none()
    {
        return Err(api_err(StatusCode::CONFLICT,"Remove or replace the stored key before changing provider / 更改地址前请先移除或更换已保存的密钥"));
    }
    if req.clear_key {
        cfg.distill.keychain_id = None;
    }
    if let Some(key) = replacement {
        let id = Uuid::new_v4().to_string();
        let account = LlmDistillConfig::account(&id, &cfg.distill.base_url);
        pcontext_vault::keychain::save_verified(
            pcontext_distill::LLM_SERVICE,
            &account,
            key.trim(),
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        cfg.distill.keychain_id = Some(id);
    }
    if let Err(e) = state.store.save_config(&cfg) {
        if cfg.distill.keychain_id != saved.keychain_id {
            if let Some(id) = &cfg.distill.keychain_id {
                let _ = pcontext_vault::keychain::delete(
                    pcontext_distill::LLM_SERVICE,
                    &LlmDistillConfig::account(id, &cfg.distill.base_url),
                );
            }
        }
        return Err(api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }
    if saved.keychain_id != cfg.distill.keychain_id {
        if let Some(id) = saved.keychain_id {
            if let Err(e) = pcontext_vault::keychain::delete(
                pcontext_distill::LLM_SERVICE,
                &LlmDistillConfig::account(&id, &saved.base_url),
            ) {
                let mut previous = cfg.clone();
                previous.distill.keychain_id = Some(id);
                previous.distill.base_url = saved.base_url;
                state
                    .store
                    .save_config(&previous)
                    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                if let Some(id) = cfg.distill.keychain_id {
                    let _ = pcontext_vault::keychain::delete(
                        pcontext_distill::LLM_SERVICE,
                        &LlmDistillConfig::account(&id, &cfg.distill.base_url),
                    );
                }
                return Err(api_err(StatusCode::BAD_REQUEST, e.to_string()));
            }
        }
    }
    Ok(Json(
        json!({ "config": cfg, "keychain_configured":cfg.distill.keychain_id.is_some() }),
    ))
}

#[derive(Deserialize, Default)]
struct TestLlmReq {
    distill: Option<DistillSettings>,
    api_key: Option<String>,
    #[serde(default)]
    clear_key: bool,
}

async fn test_llm_settings(
    State(state): State<AppState>,
    Json(req): Json<TestLlmReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let saved = state
        .store
        .load_config()
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?
        .distill;
    let mut settings = req.distill.unwrap_or_else(|| saved.clone());
    settings.enabled = true;
    settings.keychain_id = if !req.clear_key
        && settings.base_url.trim_end_matches('/') == saved.base_url.trim_end_matches('/')
    {
        saved.keychain_id
    } else {
        None
    };
    if settings.provider == pcontext_core::ModelSource::Api {
        LlmDistillConfig::validate_url(&settings.base_url)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    }
    if settings.provider == pcontext_core::ModelSource::Api && settings.model.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "Model name required"));
    }
    let llm_cfg = if settings.provider != pcontext_core::ModelSource::Api {
        LlmDistillConfig::configured(&state.store, &settings)
            .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?
    } else if let Some(api_key) = req.api_key.filter(|s| !s.trim().is_empty()) {
        LlmDistillConfig {
            provider: pcontext_core::ModelSource::Api,
            binding: None,
            progress: None,
            semantic_review: false,
            api_key,
            base_url: settings.base_url,
            model: settings.model,
        }
    } else {
        LlmDistillConfig::from_hub_or_env(&settings).ok_or_else(||api_err(StatusCode::BAD_REQUEST,"Enter an API key, use the system keychain or configure an environment variable / 请填写密钥、使用系统钥匙串或设置环境变量"))?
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

/// An owner-only preview. Deletion repeats the check under writer locks.
async fn scene_usage(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scene = state.store.get_scene(&id).map_err(scene_error)?;
    let references = state
        .store
        .scene_reference_labels(&id)
        .map_err(scene_error)?;
    Ok(Json(json!({ "scene": scene, "references": references })))
}

fn scene_error(err: CoreError) -> (StatusCode, Json<Value>) {
    let status = match err {
        CoreError::SceneNotFound(_) => StatusCode::NOT_FOUND,
        CoreError::Conflict(_) => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    };
    api_err(status, err.to_string())
}

#[derive(Deserialize)]
struct CreateSceneReq {
    #[serde(default)]
    id: String,
    #[serde(flatten)]
    fields: UpdateSceneReq,
}

#[derive(Deserialize)]
struct UpdateSceneReq {
    #[serde(default)]
    expected: Option<Scene>,
    name: String,
    description: Option<String>,
    inherits: Option<Vec<String>>,
    token_budget: Option<usize>,
    vault_access: Option<VaultAccess>,
}

impl UpdateSceneReq {
    /// A rename should not reset the parents, budget or private access limit.
    fn apply(self, mut scene: Scene) -> Scene {
        scene.name = self.name.trim().to_owned();
        if let Some(description) = self.description {
            scene.description = description.trim().to_owned();
        }
        if let Some(parents) = self.inherits {
            let mut seen = std::collections::HashSet::new();
            scene.inherits = parents
                .into_iter()
                .filter(|p| seen.insert(p.clone()))
                .collect();
        }
        if let Some(budget) = self.token_budget {
            scene.token_budget = budget;
        }
        if let Some(limit) = self.vault_access {
            scene.defaults.vault_access = limit;
        }
        scene
    }
}

async fn create_scene(
    State(state): State<AppState>,
    Json(req): Json<CreateSceneReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let id = if req.id.trim().is_empty() {
        slugify(req.fields.name.trim())
    } else {
        req.id.trim().to_owned()
    };
    let scene = req.fields.apply(Scene {
        id,
        name: String::new(),
        description: String::new(),
        inherits: Vec::new(),
        token_budget: 1800,
        defaults: SceneDefaults::default(),
    });
    state.store.create_scene(&scene).map_err(scene_error)?;
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "scene": scene })))
}

async fn update_scene(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(mut req): Json<UpdateSceneReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let expected = match req.expected.take() {
        Some(scene) => scene,
        None => state.store.get_scene(&id).map_err(scene_error)?,
    };
    if expected.id != id {
        return Err(api_err(StatusCode::BAD_REQUEST, "Mismatched scene ID"));
    }
    let scene = req.apply(expected.clone());
    state
        .store
        .update_scene(&scene, &expected)
        .map_err(scene_error)?;
    maybe_auto_reproject(&state);
    Ok(Json(json!({ "scene": scene })))
}

async fn delete_scene(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    // Older clients send an empty DELETE. Never downgrade a malformed
    // conditional request to an unconditional one.
    let expected = if body.is_empty() {
        None
    } else {
        Some(
            serde_json::from_slice::<Scene>(&body)
                .map_err(|_| api_err(StatusCode::BAD_REQUEST, "Invalid scene snapshot"))?,
        )
    };
    match state.store.delete_scene_checked(&id, expected.as_ref()) {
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
        Err(e) => Err(scene_error(e)),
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
        .create_context_item(&item)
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
pub(crate) struct AttachReq {
    recall: Option<bool>,
    learn_workflows: Option<bool>,
    #[serde(default)]
    static_instructions: Option<bool>,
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

pub(crate) fn build_merged_binding(
    store: &pcontext_core::PContextStore,
    id: &str,
    req: &AttachReq,
) -> HarnessBinding {
    let mut binding = store
        .get_binding(id)
        .unwrap_or_else(|_| HarnessBinding::new(id.to_string(), req.scenes.clone(), req.vault));
    binding.set_scene_scope(req.scenes.clone(), req.vault, req.allowed_scenes.clone());
    if let Some(value) = req.recall {
        binding.recall = value;
    }
    if let Some(value) = req.learn_workflows {
        binding.learn_workflows = value;
    }
    if let Some(enabled) = req.static_instructions {
        binding.projection.static_instructions = enabled;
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
    let mut binding = build_merged_binding(&state.store, &id, &req);
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    registry
        .constrain_binding(&mut binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let compiled = registry
        .compile(&state.store, &binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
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
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    registry
        .constrain_binding(&mut binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let compiled = registry
        .compile(&state.store, &binding)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if req.dry_run {
        let plan = registry
            .plan_attach(&state.store, &binding, &compiled)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        return Ok(Json(json!({ "plan": plan, "compiled": compiled })));
    }
    let report = registry
        .attach_and_save(&state.store, &mut binding, &compiled)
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
        .detach_and_forget(&state.store, &id)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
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

fn req_to_adapter_spec(id: String, req: CreateAdapterReq, home: &std::path::Path) -> AdapterSpec {
    let preset = pcontext_adapters::builtins::harness_templates_for_home(home)
        .into_iter()
        .find(|s| s.id == id);
    let mode = preset
        .as_ref()
        .and_then(|s| s.instructions.as_ref())
        .map_or(InstructionMode::ManagedFence, |i| i.mode);
    let include_transport_field = preset
        .as_ref()
        .and_then(|s| s.mcp.as_ref())
        .map_or(req.mcp_format == ConfigFormat::Yaml, |m| {
            m.include_transport_field
        });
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
            .map(|path| pcontext_adapters::types::InstructionsSpec { path, mode }),
        skills: req
            .skills_dir
            .filter(|s| !s.trim().is_empty())
            .map(|dir| pcontext_adapters::types::SkillsSpec { dir }),
        mcp: req.mcp_path.filter(|s| !s.trim().is_empty()).map(|path| {
            pcontext_adapters::types::McpConfigSpec {
                path,
                format: req.mcp_format,
                key_path: req.mcp_key_path,
                include_transport_field,
            }
        }),
        harvest: if globs.is_empty() {
            None
        } else {
            Some(pcontext_adapters::types::HarvestSpec {
                globs,
                compression: "none".to_string(),
                format: preset
                    .and_then(|s| s.harvest)
                    .map_or_else(|| "jsonl".into(), |h| h.format),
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
        "templates": pcontext_adapters::builtins::harness_templates_for_home(&state.home_dir),
    })))
}

async fn create_custom_adapter(
    State(state): State<AppState>,
    Json(req): Json<CreateAdapterReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let id = req.id.clone();
    let registry = AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if registry.get(&id).is_ok()
        && (!registry.is_preset(&id) || state.store.get_binding(&id).is_ok())
    {
        return Err(api_err(StatusCode::CONFLICT,"Adapter already exists. Edit the existing tool instead. / 工具已存在，请编辑已有配置。"));
    }
    let spec = req_to_adapter_spec(id, req, &state.home_dir);
    let path = AdapterRegistry::save_custom_adapter(&state.store, &spec)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "adapter": spec, "path": path })))
}

async fn update_custom_adapter(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<CreateAdapterReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    pcontext_core::validate_id(&id).map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if !state
        .store
        .adapters_dir()
        .join(format!("{id}.toml"))
        .is_file()
    {
        return Err(api_err(StatusCode::NOT_FOUND, "Unknown custom adapter"));
    }
    if state.store.get_binding(&id).is_ok() {
        return Err(api_err(
            StatusCode::CONFLICT,
            "Detach this tool before changing its paths / 请先断开工具再修改路径",
        ));
    }
    let spec = req_to_adapter_spec(id, req, &state.home_dir);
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
    #[serde(flatten)]
    delivery: crate::distill_preview::Delivery,
    max_sessions: Option<usize>,
    #[serde(default)]
    rescan: bool,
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
    let calls = state.calls.clone();
    let _request = req.delivery.guard();
    let mut opts = SyncOptions {
        harnesses: req.harnesses,
        offline_only: req.offline_only,
        rescan: req.rescan,
        dry_run: req.dry_run,
        max_sessions_per_harness: req.max_sessions.map(|n| n.clamp(1, 20)),
        ..Default::default()
    };

    let report = tokio::task::spawn_blocking(move || {
        let registry = AdapterRegistry::load(&store, home.clone(), bin)?;
        if !opts.offline_only || req.delivery.explicit() {
            let model = req.delivery.resolve_with_progress(&store, &calls)?;
            if model.binding.is_some() && opts.harnesses.len() != 1 {
                return Err(pcontext_distill::DistillError::Distill(
                    "请选择一个会话来源 / Choose one session source".into(),
                ));
            }
            opts.llm_config = Some(model);
        }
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
    let existing = state
        .store
        .list_context_items(None)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let matches = pcontext_core::review::suggestions(&items, &existing);
    Ok(Json(json!({ "candidates": items, "matches":matches })))
}

async fn approve_inbox(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<pcontext_core::ReviewEdit>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if req.project_dir.is_some() && state.demo_end.is_some() {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "Project paths unavailable in demo",
        ));
    }
    let outcome = state
        .store
        .review(&id, req)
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
    if !matches!(req.action.as_str(), "approve" | "dismiss") {
        return Err(api_err(StatusCode::BAD_REQUEST, "Unknown inbox action"));
    }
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
    let scope = if let Some(ref name) = q.binding {
        let binding = state
            .store
            .get_binding(name)
            .map_err(|e| api_err(StatusCode::NOT_FOUND, e.to_string()))?;
        let scope = VaultScope::load(&state.store, &binding)
            .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
        if scope.maximum() == VaultAccess::Deny {
            return Err(api_err(
                StatusCode::FORBIDDEN,
                "Tool or scene denies vault access",
            ));
        }
        Some(scope)
    } else {
        require_admin(&state, &headers)?;
        None
    };

    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let mut items = vault
        .list_metadata(None)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Some(scope) = scope {
        items.retain_mut(|item| {
            // Do not leak other scene labels or advertise more access than the caller has.
            item.scenes
                .retain(|id| scope.access(id) != VaultAccess::Deny);
            let ceiling = item
                .scenes
                .iter()
                .map(|id| scope.access(id))
                .max()
                .unwrap_or_default();
            item.policy = item.policy.min(ceiling);
            item.policy != VaultAccess::Deny
        });
    }
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
struct VaultPutRecordReq {
    #[serde(default)]
    id: String,
    kind: VaultItemKind,
    label: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    policy: VaultAccess,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    notes: Option<String>,
}

#[derive(Deserialize)]
struct VaultUpdateRecordReq {
    expected_updated_at: Option<chrono::DateTime<Utc>>,
    kind: Option<VaultItemKind>,
    label: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    policy: VaultAccess,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    notes: Option<String>,
}

async fn vault_put_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut req): Json<VaultPutRecordReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_admin(&state, &headers)?;
    if req.id.trim().is_empty() {
        req.id = format!("item-{}", Uuid::new_v4().simple());
    }
    let scenes = if req.scenes.is_empty() {
        vec!["life-admin".to_string()]
    } else {
        req.scenes
    };
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    state
        .store
        .validate_scenes(&scenes)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    vault
        .ensure_new_item(&req.id)
        .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
    if req.kind == VaultItemKind::Asset {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Upload an asset using the asset form",
        ));
    }
    let meta = vault
        .write_record(
            &req.id,
            req.kind,
            &req.label,
            &scenes,
            req.policy,
            req.fields,
            req.notes,
            pcontext_vault::RecordWrite::Create,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    drop(guard);
    directory_changed(&state, visible_scenes(&meta));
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
    state
        .store
        .validate_scenes(&scenes)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let effective_kind = if existing.has_blob {
        VaultItemKind::Asset
    } else {
        req.kind.unwrap_or(existing.kind)
    };
    let meta = vault
        .write_record(
            &id,
            effective_kind,
            &req.label,
            &scenes,
            req.policy,
            req.fields,
            req.notes,
            pcontext_vault::RecordWrite::Update(
                req.expected_updated_at.unwrap_or(existing.updated_at),
            ),
        )
        .map_err(|e| {
            api_err(
                if matches!(e, pcontext_vault::VaultError::Changed) {
                    StatusCode::CONFLICT
                } else {
                    StatusCode::BAD_REQUEST
                },
                e.to_string(),
            )
        })?;
    drop(guard);
    let same = existing.kind == meta.kind
        && existing.policy == meta.policy
        && existing.scenes == meta.scenes;
    if same {
        state.emit(DaemonEvent::ContextChanged);
    } else {
        directory_changed(
            &state,
            &[visible_scenes(&existing), visible_scenes(&meta)].concat(),
        );
    }
    Ok(Json(json!({ "item": meta })))
}

#[derive(Deserialize)]
struct VaultPutAssetReq {
    #[serde(default)]
    id: String,
    label: String,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    policy: VaultAccess,
    filename: String,
    content_base64: String,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    notes: Option<String>,
}

async fn vault_put_asset(
    State(state): State<AppState>,
    Json(mut req): Json<VaultPutAssetReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if req.id.trim().is_empty() {
        req.id = format!("file-{}", Uuid::new_v4().simple());
    }
    let bytes = B64
        .decode(req.content_base64.trim())
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("invalid base64: {e}")))?;
    let scenes = if req.scenes.is_empty() {
        vec!["life-admin".to_string()]
    } else {
        req.scenes
    };

    let bytes = zeroize::Zeroizing::new(bytes);
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(api_err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "File exceeds 16 MiB",
        ));
    }
    state
        .store
        .validate_scenes(&scenes)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let guard = state.vault.lock().unwrap();
    let Some(ref vault) = *guard else {
        return Err(api_err(StatusCode::LOCKED, "vault is locked"));
    };
    let meta = vault
        .put_asset_bytes(
            &req.id,
            &req.label,
            &scenes,
            req.policy,
            &req.filename,
            &bytes,
            req.fields,
            req.notes,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    drop(guard);
    directory_changed(&state, visible_scenes(&meta));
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
    let old = vault.get_metadata(&id).ok();
    let deleted = vault
        .delete_item(&id)
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    drop(guard);
    if deleted {
        directory_changed(&state, old.as_ref().map(visible_scenes).unwrap_or_default());
    }
    Ok(Json(json!({ "deleted": deleted, "id": id })))
}

// ---- JIT Approval Broker & Audit Log ----

async fn list_pending_approvals(State(state): State<AppState>) -> Json<Value> {
    let map = state.pending_approvals.lock().await;
    let list: Vec<PendingApprovalView> = map.values().map(|e| e.view.clone()).collect();
    let personal = state
        .personal
        .lock()
        .map(|s| s.request_count())
        .unwrap_or(0);
    Json(json!({ "pending": list, "memory_requests":personal }))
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

    let vault_scope = VaultScope::load(&state.store, &binding)
        .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
    if vault_scope.maximum() != VaultAccess::AskEachTime {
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
            "Tool or scene blocks this request",
        ));
    }
    if req.reason.trim().is_empty() || (req.fields.is_empty() && !req.include_blob) {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Request specific fields or a file and supply a reason",
        ));
    }
    let (item_label, matched_scene, version) = {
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
        // Check the scene before disclosing the existence of a field or attachment.
        let permitted = vault
            .get_metadata(&req.item_id)
            .ok()
            .filter(|meta| meta.policy == VaultAccess::AskEachTime)
            .and_then(|meta| {
                let scene = meta
                    .scenes
                    .iter()
                    .find(|id| vault_scope.access(id) == VaultAccess::AskEachTime)?
                    .clone();
                Some((meta, scene))
            });
        let Some((meta, scene)) = permitted else {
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
                "Item or scene blocks this request",
            ));
        };
        if (req.include_blob && !meta.has_blob)
            || req.fields.iter().any(|f| !meta.field_names.contains(f))
        {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "Requested field or asset is unavailable",
            ));
        }
        (meta.label, scene, meta.updated_at)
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
            // Recheck against the exact scene shown to the user and retain the same
            // guards until release. No locks are held while waiting for a decision.
            let guard = state.vault.lock().unwrap();
            let locked = |domain| {
                state
                    .store
                    .lock(domain)
                    .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))
            };
            let _vault = locked("vault-write")?;
            let _scenes = locked("scenes")?;
            let _bindings = locked("bindings")?;
            let current = state.store.get_binding(&req.harness).ok().filter(|b| {
                VaultScope::load(&state.store, b)
                    .is_ok_and(|scope| scope.access(&matched_scene) == VaultAccess::AskEachTime)
            });
            let still_valid = guard
                .as_ref()
                .and_then(|v| v.get_metadata(&req.item_id).ok())
                .is_some_and(|m| {
                    m.policy == VaultAccess::AskEachTime
                        && m.updated_at == version
                        && m.scenes.contains(&matched_scene)
                });
            let Some(current) = current.filter(|_| still_valid) else {
                let _ = audit.record(
                    &req.harness,
                    &matched_scene,
                    &req.item_id,
                    &req.fields,
                    &req.reason,
                    AuditOutcome::BlockedByPolicy,
                    None,
                );
                state.emit(DaemonEvent::ApprovalResolved {
                    request_id,
                    outcome: "blocked-by-policy".into(),
                });
                return Err(api_err(
                    StatusCode::FORBIDDEN,
                    "Permissions or item changed during review. Request again.",
                ));
            };
            let ttl = dec
                .ttl_seconds
                .clamp(1, current.vault.ephemeral_ttl_seconds.clamp(1, 300));
            let (fields_map, lease_opt) = {
                let Some(ref vault) = *guard else {
                    return Err(api_err(
                        StatusCode::LOCKED,
                        "vault was locked before release",
                    ));
                };
                let revealed = if !req.fields.is_empty() {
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
    if entry.view.expires_at <= Utc::now() || entry.tx.send(decision).is_err() {
        return Err(api_err(
            StatusCode::GONE,
            "Request expired or was cancelled",
        ));
    }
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

pub fn has_embedded_ui() -> bool {
    embedded_ui("index.html").is_some()
}

async fn serve_ui(uri: Uri, headers: HeaderMap) -> Response {
    use std::io::Read;
    let path = uri.path().trim_start_matches('/');
    let asset = if path.is_empty() { "index.html" } else { path };
    let Some(bytes) = embedded_ui(asset) else {
        return if asset == "index.html" {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                FALLBACK_INDEX_HTML,
            )
                .into_response()
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    };
    let gzip = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',').any(|part| {
                let mut it = part.trim().split(';');
                it.next() == Some("gzip")
                    && !it.any(|s| {
                        s.trim()
                            .strip_prefix("q=")
                            .and_then(|n| n.parse::<f32>().ok())
                            == Some(0.)
                    })
            })
        });
    let mut resp = if gzip {
        ([(header::CONTENT_ENCODING, "gzip")], bytes).into_response()
    } else {
        let mut decoded = Vec::new();
        if flate2::read::GzDecoder::new(bytes)
            .read_to_end(&mut decoded)
            .is_err()
        {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        decoded.into_response()
    };
    let mime = mime_guess::from_path(asset).first_or_octet_stream();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime.as_ref()).unwrap(),
    );
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if asset == "index.html" {
            "no-cache"
        } else {
            "public, max-age=31536000, immutable"
        }),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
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
    <pre><code>./scripts/build.sh --install</code></pre>
    <p>Restart the installed app. / 构建并安装后，重新启动 PContext。</p>
  </div>
</body>
</html>
"#;
