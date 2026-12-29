//! An explicit, single-passage trial. No file discovery and no writes until the user saves it.
use crate::{routes::api_err, AppState};
use axum::{extract::State, http::StatusCode, Json};
use pcontext_core::{review::Seen, ContextKind, InboxCandidate, VaultAccess};
use pcontext_distill::native::Progress;
use pcontext_distill::{distill_text, LlmDistillConfig};
use pcontext_vault::{RecordWrite, VaultItemKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

// The active call owns this handle. A completed or failed request leaves no
// model input or answer in the registry, even if its browser tab disappears.
pub(crate) type Calls = Arc<Mutex<std::collections::HashMap<uuid::Uuid, Weak<Progress>>>>;

#[derive(Deserialize)]
pub struct Ticket {
    job_id: String,
}

fn running(state: &AppState, ticket: &Ticket) -> Option<Arc<Progress>> {
    let id = uuid::Uuid::parse_str(&ticket.job_id).ok()?;
    state.calls.lock().ok()?.get(&id)?.upgrade()
}

pub async fn status(State(state): State<AppState>, Json(ticket): Json<Ticket>) -> Json<Value> {
    let job = running(&state, &ticket);
    Json(json!({"phase":job.as_ref().map(|p|p.phase()),"counts":job.map(|p|p.counts())}))
}

pub async fn cancel(State(state): State<AppState>, Json(ticket): Json<Ticket>) -> Json<Value> {
    let operation = running(&state, &ticket);
    if let Some(job) = &operation {
        job.cancel();
    }
    Json(json!({"cancelled":operation.is_some()}))
}

const PREVIEW_TTL: Duration = Duration::from_secs(600);

pub(crate) struct Preview {
    id: String,
    created: Instant,
    suggestions: Vec<InboxCandidate>,
    mount: Option<pcontext_distill::native::Mount>,
    rejected: usize,
    filtered: usize,
}

/// A confirmed target is shared by passage preview and session sync. The one-shot
/// route only accepts known harness IDs. It never accepts an executable, shell
/// arguments, arbitrary URL or account from a browser request.
#[derive(Default, Deserialize)]
pub(crate) struct Delivery {
    pub expected_endpoint: Option<String>,
    expected_model: Option<String>,
    #[serde(default)]
    expected_review: bool,
    via: Option<String>,
    job_id: Option<String>,
    #[serde(skip)]
    progress: Arc<Progress>,
    pub(crate) expected_binding_at: Option<chrono::DateTime<chrono::Utc>>,
}

// A blocking task outlives a disconnected HTTP handler. Keep this guard in
// the async handler so closing the connection also stops the client process.
pub(crate) struct RequestGuard(Arc<Progress>);

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Delivery {
    pub(crate) fn tracker(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    pub(crate) fn guard(&self) -> RequestGuard {
        RequestGuard(self.progress.clone())
    }

    pub(crate) fn explicit(&self) -> bool {
        self.expected_endpoint.is_some() || self.via.is_some()
    }

    pub(crate) fn resolve(
        &self,
        store: &pcontext_core::PContextStore,
        calls: &Calls,
    ) -> pcontext_distill::Result<LlmDistillConfig> {
        self.resolve_tracked(store, calls, false)
    }

    pub(crate) fn resolve_with_progress(
        &self,
        store: &pcontext_core::PContextStore,
        calls: &Calls,
    ) -> pcontext_distill::Result<LlmDistillConfig> {
        self.resolve_tracked(store, calls, true)
    }

    fn resolve_tracked(
        &self,
        store: &pcontext_core::PContextStore,
        calls: &Calls,
        allow_api_progress: bool,
    ) -> pcontext_distill::Result<LlmDistillConfig> {
        use pcontext_distill::DistillError;
        let mut cfg = store.load_config()?.distill;
        if let Some(id) = &self.via {
            let provider = pcontext_core::ModelSource::for_harness(id).ok_or_else(|| {
                DistillError::Distill("不支持该提炼工具 / Unsupported tool".into())
            })?;
            if !cfg.enabled || cfg.provider != provider {
                cfg.cli_model.clear();
            }
            cfg.enabled = true;
            cfg.provider = provider;
            cfg.via_binding = true;
            cfg.semantic_review = self.expected_review;
        }
        let (endpoint, model) = cfg.destination();
        if !cfg.enabled
            || self.expected_endpoint.as_deref() != Some(endpoint)
            || self.expected_model.as_deref() != Some(model)
            || self.expected_review != cfg.semantic_review
        {
            return Err(DistillError::Distill(
                "提炼设置已变更，请重新确认 / Model settings changed. Review and try again.".into(),
            ));
        }
        let mut target = LlmDistillConfig::configured(store, &cfg)?;
        if let Some(mount) = &target.binding {
            if self.expected_binding_at != mount.projected_at() {
                return Err(DistillError::Distill(
                    "工具挂载已变更，请刷新后重试 / Connection changed. Refresh and try again."
                        .into(),
                ));
            }
        }
        if allow_api_progress || target.provider != pcontext_core::ModelSource::Api {
            self.progress.check()?;
            target.progress = Some(self.progress.clone());
        }
        if let Some(id) = &self.job_id {
            let id = uuid::Uuid::parse_str(id)
                .map_err(|_| DistillError::Distill("Invalid request ID".into()))?;
            if !allow_api_progress && target.provider == pcontext_core::ModelSource::Api {
                return Err(DistillError::Distill("Expected a native tool".into()));
            }
            let mut registry = calls
                .lock()
                .map_err(|_| DistillError::Distill("Progress unavailable".into()))?;
            registry.retain(|_, value| value.strong_count() > 0);
            if !registry.is_empty() {
                return Err(DistillError::Distill(
                    "已有工具正在提炼，请等待或先停止 / Another tool request is running.".into(),
                ));
            }
            registry.insert(id, Arc::downgrade(&self.progress));
        }
        Ok(target)
    }
}

#[derive(Deserialize)]
pub struct Passage {
    text: String,
    #[serde(flatten)]
    delivery: Delivery,
}

type Reply = Result<Json<Value>, (StatusCode, Json<Value>)>;

pub async fn preview(State(state): State<AppState>, Json(input): Json<Passage>) -> Reply {
    if state.demo_end.is_some()
        && (!state.demo_tools || input.delivery.via.is_none() || input.delivery.job_id.is_none())
    {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "Select a connected tool for this trial",
        ));
    }
    let store = state.store.clone();
    let calls = state.calls.clone();
    let _request = input.delivery.guard();
    let (result, mount) = tokio::task::spawn_blocking(move || {
        let model = input
            .delivery
            .resolve(&store, &calls)
            .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
        let scenes = model
            .scenes(&store)
            .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
        let result = distill_text(&input.text, &scenes, &model)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        if let Some(job) = &model.progress {
            job.check()
                .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
        }
        Ok::<_, (StatusCode, Json<Value>)>((result, model.binding.clone()))
    })
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    let id = uuid::Uuid::new_v4().to_string();
    let response = json!({"preview_id":id,"candidates":result.candidates,"rejected":result.rejected,"filtered":result.filtered});
    // A new preview supersedes the old one. Drop even an abandoned preview from
    // memory; a timer for an old preview must never discard a newer response.
    let created = Instant::now();
    *state.distill_preview.lock().await = Some(Preview {
        id,
        created,
        suggestions: result.candidates,
        mount,
        rejected: result.rejected,
        filtered: result.filtered,
    });
    let weak = std::sync::Arc::downgrade(&state.distill_preview);
    tokio::spawn(async move {
        tokio::time::sleep(PREVIEW_TTL).await;
        if let Some(shared) = weak.upgrade() {
            let mut slot = shared.lock().await;
            if slot.as_ref().is_some_and(|p| p.created == created) {
                *slot = None;
            }
        }
    });
    Ok(Json(response))
}

fn current<'a>(
    slot: &'a mut Option<Preview>,
    id: &str,
) -> Result<&'a mut Preview, (StatusCode, Json<Value>)> {
    let current = slot
        .as_mut()
        .filter(|p| p.id == id && p.created.elapsed() < PREVIEW_TTL)
        .ok_or_else(|| {
            api_err(
                StatusCode::CONFLICT,
                "预览已过期或已更新，请重新提炼 / Preview expired or changed. Distill again.",
            )
        })?;
    if let Some(mount) = &current.mount {
        mount
            .check_current()
            .map_err(|e| api_err(StatusCode::CONFLICT, e.to_string()))?;
    }
    Ok(current)
}

#[derive(Deserialize)]
pub struct PrivateSave {
    preview_id: String,
    index: usize,
}

/// Only the server-held, validated memory may be saved. No ordinary inbox record,
/// plaintext title, quote, or model-derived filename survives this action.
pub async fn save_private(State(state): State<AppState>, Json(input): Json<PrivateSave>) -> Reply {
    let mut slot = state.distill_preview.lock().await;
    let preview = current(&mut slot, &input.preview_id)?;
    let item = preview
        .suggestions
        .get(input.index)
        .filter(|item| item.kind == ContextKind::Memory && item.skill_name.is_none())
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "Select a memory from this preview"))?;
    let guard = state.vault.lock().unwrap();
    let vault = guard.as_ref().ok_or_else(|| {
        api_err(
            StatusCode::LOCKED,
            "请先解锁保险库 / Unlock the vault first",
        )
    })?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let label = format!("Private · {}", &token[..8]);
    vault
        .write_record(
            &format!("item-{token}"),
            VaultItemKind::Preference,
            &label,
            &item.scenes,
            VaultAccess::Deny,
            [("preference".into(), item.body.clone())].into(),
            Some(item.title.clone()),
            RecordWrite::Create,
        )
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    preview.suggestions.remove(input.index);
    // Rotate so stale queue/save requests cannot act on a shifted list.
    preview.id = uuid::Uuid::new_v4().to_string();
    let response = json!({"preview_id":preview.id, "candidates":preview.suggestions, "rejected":preview.rejected, "filtered":preview.filtered, "label":label});
    if preview.suggestions.is_empty() {
        *slot = None;
    }
    Ok(Json(response))
}

#[derive(Deserialize)]
pub struct Queue {
    preview_id: String,
    #[serde(default)]
    indices: std::collections::BTreeSet<usize>,
}

pub async fn queue(State(state): State<AppState>, Json(input): Json<Queue>) -> Reply {
    let mut op = pcontext_core::operations::Operation::start(&state.store, "queue");
    let mut slot = state.distill_preview.lock().await;
    let preview = current(&mut slot, &input.preview_id)?;
    if input.indices.is_empty()
        || input
            .indices
            .iter()
            .any(|i| *i >= preview.suggestions.len())
    {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "Select suggestions from this preview",
        ));
    }
    let selected = input
        .indices
        .into_iter()
        .map(|index| preview.suggestions[index].clone())
        .collect::<Vec<_>>();
    let conflict = |e: pcontext_core::CoreError| api_err(StatusCode::CONFLICT, e.to_string());
    let _lock = state.store.lock("harvest").map_err(conflict)?;
    let mut seen = Seen::load(&state.store).map_err(conflict)?;
    let mut queued = 0;
    for item in &selected {
        state
            .store
            .validate_scenes(&item.scenes)
            .map_err(conflict)?;
    }
    let total = selected.len();
    for mut item in selected {
        if seen.reserve(&mut item) {
            state.store.add_inbox_candidate(&item).map_err(conflict)?;
            queued += 1;
        }
    }
    *slot = None;
    let pending_count = state.store.list_inbox(true).map_err(conflict)?.len();
    state.emit(crate::state::DaemonEvent::InboxUpdated { pending_count });
    op.finish(false, &[("added", queued), ("duplicates", total - queued)]);
    Ok(Json(json!({"queued":queued})))
}
