use std::collections::HashSet;
use std::path::PathBuf;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use pcontext_adapters::surgical::stitch_user_and_managed;
use pcontext_adapters::{
    absorb_agent_file, compute_unified_diff, deduplicate_user_vs_managed, inspect_agent_file,
    restore_file_backup, save_agent_file_safely, scan_agent_files, scan_external_skills,
    starter_agent_template, validate_agent_file_path, AdapterRegistry,
};
use pcontext_core::{resolve_scenes, SearchIndex};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::routes::maybe_auto_reproject;
use crate::state::{AppState, DaemonEvent};

fn err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

fn load_registry(state: &AppState) -> Result<AdapterRegistry, (StatusCode, Json<Value>)> {
    AdapterRegistry::load(
        &state.store,
        state.home_dir.clone(),
        state.pcontext_bin.clone(),
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

pub async fn list_agent_files(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let files = scan_agent_files(&registry, &state.home_dir, &cfg.workspace_roots);
    Ok(Json(json!({
        "workspace_roots": cfg.workspace_roots,
        "projects": cfg.projects,
        "files": files,
    })))
}

#[derive(Deserialize)]
pub struct PathReq {
    pub path: String,
}

pub async fn inspect_file(
    State(state): State<AppState>,
    Json(req): Json<PathReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut op = pcontext_core::operations::Operation::start(&state.store, "inspect");
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let inspected = pcontext_adapters::discovery::preview_agent_file(
        &PathBuf::from(&req.path),
        &registry,
        &state.home_dir,
        &cfg.workspace_roots,
        &state.store.backups_dir(),
    )
    .map_err(|e| err(StatusCode::FORBIDDEN, e.to_string()))?;

    let full_path = inspected
        .path
        .canonicalize()
        .unwrap_or_else(|_| inspected.path.clone());
    let project = cfg
        .projects
        .iter()
        .find(|p| !inspected.read_only && p.path == full_path);
    op.finish(false, &[("readonly", usize::from(inspected.read_only))]);
    Ok(Json(json!({ "file": inspected, "project":project })))
}

#[derive(Deserialize)]
pub struct DiffReq {
    pub path: String,
    pub user_content: String,
    #[serde(default = "default_true")]
    pub preserve_managed: bool,
    /// Optional automated action: "deduplicate" | "template"
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub kind_hint: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
}

fn default_true() -> bool {
    true
}

pub async fn diff_file(
    State(state): State<AppState>,
    Json(req): Json<DiffReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let validated = validate_agent_file_path(
        &PathBuf::from(&req.path),
        &registry,
        &state.home_dir,
        &cfg.workspace_roots,
    )
    .map_err(|e| err(StatusCode::FORBIDDEN, e.to_string()))?;

    let inspected = inspect_agent_file(&validated, &state.home_dir, &state.store.backups_dir())
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let proposed_user = match req.action.as_deref() {
        Some("deduplicate") => {
            if let Some(ref block) = inspected.managed_block {
                deduplicate_user_vs_managed(&req.user_content, block)
            } else {
                req.user_content.clone()
            }
        }
        Some("template") => starter_agent_template(
            req.kind_hint.as_deref().unwrap_or("AGENTS.md"),
            req.project_name.as_deref(),
        ),
        _ => req.user_content.clone(),
    };

    let proposed_raw = if req.preserve_managed {
        stitch_user_and_managed(&proposed_user, inspected.managed_block.as_deref())
    } else {
        proposed_user.clone()
    };

    let diff = compute_unified_diff(&inspected.raw_content, &proposed_raw);
    Ok(Json(json!({
        "proposed_user_content": proposed_user,
        "diff": diff,
    })))
}

#[derive(Deserialize)]
pub struct SaveFileReq {
    pub path: String,
    pub expected_raw: Option<String>,
    pub user_content: String,
    #[serde(default = "default_true")]
    pub preserve_managed: bool,
}

pub async fn save_file(
    State(state): State<AppState>,
    Json(req): Json<SaveFileReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let validated = validate_agent_file_path(
        &PathBuf::from(&req.path),
        &registry,
        &state.home_dir,
        &cfg.workspace_roots,
    )
    .map_err(|e| err(StatusCode::FORBIDDEN, e.to_string()))?;

    let _guard = state
        .store
        .lock("projection")
        .map_err(|e| err(StatusCode::CONFLICT, e.to_string()))?;
    let current = pcontext_adapters::surgical::read_optional(&validated)
        .map_err(|e| err(StatusCode::CONFLICT, e.to_string()))?
        .unwrap_or_default();
    if req.expected_raw.as_ref().is_some_and(|s| s != &current) {
        return Err(err(StatusCode::CONFLICT,"File changed on disk. Reload it before saving. / 文件已在外部更改，请重新载入后再保存。"));
    }
    if pcontext_adapters::surgical::managed_bundle_scenes(&current).is_some() {
        return Err(err(
            StatusCode::CONFLICT,
            "Managed skill bundle is read-only / 托管技能包只读",
        ));
    }
    let (backup, _) = save_agent_file_safely(
        &validated,
        &req.user_content,
        req.preserve_managed,
        &state.store.backups_dir(),
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let inspected = inspect_agent_file(&validated, &state.home_dir, &state.store.backups_dir())
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(json!({
        "saved": true,
        "backup": backup,
        "file": inspected,
    })))
}

#[derive(Deserialize)]
pub struct RestoreReq {
    pub path: String,
    pub expected_raw: Option<String>,
    pub backup_filename: String,
}

pub async fn restore_file(
    State(state): State<AppState>,
    Json(req): Json<RestoreReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let validated = validate_agent_file_path(
        &PathBuf::from(&req.path),
        &registry,
        &state.home_dir,
        &cfg.workspace_roots,
    )
    .map_err(|e| err(StatusCode::FORBIDDEN, e.to_string()))?;

    let _guard = state
        .store
        .lock("projection")
        .map_err(|e| err(StatusCode::CONFLICT, e.to_string()))?;
    let current = pcontext_adapters::surgical::read_optional(&validated)
        .map_err(|e| err(StatusCode::CONFLICT, e.to_string()))?
        .unwrap_or_default();
    if req.expected_raw.is_some_and(|raw| raw != current) {
        return Err(err(
            StatusCode::CONFLICT,
            "文件已在外部修改，请重新载入后再恢复。 / File changed. Reload before restoring.",
        ));
    }
    let pre_backup =
        restore_file_backup(&validated, &req.backup_filename, &state.store.backups_dir())
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let inspected = inspect_agent_file(&validated, &state.home_dir, &state.store.backups_dir())
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    state.emit(DaemonEvent::ContextChanged);
    Ok(Json(json!({
        "restored": true,
        "pre_restore_backup": pre_backup,
        "file": inspected,
    })))
}

#[derive(Deserialize)]
pub struct AbsorbReq {
    pub path: String,
    #[serde(default)]
    pub scenes: Vec<String>,
    #[serde(default)]
    pub auto_approve: bool,
}

pub async fn absorb_file(
    State(state): State<AppState>,
    Json(req): Json<AbsorbReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let cfg = state.store.load_config().unwrap_or_default();
    let registry = load_registry(&state)?;
    let validated = validate_agent_file_path(
        &PathBuf::from(&req.path),
        &registry,
        &state.home_dir,
        &cfg.workspace_roots,
    )
    .map_err(|e| err(StatusCode::FORBIDDEN, e.to_string()))?;

    let report = absorb_agent_file(&state.store, &validated, &req.scenes, req.auto_approve)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    if req.auto_approve {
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

    Ok(Json(json!({ "report": report })))
}

// ---- External Skills Radar & One-Click Adoption ----

pub async fn discover_external_skills(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = load_registry(&state)?;
    let discovered = scan_external_skills(&state.store, &registry, &state.home_dir);
    Ok(Json(json!({ "skills": discovered })))
}

#[derive(Deserialize)]
pub struct AdoptSelection {
    pub source_dir: String,
    #[serde(default)]
    pub scenes: Vec<String>,
}

#[derive(Deserialize)]
pub struct AdoptReq {
    pub selections: Vec<AdoptSelection>,
    #[serde(default)]
    pub overwrite: bool,
    #[serde(default)]
    pub take_over: bool,
}

pub async fn adopt_skills(
    State(state): State<AppState>,
    Json(req): Json<AdoptReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = load_registry(&state)?;
    let pairs: Vec<(PathBuf, Vec<String>)> = req
        .selections
        .into_iter()
        .map(|s| (PathBuf::from(s.source_dir), s.scenes))
        .collect();
    let report = pcontext_adapters::adopt_skills(
        &state.store,
        &registry,
        &state.home_dir,
        &pairs,
        req.overwrite,
        req.take_over,
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if !report.adopted.is_empty() || !report.linked.is_empty() {
        maybe_auto_reproject(&state);
    }
    Ok(Json(json!({ "report": report })))
}

// ---- Context Routing & Token Health Simulator ----

#[derive(Deserialize)]
pub struct RouteCheckReq {
    pub harness: String,
    pub query: String,
    pub(crate) draft: Option<crate::routes::AttachReq>,
}

pub async fn route_check(
    State(state): State<AppState>,
    Json(req): Json<RouteCheckReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let binding = if let Some(draft) = req.draft.as_ref() {
        crate::routes::build_merged_binding(&state.store, &req.harness, draft)
    } else {
        state
            .store
            .get_binding(&req.harness)
            .map_err(|e| err(StatusCode::NOT_FOUND, e.to_string()))?
    };
    let resolved_scenes = resolve_scenes(&state.store, &binding.scenes)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let compiled = load_registry(&state)?
        .compile(&state.store, &binding)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let mut idx = SearchIndex::open_for_store(&state.store)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    idx.sync_if_stale(&state.store)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let hits = idx
        .search(&req.query, &resolved_scenes, None, 8)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let scene_set: HashSet<&str> = resolved_scenes.iter().map(String::as_str).collect();
    let lower_q = req.query.to_ascii_lowercase();
    let matching_skills: Vec<Value> = state
        .store
        .list_skills()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.scenes.iter().any(|sc| scene_set.contains(sc.as_str())))
        .map(|s| {
            let relevance = lower_q.split_whitespace().any(|tok| {
                tok.len() >= 2
                    && (s.name.to_ascii_lowercase().contains(tok)
                        || s.description.to_ascii_lowercase().contains(tok))
            });
            json!({
                "name": s.name,
                "description": s.description,
                "scenes": s.scenes,
                "highlighted": relevance,
            })
        })
        .collect();

    Ok(Json(json!({
        "harness": binding.harness,
        "draft":req.draft.is_some(),
        "resolved_scenes": resolved_scenes,
        "vault_policy": compiled.vault_scope.maximum(),
        "vault_scope": compiled.vault_scope,
        "token_budget": {
            "used": compiled.estimated_tokens,
            "max": binding.projection.max_static_tokens,
            "included_items": compiled.included_items,
            "existing_items": compiled.existing_items,
            "omitted_items": compiled.omitted_items,
        },
        "matched_items": hits,
        "mounted_skills": matching_skills,
    })))
}

#[derive(Deserialize)]
pub struct ProjectReq {
    pub action: pcontext_adapters::projects::ProjectAction,
    #[serde(flatten)]
    pub project: pcontext_core::ProjectBinding,
    pub expected_raw: Option<String>,
}

pub async fn project_file(
    State(state): State<AppState>,
    Json(req): Json<ProjectReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let registry = load_registry(&state)?;
    let report = pcontext_adapters::projects::project(
        &state.store,
        &registry,
        req.project,
        req.action,
        req.expected_raw.as_deref(),
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    if req.action != pcontext_adapters::projects::ProjectAction::Preview {
        state.emit(DaemonEvent::ContextChanged);
    }
    Ok(Json(json!({"report":report})))
}
