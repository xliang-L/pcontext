//! An explicit, single-passage trial. No file discovery and no writes until the user queues it.
use crate::{routes::api_err, AppState};
use axum::{extract::State, http::StatusCode, Json};
use pcontext_core::{review::Seen, InboxCandidate};
use pcontext_distill::{distill_text, LlmDistillConfig};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(crate) struct Preview {
    id: String,
    created: Instant,
    suggestions: Vec<InboxCandidate>,
}

#[derive(Deserialize)]
pub struct Passage {
    text: String,
    expected_model: String,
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
            || cfg.model != input.expected_model
            || cfg.base_url != input.expected_endpoint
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
    let response =
        json!({"preview_id":id,"candidates":result.candidates,"rejected":result.rejected});
    // Keep only one validated response. A new preview supersedes the previous one.
    *state.distill_preview.lock().await = Some(Preview {
        id,
        created: Instant::now(),
        suggestions: result.candidates,
    });
    Ok(Json(response))
}

#[derive(Deserialize)]
pub struct Queue {
    preview_id: String,
}

pub async fn queue(State(state): State<AppState>, Json(input): Json<Queue>) -> Reply {
    let mut slot = state.distill_preview.lock().await;
    let preview = slot
        .as_ref()
        .filter(|p| p.id == input.preview_id && p.created.elapsed() < Duration::from_secs(600))
        .ok_or_else(|| {
            api_err(
                StatusCode::CONFLICT,
                "预览已过期，请重新提炼 / Preview expired. Distill again.",
            )
        })?;
    let conflict = |e: pcontext_core::CoreError| api_err(StatusCode::CONFLICT, e.to_string());
    let _lock = state.store.lock("harvest").map_err(conflict)?;
    let mut seen = Seen::load(&state.store).map_err(conflict)?;
    let mut queued = 0;
    for mut item in preview.suggestions.clone() {
        state
            .store
            .validate_scenes(&item.scenes)
            .map_err(conflict)?;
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
