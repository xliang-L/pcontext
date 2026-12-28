pub mod cursor;
pub mod error;
pub mod extractor;
pub mod harvest;
pub mod moments;
pub mod native;
pub mod pipeline;
mod workflow;

pub use error::{DistillError, Result};
pub use extractor::{distill_text, test_llm_connection, Extraction, LlmDistillConfig, LLM_SERVICE};
pub use harvest::{harvest_adapter_sessions, HarvestedSession, SessionTurn};
pub use pipeline::{run_sync, SyncOptions, SyncReport};

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use pcontext_adapters::AdapterRegistry;
    use pcontext_core::PContextStore;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn harvests_claude_codex_antigravity_and_zstd_dsh_with_scrubbing_and_incremental_cursors() {
        let pctx_dir = TempDir::new().unwrap();
        let fake_home = TempDir::new().unwrap();
        let home = fake_home.path();

        let store = PContextStore::new(pctx_dir.path().to_path_buf());
        store.init().unwrap();

        // 1. Claude Code JSONL session with a methodology cue + leaked API key
        fs::create_dir_all(home.join(".claude/projects/demo")).unwrap();
        fs::write(
            home.join(".claude/projects/demo/sess1.jsonl"),
            r#"{"type":"user","message":{"role":"user","content":"Always run cargo clippy before pushing Rust crates, and ignore my old token ghp_1234567890abcdefghij123456."}}
{"type":"assistant","message":{"role":"assistant","content":"Understood!"}}
"#,
        )
        .unwrap();

        // 2. Codex JSONL session
        fs::create_dir_all(home.join(".codex/sessions")).unwrap();
        fs::write(
            home.join(".codex/sessions/codex1.jsonl"),
            r#"{"role":"user","content":"My preference is concise bulleted answers with clickable file paths."}"#,
        )
        .unwrap();

        // 3. Antigravity transcript JSONL
        fs::create_dir_all(home.join(".gemini/antigravity/brain/conv1/.system_generated/logs"))
            .unwrap();
        fs::write(
            home.join(
                ".gemini/antigravity/brain/conv1/.system_generated/logs/transcript.jsonl",
            ),
            r#"{"type":"user_input","text":"永远不要把明文身份证号或密码写进 Git 仓库的 Markdown 文件里"}"#,
        )
        .unwrap();

        // 4. DeepSeek Harness (`dsh`) zstd-compressed JSONL session!
        fs::create_dir_all(home.join(".dsh/sessions/20261228")).unwrap();
        let dsh_path = home.join(".dsh/sessions/20261228/run1.jsonl.zst");
        {
            let file = fs::File::create(&dsh_path).unwrap();
            let mut enc = zstd::stream::write::Encoder::new(file, 3).unwrap();
            writeln!(
                enc,
                r#"{{"role":"user","content":"以后统一使用 Rust 构建本地优先的工具链与 MCP 服务"}}"#
            )
            .unwrap();
            enc.finish().unwrap();
        }

        fs::write(
            home.join(".dsh/sessions/20261228/plain.jsonl"),
            r#"{"role":"user","content":"每次修改数据库前必须演练备份恢复流程。"}"#,
        )
        .unwrap();
        let registry =
            AdapterRegistry::load(&store, home.to_path_buf(), "pcontext".into()).unwrap();

        assert!(run_sync(&store, &registry, home, &SyncOptions::default()).is_err());
        assert!(store.list_inbox(false).unwrap().is_empty());
        let (model, worker) = support::provider(4, support::echo);
        let opts = SyncOptions {
            llm_config: Some(model),
            offline_only: true,
            ..Default::default()
        };
        let report1 = run_sync(&store, &registry, home, &opts).unwrap();
        assert_eq!(report1.sessions_scanned, 5);
        assert!(report1.secrets_scrubbed >= 1);
        assert!(report1.candidates_queued >= 4);

        // Verify zero leaked GitHub token anywhere in inbox candidates
        let inbox = store.list_inbox(true).unwrap();
        assert!(inbox.len() >= 4);
        for c in &inbox {
            assert!(!c.body.contains("ghp_1234567890"));
            assert!(!c.title.contains("ghp_1234567890"));
        }

        worker.join().unwrap();
        assert_eq!(report1.llm_succeeded_sessions, 4);
        assert_eq!(report1.skipped_sessions, 1);
        assert!(inbox
            .iter()
            .all(|c| c.source_quote.as_deref() == Some(&c.body)
                && c.source_model.as_deref() == Some("test-model")));
        // A model result is authoritative even when a term suggests a different category.
        assert!(inbox
            .iter()
            .any(|c| c.body.contains("身份证") && c.scenes == ["coding"]));

        // Second sync with unchanged files MUST skip all 5 sessions (incremental cursor!)
        let report2 = run_sync(&store, &registry, home, &opts).unwrap();
        assert_eq!(report2.sessions_scanned, 0);
        assert_eq!(report2.candidates_queued, 0);
    }
}
