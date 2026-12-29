pub mod agent_files_api;
mod distill_preview;
pub mod launch;
mod learning;
mod migration;
mod moments;
pub mod routes;
pub mod state;
mod transfer;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use pcontext_adapters::AdapterRegistry;
use pcontext_core::PContextStore;
use pcontext_distill::{run_sync, SyncOptions};

pub use routes::build_router;
pub use state::{AppState, ApprovalDecision, DaemonEvent, PendingApprovalView};

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] pcontext_core::CoreError),
}

/// Spawn a lightweight background loop that checks `HubConfig.distill.auto_sync_interval_minutes`
/// and runs incremental cross-harness harvesting + secret scrubbing automatically when enabled.
pub fn spawn_auto_sync_loop(state: AppState) {
    tokio::spawn(async move {
        let mut elapsed_minutes: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let interval = state
                .store
                .load_config()
                .ok()
                .filter(|c| c.distill.enabled)
                .map(|c| c.distill.auto_sync_interval_minutes)
                .unwrap_or(0);
            if interval == 0 {
                elapsed_minutes = 0;
                continue;
            }
            elapsed_minutes += 1;
            if elapsed_minutes < interval {
                continue;
            }
            elapsed_minutes = 0;

            let store = state.store.clone();
            let home = state.home_dir.clone();
            let bin = state.pcontext_bin.clone();
            let res = tokio::task::spawn_blocking(move || {
                let registry = AdapterRegistry::load(&store, home.clone(), bin)?;
                // Keep the existing unattended quota. Full backfills are user-initiated.
                let cfg = store.load_config()?.distill;
                let opts = SyncOptions {
                    max_sessions_per_harness: Some(if cfg.via_binding { 1 } else { 20 }),
                    ..Default::default()
                };
                run_sync(&store, &registry, &home, &opts)
            })
            .await;

            if let Ok(Ok(report)) = res {
                if report.candidates_queued > 0 {
                    if let Ok(pending) = state.store.list_inbox(true) {
                        state.emit(DaemonEvent::InboxUpdated {
                            pending_count: pending.len(),
                        });
                    }
                }
            }
        }
    });
}

/// Spawn a background watchdog that automatically locks the L0 Vault after idle inactivity.
pub fn spawn_vault_autolock_loop(state: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let mins = state
                .store
                .load_config()
                .map(|c| c.vault_auto_lock_minutes)
                .unwrap_or(15);
            if mins == 0 || !state.is_vault_unlocked() {
                continue;
            }
            let idle = state
                .last_vault_activity
                .lock()
                .map(|t| t.elapsed())
                .unwrap_or(Duration::ZERO);
            if idle >= Duration::from_secs(mins * 60) {
                if let Ok(mut guard) = state.vault.lock() {
                    if guard.take().is_some() {
                        state.emit(DaemonEvent::VaultStateChanged { unlocked: false });
                    }
                }
            }
        }
    });
}

pub async fn serve(
    store: PContextStore,
    home_dir: PathBuf,
    pcontext_bin: String,
    addr: SocketAddr,
) -> Result<(), DaemonError> {
    store.ensure_initialized()?;
    let state = AppState::new(store, home_dir, pcontext_bin);
    serve_with_state(state, addr).await
}

pub async fn serve_with_state(state: AppState, addr: SocketAddr) -> Result<(), DaemonError> {
    launch::LocalDaemon::bind(state, addr)?.serve().await
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Cursor;
    use std::time::Duration;

    use pcontext_core::{HarnessBinding, PContextStore, VaultAccess, WritePolicy};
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
        let token = state.admin_token().to_string();
        {
            let unlocked =
                VaultStore::unlock_with_passphrase(&store, "test-passphrase-123").unwrap();
            *state.vault.lock().unwrap() = Some(unlocked);
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.set_listen_port(addr.port());
        let base_url = format!("http://{addr}");
        let router = build_router(state.clone());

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

        // Wait for the pending JIT approval to arrive in daemon (requires admin token!)
        let client = reqwest::Client::new();
        let req_id = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let pending: Value = client
                    .get(format!("{base_url}/api/approvals/pending"))
                    .header("X-PContext-Token", &token)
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
            }
        })
        .await
        .expect("No JIT approval arrived within five seconds");

        // An unauthenticated local shell `curl` MUST NOT be able to self-approve!
        let rogue_approve = client
            .post(format!("{base_url}/api/approvals/{req_id}/decide"))
            .json(&json!({ "approved": true, "ttl_seconds": 60 }))
            .send()
            .await
            .unwrap();
        assert_eq!(rogue_approve.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Authenticated human UI approval succeeds
        let decide_resp = client
            .post(format!("{base_url}/api/approvals/{req_id}/decide"))
            .header("X-PContext-Token", &token)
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
        assert!(req_payload["fields"].get("full_name").is_none());

        let eph_path = PathBuf::from(req_payload["ephemeral_path"].as_str().unwrap());
        assert_eq!(
            fs::read(&eph_path).unwrap(),
            b"\xFF\xD8\xFF\xE0REAL_ID_BYTES"
        );

        let audit = AuditLog::open(&store.runtime_dir().join("audit.sqlite")).unwrap();
        let events = audit.list_recent(5).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].outcome, AuditOutcome::Approved);
        assert_eq!(events[0].item_id, "cn-id-front");

        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert!(!eph_path.exists());
    }

    #[tokio::test]
    async fn loopback_security_guard_blocks_unauthenticated_shell_and_foreign_localhost_ports() {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();

        let vault = VaultStore::init_with_passphrase(&store, "sec-pass-99").unwrap();
        let img_path = pctx_dir.path().join("passport.png");
        fs::write(&img_path, b"\x89PNG\r\n\x1a\nFAKE_PASSPORT").unwrap();
        vault
            .put_asset(
                "passport-scan",
                "Passport Photo",
                &["life-admin".into()],
                VaultAccess::AskEachTime,
                &img_path,
                BTreeMap::new(),
                None,
            )
            .unwrap();
        drop(vault);

        let state = AppState::new(
            store.clone(),
            fake_home.path().to_path_buf(),
            "pcontext".into(),
        );
        let token = state.admin_token().to_string();
        {
            let unlocked = VaultStore::unlock_with_passphrase(&store, "sec-pass-99").unwrap();
            *state.vault.lock().unwrap() = Some(unlocked);
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.set_listen_port(addr.port());
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::new();

        // 1. Unauthenticated local curl trying to steal vault secret MUST be blocked with 401
        let rogue_secret = client
            .get(format!("{base}/api/vault/items/passport-scan/secret"))
            .send()
            .await
            .unwrap();
        assert_eq!(rogue_secret.status(), reqwest::StatusCode::UNAUTHORIZED);

        let rogue_list = client
            .get(format!("{base}/api/vault/items"))
            .send()
            .await
            .unwrap();
        assert_eq!(rogue_list.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 2. Cross-origin malicious site AND unrelated localhost dev port MUST be blocked with 403
        let evil_resp = client
            .get(format!("{base}/api/vault/items"))
            .header("Origin", "https://evil-phishing.example")
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(evil_resp.status(), reqwest::StatusCode::FORBIDDEN);

        let foreign_port = client
            .get(format!("{base}/api/overview"))
            .header("Origin", "http://localhost:3000")
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(foreign_port.status(), reqwest::StatusCode::FORBIDDEN);

        let evil_fetch_site = client
            .post(format!("{base}/api/approvals/simulate"))
            .header("Sec-Fetch-Site", "cross-site")
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(evil_fetch_site.status(), reqwest::StatusCode::FORBIDDEN);

        // 3. Authenticated Tauri origin succeeds and streams blob from RAM with no-store
        let ok_resp = client
            .get(format!("{base}/api/vault/items/passport-scan/blob"))
            .header("Origin", "tauri://localhost")
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            ok_resp.headers().get("cache-control").unwrap(),
            "no-store, no-cache, must-revalidate"
        );
        assert_eq!(
            ok_resp.bytes().await.unwrap().as_ref(),
            b"\x89PNG\r\n\x1a\nFAKE_PASSPORT"
        );

        // 4. Declarative custom harness onboarding & editing via API + dry-run preview
        let add_adapter = client
            .post(format!("{base}/api/adapters"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "id": "windsurf-custom",
                "display_name": "Windsurf Custom",
                "detect_paths": ["~/.windsurf"],
                "instructions_path": "~/.windsurf/AGENTS.md",
                "skills_dir": "~/.windsurf/skills",
                "mcp_path": "~/.windsurf/mcp.json",
                "mcp_format": "json",
                "mcp_key_path": "mcpServers.pcontext"
            }))
            .send()
            .await
            .unwrap();
        assert!(add_adapter.status().is_success());

        let preview = client
            .post(format!("{base}/api/harnesses/windsurf-custom/preview"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "scenes": ["coding"], "vault": "deny" }))
            .send()
            .await
            .unwrap();
        assert!(preview.status().is_success());
        let pv: Value = preview.json().await.unwrap();
        assert_eq!(pv["compiled"]["resolved_scenes"], json!(["core", "coding"]));
    }

    #[tokio::test]
    async fn full_crud_out_of_sync_reproject_and_binding_preservation() {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let home = fake_home.path();
        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();

        let state = AppState::new(store.clone(), home.to_path_buf(), "pcontext".into());
        let token = state.admin_token().to_string();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.set_listen_port(addr.port());
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::new();

        // 1. Attach codex with custom max_tokens=1500 & write_policy=read-only
        let att1 = client
            .post(format!("{base}/api/harnesses/codex/attach"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "scenes": ["coding"],
                "vault": "deny",
                "max_tokens": 1500,
                "write_policy": "read-only"
            }))
            .send()
            .await
            .unwrap();
        assert!(att1.status().is_success());

        // Re-attaching without specifying max_tokens MUST preserve 1500 & read-only!
        let att2: Value = client
            .post(format!("{base}/api/harnesses/codex/attach"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "scenes": ["core", "coding"], "vault": "deny" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(att2["binding"]["projection"]["max_static_tokens"], 1500);
        assert_eq!(att2["binding"]["write_policy"], "read-only");
        let saved_b = store.get_binding("codex").unwrap();
        assert_eq!(saved_b.write_policy, WritePolicy::ReadOnly);

        // 2. Adding a new coding item marks codex as out_of_sync in /api/overview
        let _ = client
            .post(format!("{base}/api/items"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "kind": "methodology",
                "title": "Test Rule",
                "body": "Always run tests.",
                "scenes": ["coding"],
                "priority": "high"
            }))
            .send()
            .await
            .unwrap();

        let ov1: Value = client
            .get(format!("{base}/api/overview"))
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ov1["out_of_sync_harnesses"], json!(["codex"]));

        // 3. Edit the item via PUT, then call /api/harnesses/reproject-all -> synced!
        let edit_resp = client
            .put(format!("{base}/api/items/methodology/test-rule"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "title": "Updated Test Rule", "priority": "critical" }))
            .send()
            .await
            .unwrap();
        assert!(edit_resp.status().is_success());

        let rep: Value = client
            .post(format!("{base}/api/harnesses/reproject-all"))
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rep["reprojected"], json!(["codex"]));

        let ov2: Value = client
            .get(format!("{base}/api/overview"))
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ov2["out_of_sync_harnesses"], json!([]));

        // 4. Deleting a scene still referenced by codex returns 409 Conflict
        let del_sc = client
            .delete(format!("{base}/api/scenes/coding"))
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(del_sc.status(), reqwest::StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn agent_files_workbench_skills_radar_and_route_check_api() {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let home = fake_home.path();
        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();

        fs::create_dir_all(home.join(".claude")).unwrap();
        let claude_md = home.join(".claude/CLAUDE.md");
        fs::write(
            &claude_md,
            "# Existing\n\n## Code Style\n- Keep diffs small and verified.\n",
        )
        .unwrap();
        fs::create_dir_all(home.join(".codex/skills/rust-check")).unwrap();
        fs::write(
            home.join(".codex/skills/rust-check/SKILL.md"),
            "---\nname: rust-check\ndescription: Run clippy and tests\n---\n\n# Rust Check\n",
        )
        .unwrap();

        let state = AppState::new(store.clone(), home.to_path_buf(), "pcontext".into());
        let token = state.admin_token().to_string();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.set_listen_port(addr.port());
        let base = format!("http://{addr}");
        tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let client = reqwest::Client::new();

        // 1. Agent files radar blocks arbitrary /etc/passwd
        let bad_inspect = client
            .post(format!("{base}/api/agent-files/inspect"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "path": "/etc/passwd" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_inspect.status(), reqwest::StatusCode::FORBIDDEN);

        // 2. Inspect, diff, save with auto-backup, and absorb global CLAUDE.md
        let insp: Value = client
            .post(format!("{base}/api/agent-files/inspect"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "path": claude_md }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(insp["file"]["user_content"]
            .as_str()
            .unwrap()
            .contains("Code Style"));

        let diff: Value = client
            .post(format!("{base}/api/agent-files/diff"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "path": claude_md,
                "user_content": "# Existing\n\n## Code Style\n- Keep diffs minimal and fast.\n",
                "preserve_managed": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(diff["diff"]["changed"], true);

        let saved: Value = client
            .post(format!("{base}/api/agent-files/save"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "path": claude_md,
                "user_content": "# Existing\n\n## Code Style\n- Keep diffs minimal and fast.\n",
                "preserve_managed": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(saved["saved"], true);
        assert!(!saved["file"]["backups"].as_array().unwrap().is_empty());

        let abs: Value = client
            .post(format!("{base}/api/agent-files/absorb"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "path": claude_md, "scenes": ["coding"], "auto_approve": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(abs["report"]["candidates_created"], 1);

        // 3. External skills radar discovers & adopts ~/.codex/skills/rust-check
        let disc: Value = client
            .get(format!("{base}/api/skills/discover"))
            .header("X-PContext-Token", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let src_dir = disc["skills"][0]["source_dir"]
            .as_str()
            .unwrap()
            .to_string();
        let adopted: Value = client
            .post(format!("{base}/api/skills/adopt"))
            .header("X-PContext-Token", &token)
            .json(&json!({
                "selections": [{ "source_dir": src_dir, "scenes": ["coding"] }]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(adopted["report"]["adopted"], json!(["rust-check"]));

        // 4. Attach codex & run Route Check diagnostic
        let _ = client
            .post(format!("{base}/api/harnesses/codex/attach"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "scenes": ["coding"], "vault": "deny" }))
            .send()
            .await
            .unwrap();
        let route: Value = client
            .post(format!("{base}/api/route-check"))
            .header("X-PContext-Token", &token)
            .json(&json!({ "harness": "codex", "query": "clippy minimal diffs" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(route["harness"], "codex");
        assert!(route["token_budget"]["used"].as_u64().unwrap() > 0);
        assert_eq!(route["matched_items"].as_array().unwrap().len(), 1);
    }
}
