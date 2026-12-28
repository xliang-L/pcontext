use pcontext_core::{HarnessBinding, PContextStore, VaultAccess};
use pcontext_daemon::{build_router, AppState};
use pcontext_vault::{VaultItemKind, VaultStore};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::time::Duration;
use tempfile::TempDir;

#[tokio::test]
async fn policy_and_revocation_apply_to_pending_and_new_requests() {
    let tmp = TempDir::new().unwrap();
    let store = PContextStore::new(tmp.path().join("store"));
    store.init().unwrap();
    let vault = VaultStore::init_with_passphrase(&store, "fixture-phrase").unwrap();
    assert!(VaultStore::init_with_passphrase(&store, "never-replace").is_err());
    let mut binding =
        HarnessBinding::new("dsh", vec!["life-admin".into()], VaultAccess::AskEachTime);
    store.save_binding(&binding).unwrap();
    for (id, policy) in [
        ("secret", VaultAccess::AskEachTime),
        ("private", VaultAccess::Deny),
        ("meta", VaultAccess::MetadataOnly),
    ] {
        vault
            .put_record(
                id,
                VaultItemKind::Secret,
                id,
                &binding.scenes,
                policy,
                [("field".into(), "test-only".into())].into(),
                None,
            )
            .unwrap();
    }
    let app = AppState::new(store.clone(), tmp.path().into(), "test".into());
    *app.vault.lock().unwrap() = Some(vault);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api", listener.local_addr().unwrap());
    app.set_listen_port(listener.local_addr().unwrap().port());
    let router = build_router(app.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap();
    let items: Value = client
        .get(format!("{base}/vault/items?binding=dsh"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(items["items"].as_array().unwrap().len(), 2);
    let request = |id: &str| {
        client
            .post(format!("{base}/approvals/request"))
            .json(&json!({"harness":"dsh","reason":"test","item_id":id,"fields":["field"]}))
    };
    for id in ["meta", "private"] {
        assert_eq!(
            request(id).send().await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }
    let mut life = store.get_scene("life-admin").unwrap();
    let catalog = || client.get(format!("{base}/vault/items?binding=dsh"));
    life.defaults.vault_access = VaultAccess::Deny;
    store.save_scene(&life).unwrap();
    assert_eq!(
        catalog().send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request("secret").send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    life.defaults.vault_access = VaultAccess::MetadataOnly;
    store.save_scene(&life).unwrap();
    let narrowed: Value = catalog().send().await.unwrap().json().await.unwrap();
    assert_eq!(narrowed["items"].as_array().unwrap().len(), 2);
    assert!(narrowed["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| it["policy"] == "metadata-only"));
    assert_eq!(
        request("secret").send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    for mode in ["revoke", "edit", "scene", "allow-list"] {
        life.defaults.vault_access = VaultAccess::AskEachTime;
        store.save_scene(&life).unwrap();
        store.save_binding(&binding).unwrap();
        let task = tokio::spawn(request("secret").send());
        let id = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(id) = app.pending_approvals.lock().await.keys().next() {
                    break id.clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if mode == "revoke" {
            store.delete_binding("dsh").unwrap();
        } else if mode == "scene" {
            life.defaults.vault_access = VaultAccess::MetadataOnly;
            store.save_scene(&life).unwrap();
        } else if mode == "allow-list" {
            let mut revoked = binding.clone();
            revoked.vault.allowed_scenes.clear();
            store.save_binding(&revoked).unwrap();
        } else {
            app.vault
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .put_record(
                    "secret",
                    VaultItemKind::Secret,
                    "changed",
                    &binding.scenes,
                    VaultAccess::AskEachTime,
                    [("field".into(), "changed".into())].into(),
                    None,
                )
                .unwrap();
        }
        let decision = client
            .post(format!("{base}/approvals/{id}/decide"))
            .header("X-PContext-Token", app.admin_token())
            .json(&json!({"approved":true}))
            .send()
            .await
            .unwrap();
        assert!(decision.status().is_success());
        let result = task.await.unwrap().unwrap();
        assert_eq!(result.status(), StatusCode::FORBIDDEN);
        assert!(!result.text().await.unwrap().contains("test-only"));
    }
    binding.scenes = vec!["coding".into()];
    store.save_binding(&binding).unwrap();
    assert_eq!(
        request("secret").send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    server.abort();
}
