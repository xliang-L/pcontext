//! Device transfer uses the same encrypted format as the CLI. It never launches
//! imported code or publishes a user's tool configuration.
use crate::{routes::api_err, AppState};
use axum::{
    extract::{Multipart, State},
    http::StatusCode,
    Json,
};
use pcontext_vault::{migration, VaultError, VaultStore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempPath};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
use zeroize::Zeroizing;

type Error = (StatusCode, Json<Value>);
type Reply = Result<Json<Value>, Error>;
const TTL: Duration = Duration::from_secs(600);
pub const MAX_FILE: usize = 520 * 1024 * 1024;

pub(crate) struct PendingTransfer {
    id: String,
    created: Instant,
    file: TempPath,
}
fn failed(e: impl ToString) -> Error {
    api_err(StatusCode::BAD_REQUEST, e.to_string())
}
fn invalid_archive(_: VaultError) -> Error {
    api_err(
        StatusCode::BAD_REQUEST,
        "无法验证换机包，请检查口令和文件完整性。 / Check the passphrase and archive integrity.",
    )
}

#[derive(Deserialize)]
pub struct SendRequest {
    passphrase: String,
    include_vault: bool,
}

pub async fn send(State(state): State<AppState>, Json(request): Json<SendRequest>) -> Reply {
    let pass = Zeroizing::new(request.passphrase);
    let mut folder = state.home_dir.join("Downloads");
    if !folder.is_dir() {
        folder = state.home_dir.clone();
    }
    let name = format!(
        "PContext-{}-{}.pctx.enc",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        &Uuid::new_v4().simple().to_string()[..8]
    );
    let path = folder.join(name);
    tokio::task::spawn_blocking(move||{
        if request.include_vault && VaultStore::is_initialized(&state.store){
            let guard=state.vault.lock().unwrap();
            let vault=guard.as_ref().ok_or_else(||api_err(StatusCode::LOCKED,"请先解锁保险库 / Unlock the vault before including it."))?;
            migration::export(&state.store,Some(vault),&pass,&path).map_err(failed)?;
        }else{
            migration::export(&state.store,None,&pass,&path).map_err(failed)?;
        }
        let verified=migration::import(&path,std::path::Path::new(""),&pass,true)
            .map_err(|_| api_err(StatusCode::UNPROCESSABLE_ENTITY,"生成后校验失败，请勿使用本次文件。 / Verification failed. Do not use this file."))?;
        Ok(Json(json!({"path":path,"report":verified})))
    }).await.map_err(failed)?
}

/// Multipart is streamed into a private temporary file. Only ciphertext is
/// retained between preview and confirmation. A second check consumes it.
pub async fn inspect(State(state): State<AppState>, mut form: Multipart) -> Reply {
    let file = NamedTempFile::new_in(state.store.runtime_dir()).map_err(failed)?;
    let (writer, path) = file.into_parts();
    let mut writer = tokio::fs::File::from_std(writer);
    let mut password = None;
    let mut size = 0;
    while let Some(mut field) = form.next_field().await.map_err(failed)? {
        match field.name() {
            Some("passphrase") if password.is_none() => {
                let mut buf = Zeroizing::new(Vec::new());
                while let Some(bytes) = field.chunk().await.map_err(failed)? {
                    if buf.len() + bytes.len() > 4096 {
                        return Err(failed("Passphrase exceeds 4096 bytes"));
                    }
                    buf.extend_from_slice(&bytes);
                }
                password = Some(Zeroizing::new(
                    std::str::from_utf8(&buf).map_err(failed)?.to_owned(),
                ));
            }
            Some("file")
                if size == 0 && field.file_name().is_some_and(|s| s.ends_with(".pctx.enc")) =>
            {
                while let Some(bytes) = field.chunk().await.map_err(failed)? {
                    size += bytes.len();
                    if size > MAX_FILE {
                        return Err(failed("Archive exceeds 520 MiB"));
                    }
                    writer.write_all(&bytes).await.map_err(failed)?;
                }
            }
            _ => {
                return Err(failed(
                    "请选择一份 .pctx.enc 文件 / Select one .pctx.enc file.",
                ))
            }
        }
    }
    writer.flush().await.map_err(failed)?;
    drop(writer);
    let pass = password.ok_or_else(|| failed("Missing passphrase"))?;
    let store = state.store.clone();
    let (file, report, empty) = tokio::task::spawn_blocking(move || {
        let report = migration::import(&path, std::path::Path::new(""), &pass, true)
            .map_err(invalid_archive)?;
        Ok::<_, Error>((path, report, store.can_activate_transfer().map_err(failed)?))
    })
    .await
    .map_err(failed)??;
    let id = Uuid::new_v4().to_string();
    *state.transfer.lock().await = Some(PendingTransfer {
        id: id.clone(),
        created: Instant::now(),
        file,
    });
    let slot = std::sync::Arc::downgrade(&state.transfer);
    let expires = id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(TTL).await;
        if let Some(cache) = slot.upgrade() {
            let mut entry = cache.lock().await;
            if entry.as_ref().is_some_and(|t| t.id == expires) {
                *entry = None;
            }
        }
    });
    Ok(Json(
        json!({"transfer_id":id,"report":report,"can_activate":empty}),
    ))
}

#[derive(Deserialize)]
pub struct Confirm {
    transfer_id: String,
    passphrase: String,
    activate: bool,
}

pub async fn receive(State(state): State<AppState>, Json(input): Json<Confirm>) -> Reply {
    let pass = Zeroizing::new(input.passphrase);
    let pending = state
        .transfer
        .lock()
        .await
        .take_if(|p| p.id == input.transfer_id && p.created.elapsed() < TTL)
        .ok_or_else(|| {
            api_err(
                StatusCode::CONFLICT,
                "校验已过期，请重新选择文件。 / Verify this file again.",
            )
        })?;
    let store = state.store.clone();
    let home = state.home_dir.clone();
    let result = tokio::task::spawn_blocking(move || {
        let (dest, report) = if input.activate {
            let report =
                migration::activate_on_empty(&store, &pending.file, &pass).map_err(failed)?;
            (store.library_root(), report)
        } else {
            let path = home.join(format!(
                "PContext-Restored-{}",
                &Uuid::new_v4().simple().to_string()[..10]
            ));
            let report = migration::import(&pending.file, &path, &pass, false).map_err(failed)?;
            (path, report)
        };
        Ok::<_, Error>(json!({"path":dest,"active":input.activate,"report":report}))
    })
    .await
    .map_err(failed)??;
    if input.activate {
        *state.distill_preview.lock().await = None;
        state.emit(crate::state::DaemonEvent::ContextChanged);
    }
    Ok(Json(result))
}
