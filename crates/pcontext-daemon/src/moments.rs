//! Personal memory is an owner surface. MCP has only two narrow, separately
//! authenticated operations, and cannot enumerate or read these endpoints.
use crate::{
    distill_preview::Delivery,
    routes::{api_err, directory_changed},
    AppState, DaemonEvent,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use pcontext_core::{ModelSource, VaultAccess, VaultScope};
use pcontext_distill::{
    moments::{self as inference, Suggestion},
    native::{Mount, Progress},
};
use pcontext_vault::{
    moments::{
        photo_mime, Moment, MomentBody, MomentKind, MomentOrigin, PreparedPhoto, PHOTO_LIMIT,
        UPLOAD_BYTES,
    },
    VaultError, VaultStore,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{MutexGuard, Weak},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[path = "moment_agent.rs"]
pub(crate) mod agent;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
fn problem(s: impl Into<String>) -> Error {
    api_err(StatusCode::BAD_REQUEST, s)
}
fn stale() -> Error {
    api_err(
        StatusCode::CONFLICT,
        "记录或权限已变化，请重新打开 / The record or permission changed. Reopen to continue.",
    )
}
fn locked() -> Error {
    api_err(
        StatusCode::LOCKED,
        "请先解锁个人保险库 / Unlock your personal vault first.",
    )
}
fn error(e: VaultError) -> Error {
    match e {
        VaultError::Changed => stale(),
        VaultError::DuplicateMoment => api_err(StatusCode::CONFLICT, e.to_string()),
        VaultError::Locked => locked(),
        VaultError::ItemNotFound(_) => {
            api_err(StatusCode::NOT_FOUND, "Memory or photo unavailable")
        }
        VaultError::InvalidInput(s) => problem(s),
        _ => api_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "无法处理加密记录 / Could not process private data.",
        ),
    }
}
fn failed(_: tokio::task::JoinError) -> Error {
    api_err(StatusCode::INTERNAL_SERVER_ERROR, "Local task interrupted")
}

fn vault(state: &AppState) -> Result<MutexGuard<'_, Option<VaultStore>>, Error> {
    let guard = state.vault.lock().map_err(|_| locked())?;
    if guard.is_none() {
        return Err(locked());
    }
    Ok(guard)
}
fn session(state: &AppState) -> Result<MutexGuard<'_, Session>, Error> {
    state.personal.lock().map_err(|_| locked())
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Ref {
    pub id: String,
    pub revision: String,
}
struct Preview {
    id: Uuid,
    at: Instant,
    mount: Option<Mount>,
    rows: Vec<Option<Suggestion>>,
    records: Vec<Ref>,
}

#[derive(Default)]
pub(crate) struct Session {
    generation: u64,
    preview: Option<Preview>,
    job: Weak<Progress>,
    requests: HashMap<String, agent::Request>,
}
impl Session {
    pub fn clear(&mut self) {
        if let Some(job) = self.job.upgrade() {
            job.cancel();
        }
        self.job = Weak::new();
        self.generation = self.generation.wrapping_add(1);
        self.preview = None;
        self.requests.clear();
    }
    pub fn request_count(&self) -> usize {
        self.requests.len()
    }
}

pub async fn list(State(state): State<AppState>) -> Reply {
    let guard = vault(&state)?;
    let vault = guard.as_ref().ok_or_else(locked)?;
    let rows = vault.moments().map_err(error)?;
    let assets = vault
        .list_metadata(None)
        .map_err(error)?
        .into_iter()
        .filter(|item| {
            item.has_blob
                && item
                    .blob_mime
                    .as_deref()
                    .is_some_and(|s| s.starts_with("image/"))
        })
        .map(|item| json!({"id":item.id,"label":item.label}))
        .collect::<Vec<_>>();
    let requests = agent::pending(&state, &rows)?;
    Ok(Json(
        json!({"moments":rows,"images":assets,"requests":requests}),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Write {
    id: String,
    revision: String,
    scene: String,
    policy: VaultAccess,
    pending: bool,
    body: MomentBody,
    keep_photos: Vec<String>,
    uploads: Vec<String>,
    assets: Vec<String>,
    preview_id: Option<String>,
    index: usize,
}

#[derive(Deserialize)]
pub struct Inspect {
    data: String,
}

pub async fn inspect(State(state): State<AppState>, Json(req): Json<Inspect>) -> Reply {
    if !state.is_vault_unlocked() {
        return Err(locked());
    }
    let bytes = B64.decode(req.data).map_err(|_| problem("Invalid image"))?;
    let date = tokio::task::spawn_blocking(move || pcontext_vault::moments::capture_date(&bytes))
        .await
        .map_err(failed)?
        .map_err(error)?;
    if !state.is_vault_unlocked() {
        return Err(locked());
    }
    Ok(Json(json!({"date":date})))
}

fn prepare(state: &AppState, req: &mut Write) -> Result<Vec<PreparedPhoto>, Error> {
    if req.uploads.len() + req.assets.len() + req.keep_photos.len() > PHOTO_LIMIT {
        return Err(problem(
            "每条记忆最多 8 张照片 / Up to eight photos per memory.",
        ));
    }
    let mut inputs = vec![];
    let mut total = 0usize;
    for file in std::mem::take(&mut req.uploads) {
        let bytes = B64.decode(file).map_err(|_| problem("Invalid image"))?;
        total += bytes.len();
        inputs.push(bytes)
    }
    if !req.assets.is_empty() {
        let guard = vault(state)?;
        let vault = guard.as_ref().ok_or_else(locked)?;
        for id in &req.assets {
            let meta = vault.get_metadata(id).map_err(error)?;
            if !meta.has_blob
                || !meta
                    .blob_mime
                    .as_deref()
                    .is_some_and(|m| m.starts_with("image/"))
            {
                return Err(problem("Select an image"));
            }
            let (bytes, _) = vault.read_blob_bytes(id).map_err(error)?;
            total += bytes.len();
            if total > UPLOAD_BYTES {
                return Err(problem("新增照片超过 24 MiB / New photos exceed 24 MiB."));
            }
            inputs.push(bytes);
        }
    }
    if total > UPLOAD_BYTES {
        return Err(problem("新增照片超过 24 MiB / New photos exceed 24 MiB."));
    }
    inputs
        .into_iter()
        .map(|b| PreparedPhoto::from_bytes(b).map_err(error))
        .collect()
}

fn selected(vault: &VaultStore, records: &[Ref]) -> Result<Vec<Moment>, Error> {
    if records.len() > 20 {
        return Err(problem("最多选择 20 条记忆 / Up to 20 memories."));
    }
    let mut unique = HashSet::new();
    records
        .iter()
        .map(|r| {
            let m = vault.moment(&r.id).map_err(error)?;
            if m.pending
                || m.revision != r.revision
                || m.body.kind == MomentKind::Recap
                || !unique.insert(r.id.clone())
            {
                return Err(stale());
            }
            Ok(m)
        })
        .collect()
}

fn directory_record(m: &Moment) -> Option<(String, VaultAccess)> {
    (!m.pending && m.policy != VaultAccess::Deny).then(|| (m.scene.clone(), m.policy))
}

pub async fn write(State(state): State<AppState>, Json(mut req): Json<Write>) -> Reply {
    let generation = session(&state)?.generation;
    if !state.is_vault_unlocked() {
        return Err(locked());
    }
    let worker = state.clone();
    let (result, affected) = tokio::task::spawn_blocking(move || {
        let photos = prepare(&worker, &mut req)?;
        let guard = vault(&worker)?;
        let vault = guard.as_ref().ok_or_else(locked)?;
        let mut active = session(&worker)?;
        if generation != active.generation {
            return Err(locked());
        }
        let mut data = if !req.id.is_empty() {
            let data = vault.moment(&req.id).map_err(error)?;
            if data.revision != req.revision || req.preview_id.is_some() {
                return Err(stale());
            }
            data
        } else {
            let origin = if let Some(ref token) = req.preview_id {
                let id = Uuid::parse_str(token).map_err(|_| stale())?;
                let preview = active
                    .preview
                    .as_ref()
                    .filter(|p| p.id == id && p.at.elapsed() < Duration::from_secs(600))
                    .ok_or_else(stale)?;
                if let Some(mount) = &preview.mount {
                    mount.check_current().map_err(|_| stale())?;
                }
                selected(vault, &preview.records)?;
                let suggestion = preview
                    .rows
                    .get(req.index)
                    .and_then(Option::as_ref)
                    .ok_or_else(stale)?;
                let mut origin = suggestion.origin.clone();
                origin.verified &= req.body == suggestion.body;
                origin
            } else {
                MomentOrigin {
                    source: "manual".into(),
                    ..Default::default()
                }
            };
            Moment::new(req.scene.clone(), req.body.clone(), origin)
        };
        if (req.body.kind == MomentKind::Recap) != (!data.origin.references.is_empty()) {
            return Err(problem(
                "回顾需要引用已保存的经历 / A recap needs saved memories.",
            ));
        }
        let old = directory_record(&data);
        data.policy = req.policy;
        data.scene = req.scene;
        data.body = req.body;
        data.photos = req.keep_photos;
        data.pending = req.pending;
        let saved = vault.save_moment(data, photos).map_err(error)?;
        if req.preview_id.is_some() {
            if let Some(p) = active.preview.as_mut() {
                p.rows[req.index] = None;
            }
        }
        let new = directory_record(&saved);
        let affected = if old == new {
            vec![]
        } else {
            old.into_iter()
                .chain(new)
                .map(|(scene, _)| scene)
                .collect::<Vec<_>>()
        };
        Ok::<_, Error>((saved, affected))
    })
    .await
    .map_err(failed)??;
    state.touch_vault_activity();
    directory_changed(&state, &affected);
    Ok(Json(json!({"moment":result})))
}

pub async fn delete(State(state): State<AppState>, Json(req): Json<Ref>) -> Reply {
    let affected = {
        let guard = vault(&state)?;
        let vault = guard.as_ref().ok_or_else(locked)?;
        let row = vault.moment(&req.id).map_err(error)?;
        vault.delete_moment(&req.id, &req.revision).map_err(error)?;
        directory_record(&row).map(|(scene, _)| scene)
    };
    state.touch_vault_activity();
    directory_changed(&state, affected.as_slice());
    Ok(Json(json!({"deleted":true})))
}

#[derive(Deserialize)]
pub struct PhotoQuery {
    #[serde(default)]
    thumb: bool,
}

pub async fn image(
    State(state): State<AppState>,
    Path((id, photo)): Path<(String, String)>,
    Query(q): Query<PhotoQuery>,
) -> Result<Response, Error> {
    let guard = vault(&state)?;
    let bytes = guard
        .as_ref()
        .ok_or_else(locked)?
        .moment_photo(&id, &photo, q.thumb)
        .map_err(error)?;
    let mime = photo_mime(&bytes).map_err(error)?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct Source {
    harness: String,
}

/// Explicit local pick list. Never automatically send a file, mark it processed,
/// expose a path, include assistant replies, or follow an unbound source.
pub async fn passages(State(state): State<AppState>, Json(source): Json<Source>) -> Reply {
    if !state.is_vault_unlocked() {
        return Err(locked());
    }
    let generation = session(&state)?.generation;
    let current = state.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let state = current;
        let binding = state
            .store
            .get_binding(&source.harness)
            .map_err(|_| stale())?;
        if !binding.enabled || !binding.harvest.enabled {
            return Err(stale());
        }
        let registry = pcontext_adapters::AdapterRegistry::load(
            &state.store,
            state.home_dir.clone(),
            state.pcontext_bin.clone(),
        )
        .map_err(|_| stale())?;
        let spec = registry.get(&source.harness).map_err(|_| stale())?;
        let cursors = pcontext_distill::cursor::CursorStore::open(&state.store.index_db_path())
            .map_err(|_| problem("Session index unavailable"))?;
        let list = pcontext_distill::harvest::harvest_with_warnings(
            spec,
            &state.home_dir,
            &cursors,
            8,
            true,
            false,
            &mut Vec::new(),
        )
        .map_err(|_| problem("Could not read sessions"))?;
        let mut result = vec![];
        for s in list {
            let mut messages = s
                .turns
                .into_iter()
                .rev()
                .filter(|m| {
                    m.role == "user"
                        && !m.text.trim().is_empty()
                        && m.text.len() <= 8000
                        && !m.text.contains("<REDACTED:")
                        && pcontext_core::scrubber::validate_plaintext(&[&m.text]).is_ok()
                })
                .map(|m| m.text)
                .take(24)
                .collect::<Vec<_>>();
            messages.reverse();
            if !messages.is_empty() {
                result.push(json!({"modified":s.mtime_secs,"messages":messages}));
            }
        }
        let latest = state
            .store
            .get_binding(&source.harness)
            .map_err(|_| stale())?;
        if !latest.enabled
            || !latest.harvest.enabled
            || latest.last_projected_at != binding.last_projected_at
        {
            return Err(stale());
        }
        Ok::<_, Error>(result)
    })
    .await
    .map_err(failed)??;
    if !state.is_vault_unlocked() || session(&state)?.generation != generation {
        return Err(locked());
    }
    state.touch_vault_activity();
    Ok(Json(json!({"sessions":rows})))
}

#[derive(Deserialize)]
pub struct Generate {
    #[serde(flatten)]
    delivery: Delivery,
    #[serde(default)]
    passage: String,
    #[serde(default)]
    records: Vec<Ref>,
    #[serde(default)]
    confirmed: bool,
}

pub async fn generate(State(state): State<AppState>, Json(req): Json<Generate>) -> Reply {
    if !req.confirmed || (req.passage.trim().is_empty() == req.records.is_empty()) {
        return Err(problem(
            "确认本次要发送的内容 / Confirm one source before sending.",
        ));
    }
    let guard = req.delivery.guard();
    let tracker = req.delivery.tracker();
    let (records, generation) = {
        let unlocked = vault(&state)?;
        let records = selected(unlocked.as_ref().ok_or_else(locked)?, &req.records)?;
        let mut active = session(&state)?;
        if active.job.upgrade().is_some() {
            return Err(api_err(
                StatusCode::CONFLICT,
                "正在整理另一份记忆，请稍候 / Another memory task is running.",
            ));
        }
        active.job = std::sync::Arc::downgrade(&tracker);
        (records, active.generation)
    };
    // Covers API calls too. An HTTP request that already left the machine
    // cannot be withdrawn, but locking must also prevent the second pass.
    let state_copy = state.clone();
    let delivery = req.delivery;
    let scenes = records.iter().map(|r| r.scene.clone()).collect::<Vec<_>>();
    let model = tokio::task::spawn_blocking(move || {
        let mut model = delivery
            .resolve_with_progress(&state_copy.store, &state_copy.calls)
            .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
        if state_copy.demo_memories
            && model.provider != ModelSource::Api
            && state_copy
                .store
                .load_config()
                .map_err(|_| stale())?
                .distill
                .enabled
        {
            return Err(api_err(
                StatusCode::FORBIDDEN,
                "This trial is limited to the selected local model.",
            ));
        }
        if !scenes.is_empty() && model.provider != ModelSource::Api {
            let mut mount = Mount::load(&state_copy.store, model.provider).map_err(|_| stale())?;
            if delivery.expected_binding_at != mount.projected_at() {
                return Err(stale());
            }
            mount
                .require_private_scenes(scenes)
                .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
            model.binding = Some(mount);
        }
        Ok::<_, Error>(model)
    })
    .await
    .map_err(failed)??;
    tracker.check().map_err(|_| locked())?;
    state.touch_vault_activity();
    let mount = model.binding.clone();
    let result = tokio::task::spawn_blocking(move || {
        if records.is_empty() {
            inference::extract(&model, &req.passage, "passage")
        } else {
            inference::recap(
                &model,
                &records
                    .into_iter()
                    .map(|m| (m.id, m.body))
                    .collect::<Vec<_>>(),
            )
        }
    })
    .await
    .map_err(failed)?
    .map_err(|e| problem(e.to_string()))?;
    tracker.check().map_err(|_| stale())?;
    if let Some(mount) = &mount {
        mount.check_current().map_err(|_| stale())?;
    }
    let id = Uuid::new_v4();
    {
        let unlocked = vault(&state)?;
        selected(unlocked.as_ref().ok_or_else(locked)?, &req.records)?;
        let mut active = session(&state)?;
        if generation != active.generation {
            return Err(locked());
        }
        active.preview = Some(Preview {
            id,
            at: Instant::now(),
            mount,
            records: req.records,
            rows: result.suggestions.iter().cloned().map(Some).collect(),
        });
    }
    drop(guard);
    let weak = std::sync::Arc::downgrade(&state.personal);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(600)).await;
        if let Some(active) = weak.upgrade() {
            if let Ok(mut s) = active.lock() {
                if s.preview.as_ref().is_some_and(|p| p.id == id) {
                    s.preview = None
                }
            }
        }
    });
    Ok(Json(
        json!({"preview_id":id.to_string(),"suggestions":result.suggestions,"rejected":result.rejected}),
    ))
}
