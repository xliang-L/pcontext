use pcontext_distill::{test_llm_connection, LlmDistillConfig};
use std::{
    io::{Read, Write},
    net::TcpListener,
};

#[test]
fn disabled_is_local_and_only_a_real_provider_reply_passes() {
    let disabled = pcontext_core::DistillSettings {
        enabled: false,
        base_url: "http://127.0.0.1:8000/v1".into(),
        ..Default::default()
    };
    assert!(LlmDistillConfig::from_hub_or_env(&disabled).is_none());
    for remote in [
        "http://localhost.invalid/v1",
        "http://remote.invalid/127.0.0.1",
        "https://user:pass@remote.invalid",
        "http://remote.invalid",
    ] {
        assert!(LlmDistillConfig::validate_url(remote).is_err());
    }
    for body in [
        r#"{"choices":[{"message":{"content":"OK"}}]}"#,
        r#"{"status":"ok"}"#,
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let fake = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let n = conn.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..n]);
            assert!(request.starts_with("POST /v1/chat/completions "));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer sample"));
            write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let cfg = LlmDistillConfig {
            base_url,
            model: "fixture".into(),
            api_key: "sample".into(),
        };
        assert_eq!(test_llm_connection(&cfg).is_ok(), body.contains("choices"));
        fake.join().unwrap();
    }
}

#[test]
fn later_turns_rescan_and_same_second_edits_are_seen_even_with_an_invalid_neighbor() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{run_sync, SyncOptions};
    use std::fs;
    use std::time::{Duration, UNIX_EPOCH};
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let registry = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let dir = home.path().join(".dsh/sessions/test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long.jsonl");
    let write = |label: &str, nanos| {
        let mut f = fs::File::create(&path).unwrap();
        writeln!(
            f,
            r#"{{"role":"user","content":"每次开始部署都必须先验证测试库可恢复。"}}	"#
        )
        .unwrap();
        for _ in 0..4100 {
            writeln!(f, r#"{{"type":"tool_output"}}"#).unwrap();
        }
        writeln!(
            f,
            r#"{{"role":"user","content":"以后每次发布之前必须确认{label}环境已备份。"}}	"#
        )
        .unwrap();
        f.set_modified(UNIX_EPOCH + Duration::new(1700000000, nanos))
            .unwrap();
    };
    write("甲", 100_000_000);
    fs::write(dir.join("bad.zst"), [0x28, 0xb5, 0x2f, 0xfd, 0x01]).unwrap();
    fs::write(dir.join("ignored.txt"), b"invalid text\n").unwrap();
    let opts = SyncOptions {
        offline_only: true,
        max_sessions_per_harness: 1,
        ..Default::default()
    };
    let run = |opts: &SyncOptions| run_sync(&store, &registry, home.path(), opts).unwrap();
    let preview = run(&SyncOptions {
        dry_run: true,
        ..opts.clone()
    });
    assert_eq!(preview.sessions_scanned, 1);
    assert_eq!(preview.turns_processed, 2);
    assert!(preview.warnings.iter().any(|w| w.contains("bad.zst")));
    assert!(preview.warnings.iter().any(|w| w.contains("ignored.txt")));
    assert!(store.list_inbox(true).unwrap().is_empty());
    let first = run(&opts);
    assert_eq!(first.candidates_queued, 2);
    assert!(first.candidates.iter().any(|c| c.body.contains("甲环境")));
    assert_eq!(run(&opts).sessions_scanned, 0);
    write("乙", 800_000_000);
    let second = run(&opts);
    assert_eq!(second.candidates_queued, 1);
    assert!(second.candidates[0].body.contains("乙环境"));
    let retry = run(&SyncOptions {
        rescan: true,
        ..opts
    });
    assert_eq!(
        (
            retry.sessions_scanned,
            retry.candidates_queued,
            retry.duplicates_skipped
        ),
        (1, 0, 2)
    );
}
