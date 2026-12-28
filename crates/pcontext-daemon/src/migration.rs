use crate::AppState;
use axum::{extract::State, http::StatusCode, Json};
use pcontext_adapters::surgical::expand_home;
use pcontext_vault::{migration, VaultError, VaultStore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Export,
    Verify,
    Restore,
}

#[derive(Deserialize)]
pub struct Request {
    action: Action,
    path: String,
    passphrase: String,
    destination: Option<String>,
    #[serde(default)]
    include_vault: bool,
}

pub async fn run(
    State(state): State<AppState>,
    Json(req): Json<Request>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let path = expand_home(req.path.trim(), &state.home_dir);
    let dest = req
        .destination
        .map(|value| expand_home(value.trim(), &state.home_dir))
        .unwrap_or_default();
    let passphrase = Zeroizing::new(req.passphrase);
    if !path.is_absolute()
        || !path.to_string_lossy().ends_with(".pctx.enc")
        || (req.action == Action::Restore
            && (!dest.is_absolute() || dest.starts_with(state.store.root())))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(
                json!({"error":"Use an absolute path ending in .pctx.enc and a new restore directory / 请使用 .pctx.enc 文件和全新的恢复目录"}),
            ),
        ));
    }
    let result = tokio::task::spawn_blocking(move || -> Result<_, VaultError> {
        match req.action {
            Action::Export => {
                if req.include_vault && VaultStore::is_initialized(&state.store) {
                    let guard = state.vault.lock().map_err(|_| VaultError::Locked)?;
                    migration::export(
                        &state.store,
                        Some(guard.as_ref().ok_or(VaultError::Locked)?),
                        &passphrase,
                        &path,
                    )
                } else {
                    migration::export(&state.store, None, &passphrase, &path)
                }
            }
            Action::Verify => migration::import(&path, &PathBuf::default(), &passphrase, true),
            Action::Restore => migration::import(&path, &dest, &passphrase, false),
        }
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":e.to_string()})),
        )
    })?
    .map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
    })?;
    Ok(Json(json!({"report":result})))
}
