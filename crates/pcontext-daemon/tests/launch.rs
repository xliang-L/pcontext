use pcontext_core::{endpoint::Endpoint, PContextStore};
use pcontext_daemon::{
    launch::{launch_url, LocalDaemon},
    AppState,
};
use reqwest::{Client, StatusCode};
use std::time::Duration;
use tempfile::TempDir;

#[tokio::test]
async fn tickets_are_private_single_use_and_scoped_to_one_daemon_lifetime() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().join("store"));
    store.init().unwrap();
    let state = AppState::new(store.clone(), dir.path().into(), "pcontext".into());
    assert!(LocalDaemon::bind(state.clone(), "0.0.0.0:0".parse().unwrap()).is_err());
    let daemon = LocalDaemon::bind(state.clone(), "127.0.0.1:0".parse().unwrap()).unwrap();
    assert!(LocalDaemon::bind(state.clone(), "127.0.0.1:0".parse().unwrap()).is_err());
    let endpoint = Endpoint::active(&store).unwrap().unwrap();
    let ticket = launch_url(&store).unwrap();
    assert!(!ticket.contains(state.admin_token()));
    assert!(
        !std::fs::read_to_string(store.runtime_dir().join("daemon.json"))
            .unwrap()
            .contains(state.admin_token())
    );
    let server = tokio::spawn(daemon.serve());
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let response = client.get(&ticket).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let cookie = response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(
        client.get(&ticket).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(format!("{}/api/overview", endpoint.base()))
            .header("cookie", cookie)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    server.abort();
    let _ = server.await;
    assert!(Endpoint::active(&store).unwrap().is_none());
    assert!(launch_url(&store).is_err());
}

#[test]
fn occupied_port_is_not_treated_as_an_authenticated_service() {
    let tmp = TempDir::new().unwrap();
    let store = PContextStore::new(tmp.path().join("hub"));
    store.init().unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = other.local_addr().unwrap();
    let state = AppState::new(store.clone(), tmp.path().into(), "pcontext".into());
    assert!(LocalDaemon::bind(state.clone(), addr).is_err());
    let fallback = LocalDaemon::bind_preferred(state, addr).unwrap();
    assert_ne!(fallback.endpoint().unwrap().addr, addr);
    assert!(!launch_url(&store).unwrap().contains(&addr.to_string()));
}
