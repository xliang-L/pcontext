//! Session-authenticated dashboard only. Never expose usage or unrestricted
//! project selection through a global MCP binding.
use crate::{
    routes::{api_err, maybe_auto_reproject},
    AppState, DaemonEvent,
};
use axum::{extract::State, http::StatusCode, Json};
use pcontext_core::{
    learning::{Feedback, Journal},
    recall, CoreError,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Reply = Result<Json<Value>, (StatusCode, Json<Value>)>;
fn invalid(err: CoreError) -> (StatusCode, Json<Value>) {
    api_err(StatusCode::BAD_REQUEST, err.to_string())
}

pub async fn overview(State(state): State<AppState>) -> Reply {
    let rows = recall::library(&state.store).map_err(invalid)?;
    let mut projects = BTreeMap::new();
    for row in &rows {
        if let Some(p) = &row.guidance.project {
            projects.insert(&p.id, &p.name);
        }
    }
    let bindings = state.store.list_bindings().map_err(invalid)?;
    let journal = Journal::open(&state.store).map_err(invalid)?;
    let mut hosts = Vec::new();
    for b in bindings.into_iter().filter(|b| b.enabled) {
        let pending = if b.learn_workflows {
            journal.pending(&b.harness, 100).map_err(invalid)?.len()
        } else {
            0
        };
        hosts.push(json!({"id":b.harness,"recall":b.recall,"workflows":b.learn_workflows,"pending":pending}));
    }
    Ok(Json(
        json!({"lessons":rows,"shared":recall::shared_ideas(&state.store,&rows).map_err(invalid)?,"projects":projects,"hosts":hosts}),
    ))
}

#[derive(Deserialize)]
pub struct Preview {
    binding: String,
    query: String,
    project: Option<String>,
}
pub async fn preview(State(state): State<AppState>, Json(req): Json<Preview>) -> Reply {
    let binding = state.store.get_binding(&req.binding).map_err(invalid)?;
    let mut project = None;
    if let Some(id) = req.project.filter(|s| !s.is_empty()) {
        project = recall::library(&state.store)
            .map_err(invalid)?
            .into_iter()
            .filter_map(|r| r.guidance.project)
            .find(|p| p.id == id);
        if project.is_none() {
            return Err(api_err(StatusCode::BAD_REQUEST, "Unknown project"));
        }
    }
    if req.query.trim().is_empty() || req.query.len() > 32768 {
        return Err(api_err(StatusCode::BAD_REQUEST, "Invalid query"));
    }
    pcontext_core::scrubber::validate_plaintext(&[&req.query]).map_err(invalid)?;
    let matches = recall::select_scoped(&state.store, &binding, project.as_ref(), &req.query, None)
        .map_err(invalid)?;
    Ok(Json(
        json!({"matches":matches,"enabled":binding.recall,"budget":recall::BUDGET}),
    ))
}

#[derive(Deserialize)]
pub struct Vote {
    version: String,
    vote: Feedback,
}
pub async fn feedback(State(state): State<AppState>, Json(input): Json<Vote>) -> Reply {
    recall::rate(&state.store, &input.version, input.vote).map_err(invalid)?;
    Ok(Json(json!({"ok":true})))
}

pub async fn tune(State(state): State<AppState>, Json(edit): Json<recall::Tune>) -> Reply {
    if edit.project_dir.is_some() && state.demo_end.is_some() {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "Project paths unavailable in demo",
        ));
    }
    recall::tune(&state.store, edit).map_err(invalid)?;
    maybe_auto_reproject(&state);
    state.emit(DaemonEvent::ContextChanged);
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
pub struct Proposal {
    version: String,
}
pub async fn propose(State(state): State<AppState>, Json(input): Json<Proposal>) -> Reply {
    let id = recall::propose_shared(&state.store, &input.version).map_err(invalid)?;
    let pending = state.store.list_inbox(true).map_err(invalid)?;
    state.emit(DaemonEvent::InboxUpdated {
        pending_count: pending.len(),
    });
    Ok(Json(json!({"queued":id})))
}

#[derive(Deserialize)]
pub struct Clear {
    confirm: bool,
}
pub async fn clear(State(state): State<AppState>, Json(input): Json<Clear>) -> Reply {
    if !input.confirm {
        return Err(api_err(StatusCode::BAD_REQUEST, "Confirm history removal"));
    }
    Journal::open(&state.store)
        .map_err(invalid)?
        .clear()
        .map_err(invalid)?;
    Ok(Json(json!({"cleared":true})))
}
