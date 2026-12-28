//! An explicit, single-passage trial. No file discovery and no writes until the user saves it.
use crate::{routes::api_err, AppState};
use axum::{extract::State, http::StatusCode, Json};
use pcontext_core::{review::Seen, ContextKind, InboxCandidate, VaultAccess};
use pcontext_distill::{distill_text, LlmDistillConfig};
use pcontext_vault::{RecordWrite, VaultItemKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const PREVIEW_TTL: Duration = Duration::from_secs(600);

pub(crate) struct Preview {
    id: String,
    created: Instant,
    suggestions: Vec<InboxCandidate>,
    rejected: usize,
    filtered: usize,
}

#[derive(Deserialize)]
pub struct Passage {
    text: String,
    expected_model: String,
    #[serde(default)]
    expected_review: bool,
    expected_endpoint: String,
}

type Reply = Result<Json<Value>, (StatusCode, Json<Value>)>;

pub async fn preview(State(state): State<AppState>, Json(input): Json<Passage>) -> Reply {
    let store = state.store.clone();
    let result = tokio::task::spawn_blocking(move || {
        let cfg = store
            .load_config()
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?
            .distill;
        if !cfg.enabled
            || cfg.destination()
                != (
                    input.expected_endpoint.as_str(),
                    input.expected_model.as_str(),
                )
            || cfg.semantic_review != input.expected_review
        {
            return Err(api_err(
                StatusCode::CONFLICT,
                "请先保存模型配置并重新确认 / Save and confirm model settings first.",
            ));
        }
        let model = LlmDistillConfig::from_hub_or_env(&cfg).ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "请检查模型地址和密钥 / Check the model endpoint and API key.",
            )
        })?;
        let scenes = store
            .list_scenes()
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
        distill_text(&input.text, &scenes, &model)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))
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
    slot.as_mut()
        .filter(|p| p.id == id && p.created.elapsed() < PREVIEW_TTL)
        .ok_or_else(|| {
            api_err(
                StatusCode::CONFLICT,
                "预览已过期或已更新，请重新提炼 / Preview expired or changed. Distill again.",
            )
        })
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
    for mut item in selected {
        if seen.reserve(&mut item) {
            state.store.add_inbox_candidate(&item).map_err(conflict)?;
            queued += 1;
        }
    }
    *slot = None;
    let pending_count = state.store.list_inbox(true).map_err(conflict)?.len();
    state.emit(crate::state::DaemonEvent::InboxUpdated { pending_count });
    Ok(Json(json!({"queued":queued})))
}
