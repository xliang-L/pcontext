mod support;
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
            provider: pcontext_core::ModelSource::Api,
            binding: None,
            progress: None,
            semantic_review: false,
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
    let (model, worker) = support::provider(4, support::echo);
    let opts = SyncOptions {
        llm_config: Some(model),
        offline_only: true,
        max_sessions_per_harness: Some(1),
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
    worker.join().unwrap();
}

#[test]
fn ungrounded_suggestions_and_transport_errors_do_not_consume_sessions() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{run_sync, SyncOptions};
    use serde_json::json;
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let reg = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let dir = home.path().join(".codex/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let message = "以后每次提交都要补充测试。";
    let mut turns = vec![
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
            {"type":"input_text","text":"# AGENTS.md instructions\n\n<INSTRUCTIONS>\n以后提交都要重建项目。\n</INSTRUCTIONS>"},
            {"type":"input_text","text":"<environment_context>cwd</environment_context>"}
        ]}}),
        json!({"role":"user","content":message}),
        json!({"role":"assistant","content":"以后每次提交都要重建项目。"}),
        json!({"role":"user","content":"密码：ExampleOnly8901"}),
    ];
    std::fs::write(
        dir.join("sample.jsonl"),
        turns
            .drain(..)
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let (cfg, worker) = support::provider(4, move |n, seen| {
        assert_eq!(seen, [message]);
        let candidate = json!({"title":"检查规范","kind":"methodology","body":"提交前补测试。","scenes":["coding"],"evidence":message,"useful":true});
        match n {
            0 => (503, json!({})),
            1 => (
                200,
                json!({"candidates":[{"evidence":"以后每次提交都要重建项目。","title":"错","kind":"methodology","body":"错误依据","scenes":["coding"]},
                {"kind":"memory","title":"无效场景","body":message,"scenes":["made-up"],"evidence":message},
                {"kind":"memory","title":"敏感值","body":"密码：ExampleOnly1111","scenes":["coding"],"evidence":message}]}),
            ),
            2 => (200, json!({"missing":[] })),
            _ => (200, json!({"candidates":[candidate]})),
        }
    });
    let mut opts = SyncOptions {
        llm_config: Some(cfg),
        offline_only: true,
        ..Default::default()
    };
    let go = |o: &SyncOptions| run_sync(&store, &reg, home.path(), o).unwrap();
    for n in 0..3 {
        let r = go(&opts);
        assert_eq!(
            (
                r.sessions_scanned,
                r.llm_failed_sessions,
                r.candidates_queued
            ),
            (1, 1, 0)
        );
        if n == 1 {
            assert_eq!(r.rejected, 3);
        }
        assert!(store.list_inbox(true).unwrap().is_empty());
    }
    let final_run = go(&opts);
    assert!(final_run.used_llm);
    assert_eq!(
        final_run.candidates[0].source_quote.as_deref(),
        Some(message)
    );
    assert_eq!(go(&opts).sessions_scanned, 0);
    worker.join().unwrap();
    opts.llm_config.as_mut().unwrap().base_url = "https://example.invalid/v1".into();
    assert!(run_sync(&store, &reg, home.path(), &opts).is_err());
}

#[test]
fn a_bounded_successful_scan_does_not_repeat_or_skip_back_over_a_correction() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{run_sync, SyncOptions};
    use serde_json::json;
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let registry = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let dir = home.path().join(".codex/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let correction = "撤回之前的要求。".repeat(710);
    let recent = "接下来按新约定写报告。";
    let file = ["早期未修正的偏好。", &correction, recent]
        .map(|text| json!({"role":"user","content":text}).to_string())
        .join("\n");
    std::fs::write(dir.join("long.jsonl"), file).unwrap();
    let (model, worker) = support::provider(1, move |_, turns| {
        assert_eq!(turns, vec![recent.to_owned()]);
        (200, json!({"candidates":[]}))
    });
    let opts = SyncOptions {
        harnesses: vec!["codex".into()],
        llm_config: Some(model),
        offline_only: true,
        ..Default::default()
    };
    let run = || run_sync(&store, &registry, home.path(), &opts).unwrap();
    let first = run();
    assert_eq!(first.llm_succeeded_sessions, 1);
    assert!(first.warnings.iter().any(|w| w.contains("2 messages")));
    worker.join().unwrap();
    assert_eq!(run().sessions_scanned, 0);
}

#[test]
fn exact_quotes_do_not_authorize_turning_optional_conditions_into_bans() {
    use pcontext_core::PContextStore;
    use pcontext_distill::distill_text;
    use serde_json::json;
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let scenes = store.list_scenes().unwrap();
    let source = "酒店不必带早餐，订房必须能免费取消。";
    let english = "A hotel breakfast is optional. Free cancellation is required.";
    let (mut cfg, worker) = support::provider(6, |index, turns| {
        let body = match index {
            0 => "酒店不得包含早餐，且必须能免费取消。",
            1 => "Breakfast must not be included.",
            2 => "酒店必须支持免费取消，早餐可选。",
            4 => "住宿不提供早餐，且必须能免费取消。",
            5 => "订房必须能免费取消。",
            _ => "订房不强求早餐，但禁止选不可取消的房型。",
        };
        (
            200,
            json!({"candidates":[{"title":"Hotel","kind":"memory","body":body,"scenes":["life-admin"],"evidence":turns[0]}]}),
        )
    });
    for (i, input) in [
        source,
        english,
        source,
        "订房不强求早餐，但禁止选不可取消的房型。",
        source,
        source,
    ]
    .into_iter()
    .enumerate()
    {
        cfg.semantic_review = i == 1;
        let result = distill_text(input, &scenes, &cfg).unwrap();
        assert_eq!(result.filtered, usize::from(i < 2 || i == 4));
        assert_eq!(result.candidates.len(), usize::from(i >= 2 && i != 4));
        assert_eq!(result.rejected, 0);
    }
    worker.join().unwrap();
}

#[test]
fn json_model_scene_handles_resolve_only_against_the_current_request() {
    use pcontext_core::{slugify, PContextStore};
    use pcontext_distill::distill_text;
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let store = PContextStore::new(root.path().join("hub"));
    store.init().unwrap();
    let mut custom = store.get_scene("coding").unwrap();
    custom.name = "旅行摄影".into();
    custom.id = slugify(&custom.name);
    let original = custom.id.clone();
    let (cfg, worker) = support::provider(2, |idx, turns| {
        let suggestion = |scene: &str| json!({"evidence":turns[0],"title":"拍摄","body":turns[0],"kind":"memory","scenes":[scene]});
        let rows = if idx == 0 {
            vec![
                suggestion("@2"),
                suggestion("@20"),
                suggestion("life-admin"),
            ]
        } else {
            vec![suggestion("@2")]
        };
        (200, json!({"candidates":rows}))
    });
    let text = "每次旅行拍摄，我都只保留原片。";
    let base = store.get_scene("core").unwrap();
    let result = distill_text(text, &[base.clone(), custom.clone()], &cfg).unwrap();
    assert_eq!(result.candidates.len(), 1);
    assert_eq!(result.candidates[0].scenes, [original]);
    assert_eq!(result.rejected, 2);
    let second = distill_text(text, &[base], &cfg).unwrap();
    assert_eq!(second.rejected, 1);
    assert!(second.candidates.is_empty());
    worker.join().unwrap();
    assert!(distill_text(text, &[], &cfg).unwrap().candidates.is_empty());
}

fn user_record(text: &str) -> String {
    format!("{}\n", serde_json::json!({"role":"user","content":text}))
}

#[test]
fn backfills_all_selected_files_once_including_archives_and_legacy_cursors() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{cursor::CursorStore, run_sync, SyncOptions};
    use std::{fs, time::UNIX_EPOCH};
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let registry = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let active = home.path().join(".codex/sessions");
    let archive = home.path().join(".codex/archived_sessions");
    let other = home.path().join(".claude/projects/other");
    for dir in [&active, &archive, &other] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(other.join("ignored.jsonl"), user_record("DO_NOT_SEND")).unwrap();
    for i in 0..67 {
        let dir = if i < 63 { &active } else { &archive };
        fs::write(
            dir.join(format!("{i}.jsonl")),
            user_record(&format!("规则 {i}")),
        )
        .unwrap();
    }
    let path = archive.join("66.jsonl");
    let metadata = fs::metadata(&path).unwrap();
    CursorStore::open(&store.index_db_path())
        .unwrap()
        .upsert(
            &path,
            "codex",
            metadata.len(),
            metadata
                .modified()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64,
        )
        .unwrap();
    let (model, worker) = support::provider(67, {
        let mut_seen = std::sync::Mutex::new(std::collections::HashSet::new());
        move |_, turns| {
            assert_eq!(turns.len(), 1);
            assert!(turns[0].starts_with("规则 "));
            assert!(mut_seen.lock().unwrap().insert(turns[0].clone()));
            (200, serde_json::json!({"candidates":[]}))
        }
    });
    let opts = SyncOptions {
        harnesses: vec!["codex".into()],
        llm_config: Some(model),
        offline_only: true,
        ..Default::default()
    };
    let run = || run_sync(&store, &registry, home.path(), &opts).unwrap();
    let backfill = run();
    assert_eq!(
        (
            backfill.sessions_scanned,
            backfill.llm_succeeded_sessions,
            backfill.messages_sent
        ),
        (67, 67, 67)
    );
    worker.join().unwrap();
    assert_eq!(run().sessions_scanned, 0);
    assert!(store.list_inbox(true).unwrap().is_empty());
}

#[test]
fn long_session_retries_only_unfinished_windows_and_sends_only_appends() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{run_sync, SyncOptions};
    use std::fs;
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let registry = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let dir = home.path().join(".codex/sessions");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long.jsonl");
    let mut text = (0..161)
        .map(|i| user_record(&format!("规则 {i}")))
        .collect::<String>();
    fs::write(&path, &text).unwrap();
    let (model, worker) = support::provider(6, move |n, turns| {
        let (start, len) = match n {
            // Four of the 80 slots are context for possible corrections.
            0 => (0, 76),
            1 | 2 => (76, 76),
            3 => (152, 9),
            4 => (161, 1),
            _ => (999, 1),
        };
        assert_eq!(
            turns,
            (start..start + len)
                .map(|i| format!("规则 {i}"))
                .collect::<Vec<_>>()
        );
        if n == 1 {
            return (503, serde_json::json!({}));
        }
        support::echo(n, vec![turns[0].clone()])
    });
    let opts = SyncOptions {
        harnesses: vec!["codex".into()],
        llm_config: Some(model),
        offline_only: true,
        ..Default::default()
    };
    let run = || run_sync(&store, &registry, home.path(), &opts).unwrap();
    let broken = run();
    assert_eq!(
        (broken.llm_failed_sessions, broken.candidates_queued),
        (1, 1)
    );
    let resumed = run();
    assert_eq!(
        (
            resumed.message_batches,
            resumed.messages_sent,
            resumed.candidates_queued
        ),
        (2, 85, 2)
    );
    assert_eq!(run().sessions_scanned, 0);
    text.push_str("{\"role\":\"assistant\",\"content\":\"never send\"}\n");
    fs::write(&path, &text).unwrap();
    let assistant = run();
    assert_eq!(
        (assistant.skipped_sessions, assistant.message_batches),
        (1, 0)
    );
    text.push_str(&user_record("规则 161"));
    fs::write(&path, &text).unwrap();
    assert_eq!(run().messages_sent, 1);
    fs::write(&path, user_record("规则 999")).unwrap();
    assert_eq!(run().candidates_queued, 1);
    worker.join().unwrap();
}

#[test]
fn byte_windows_preserve_whole_messages_and_only_actionable_proposals() {
    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use pcontext_distill::{run_sync, SyncOptions};
    use serde_json::json;
    let home = tempfile::tempdir().unwrap();
    let store = PContextStore::new(home.path().join("hub"));
    store.init().unwrap();
    let registry = AdapterRegistry::load(&store, home.path().into(), "pcontext".into()).unwrap();
    let dir = home.path().join(".codex/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let status = "这次部署已经完成。";
    let rule = "以后发布前先验证备份可用。";
    let text = format!(
        "{}{}{}{}",
        user_record(status),
        user_record(&"甲".repeat(3200)),
        user_record(&"乙".repeat(3000)),
        user_record(rule)
    );
    std::fs::write(dir.join("windows.jsonl"), text).unwrap();
    let (model, worker) = support::provider(2, move |i, turns| {
        let quote = if i == 0 { status } else { rule };
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[i], quote);
        assert!(turns.iter().map(String::len).sum::<usize>() <= 14_000);
        (
            200,
            json!({"candidates":[{"kind":"methodology","title":"部署","evidence":quote,"body":quote,"scenes":["coding"],"useful":i==1}]}),
        )
    });
    let opts = SyncOptions {
        harnesses: vec!["codex".into()],
        llm_config: Some(model),
        offline_only: true,
        ..Default::default()
    };
    let run = || run_sync(&store, &registry, home.path(), &opts).unwrap();
    let report = run();
    assert_eq!(
        (
            report.message_batches,
            report.filtered,
            report.candidates_queued
        ),
        (2, 1, 1)
    );
    assert_eq!(report.candidates[0].body, rule);
    worker.join().unwrap();
    assert_eq!(run().sessions_scanned, 0);
}
