pub mod routes;
pub mod state;

use std::net::SocketAddr;
use std::path::PathBuf;

use pcontext_core::PContextStore;
use tokio::net::TcpListener;

pub use routes::build_router;
pub use state::{AppState, ApprovalDecision, DaemonEvent, PendingApprovalView};

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] pcontext_core::CoreError),
}

pub async fn serve(
    store: PContextStore,
    home_dir: PathBuf,
    pcontext_bin: String,
    addr: SocketAddr,
) -> Result<(), DaemonError> {
    store.ensure_initialized()?;
    let state = AppState::new(store, home_dir, pcontext_bin);
    let router = build_router(state);
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Cursor;
    use std::time::Duration;

    use pcontext_core::{HarnessBinding, PContextStore, VaultAccess};
    use pcontext_mcp::McpServer;
    use pcontext_vault::{AuditLog, AuditOutcome, VaultStore};
    use serde_json::{json, Value};
    use tempfile::TempDir;
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn end_to_end_jit_vault_approval_from_mcp_through_daemon_with_ttl_auto_wipe() {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();

        // Prepare L0 encrypted vault with an identity record AND an ID card photo
        let vault = VaultStore::init_with_passphrase(&store, "test-passphrase-123").unwrap();
        let mut fields = BTreeMap::new();
        fields.insert("full_name".into(), "Li Si".into());
        fields.insert("phone".into(), "13900139000".into());
        let sample_img = pctx_dir.path().join("id_front.jpg");
        fs::write(&sample_img, b"\xFF\xD8\xFF\xE0REAL_ID_BYTES").unwrap();
        vault
            .put_asset(
                "cn-id-front",
                "ID Card Front",
                &["life-admin".into()],
                VaultAccess::AskEachTime,
                &sample_img,
                fields,
                None,
            )
            .unwrap();
        drop(vault);

        // Save binding for `dsh` with `life-admin` + `ask-each-time`
        let binding =
            HarnessBinding::new("dsh", vec!["life-admin".into()], VaultAccess::AskEachTime);
        store.save_binding(&binding).unwrap();

        // Boot real Axum daemon on 127.0.0.1:0
        let state = AppState::new(
            store.clone(),
            fake_home.path().to_path_buf(),
            "pcontext".into(),
        );
        // Unlock vault in daemon state
        {
            let unlocked =
                VaultStore::unlock_with_passphrase(&store, "test-passphrase-123").unwrap();
            *state.vault.lock().unwrap() = Some(unlocked);
        }
        let router = build_router(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        // Spawn blocking MCP client that calls `pcontext_vault_list` and `pcontext_vault_request`
        let store_for_mcp = store.clone();
        let binding_for_mcp = binding.clone();
        let url_for_mcp = base_url.clone();
        let mcp_handle = tokio::task::spawn_blocking(move || {
            let input = [
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"pcontext_vault_list","arguments":{}}}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"pcontext_vault_request","arguments":{"item_id":"cn-id-front","fields":["phone"],"include_blob":true,"reason":"Upload KYC photo"}}}),
            ]
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");

            let mut server =
                McpServer::from_binding_with_daemon(store_for_mcp, binding_for_mcp, url_for_mcp)
                    .unwrap();
            let mut out = Vec::new();
            server
                .run_io(Cursor::new(input.as_bytes()), &mut out)
                .unwrap();
            String::from_utf8(out).unwrap()
        });

        // Wait for the pending JIT approval to arrive in daemon, then approve with 1-second TTL
        let client = reqwest::Client::new();
        let req_id = loop {
            let pending: Value = client
                .get(format!("{base_url}/api/approvals/pending"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if let Some(first) = pending["pending"].as_array().and_then(|a| a.first()) {
                break first["request_id"].as_str().unwrap().to_string();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        };

        let decide_resp = client
            .post(format!("{base_url}/api/approvals/{req_id}/decide"))
            .json(&json!({ "approved": true, "ttl_seconds": 1 }))
            .send()
            .await
            .unwrap();
        assert!(decide_resp.status().is_success());

        // Inspect MCP responses
        let raw_mcp_out = mcp_handle.await.unwrap();
        let lines: Vec<Value> = raw_mcp_out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);

        let list_payload: Value =
            serde_json::from_str(lines[0]["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(list_payload["items"][0]["id"], "cn-id-front");

        let req_payload: Value =
            serde_json::from_str(lines[1]["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(req_payload["approved"], true);
        assert_eq!(req_payload["fields"]["phone"], "13900139000");
        assert!(req_payload["fields"].get("full_name").is_none()); // least-privilege field filter!

        let eph_path = PathBuf::from(req_payload["ephemeral_path"].as_str().unwrap());
        assert_eq!(
            fs::read(&eph_path).unwrap(),
            b"\xFF\xD8\xFF\xE0REAL_ID_BYTES"
        );

        // Verify audit trail recorded Approved
        let audit = AuditLog::open(&store.runtime_dir().join("audit.sqlite")).unwrap();
        let events = audit.list_recent(5).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].outcome, AuditOutcome::Approved);
        assert_eq!(events[0].item_id, "cn-id-front");

        // Wait for 1s TTL auto-wipe and confirm ephemeral ID photo is destroyed!
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert!(!eph_path.exists());
    }
}
