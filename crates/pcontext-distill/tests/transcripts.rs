//! Native files are fabricated in a temporary home. No user profiles or model calls.
use std::fs;

use pcontext_adapters::AdapterRegistry;
use pcontext_core::PContextStore;
use pcontext_distill::{cursor::CursorStore, harvest_adapter_sessions, HarvestedSession};

struct Home {
    dir: tempfile::TempDir,
    registry: AdapterRegistry,
    cursors: CursorStore,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("home [a]")
            .tempdir()
            .unwrap();
        let store = PContextStore::new(dir.path().join("hub"));
        store.init().unwrap();
        let registry = AdapterRegistry::load(&store, dir.path().into(), "pcontext".into()).unwrap();
        let cursors = CursorStore::open(&store.index_db_path()).unwrap();
        Self {
            dir,
            registry,
            cursors,
        }
    }

    fn put(&self, path: &str, data: &str) {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn read(&self, id: &str) -> pcontext_distill::Result<Vec<HarvestedSession>> {
        harvest_adapter_sessions(self.registry.get(id)?, self.dir.path(), &self.cursors, 20)
    }

    fn check(&self, id: &str, expected: &[(&str, &str)]) -> HarvestedSession {
        let mut sessions = self.read(id).unwrap();
        assert_eq!(sessions.len(), 1, "{id}");
        let session = sessions.pop().unwrap();
        let found: Vec<_> = session
            .turns
            .iter()
            .map(|t| (t.role.as_str(), t.text.as_str()))
            .collect();
        assert_eq!(found, expected, "{id}");
        session
    }
}

#[test]
fn codex_removes_injected_rules_before_selecting_sessions_and_keeps_real_text() {
    let home = Home::new();
    home.put(".codex/sessions/automation.jsonl", r##"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions\n\n<INSTRUCTIONS>\nOld rules\n</INSTRUCTIONS>"},{"type":"input_text","text":"<environment_context>cwd</environment_context>"}]}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":"done"}}
{"type":"response_item","payload":{"type":"function_call_output","role":"user","content":"not a request"}}
{"role":"user","content":"# AGENTS.md instructions for /work\n<INSTRUCTIONS>incomplete"}"##);
    assert!(home.read("codex").unwrap().is_empty());
    home.put(".codex/sessions/user.jsonl", r##"{"type":"event_msg","payload":{"type":"user_message","message":"genuine"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>cwd</environment_context>"},{"type":"input_text","text":"genuine"},{"type":"input_text","text":"<skill>injected</skill>"}]}}
{"role":"user","content":"# AGENTS.md instructions for /work\r\n\r\n<INSTRUCTIONS>injected</INSTRUCTIONS>\n<environment_context>cwd</environment_context>\n真正的问题"}
{"role":"user","content":"Please explain <INSTRUCTIONS> in AGENTS.md"}"##);
    home.check(
        "codex",
        &[
            ("user", "genuine"),
            ("user", "真正的问题"),
            ("user", "Please explain <INSTRUCTIONS> in AGENTS.md"),
        ],
    );
}

#[test]
fn pi_family_uses_the_last_branch_and_ignores_nested_workers() {
    let home = Home::new();
    for (id, dir) in [("pi", ".pi"), ("omp", ".omp"), ("stepcode", ".stepcode")] {
        let project = format!("{dir}/agent/sessions/project");
        home.put(&format!("{project}/session.jsonl"), r#"{"type":"session","id":"session","version":3}
{"type":"message","id":"a","parentId":null,"message":{"role":"user","content":"first"}}
{"type":"message","id":"b","parentId":"a","message":{"role":"user","content":"abandoned"}}
{"type":"message","id":"c","parentId":"a","message":{"role":"toolResult","content":"tool"}}
{"type":"message","id":"d","parentId":"c","message":{"role":"assistant","content":[{"type":"thinking","text":"private"},{"type":"text","text":"OK"}]}}
{"type":"message","id":"e","parentId":"d","message":{"role":"user","content":[{"type":"text","text":"last"},{"type":"tool_result","text":"ignored"}]}}"#);
        home.put(
            &format!("{project}/session/worker.jsonl"),
            r#"{"type":"message","message":{"role":"user","content":"worker"}}"#,
        );
        home.check(
            id,
            &[("user", "first"), ("assistant", "OK"), ("user", "last")],
        );
    }
}

#[test]
fn gemini_prefers_migrated_stream_replays_edits_and_supports_legacy_documents() {
    let home = Home::new();
    home.put(".gemini/tmp/hash/chats/session-a.json", r#"{
        "sessionId":"s",
        "messages":[{"type":"user","content":[{"text":"legacy"}]}, {"type":"info","content":"metadata"}]
    }"#);
    home.check("gemini", &[("user", "legacy")]);
    home.put(".gemini/tmp/hash/chats/session-a.jsonl",r#"{"sessionId":"s"}
{"id":"old","type":"user","content":"pre-checkpoint"}
{"$set":{"messages":[{"id":"a","type":"user","content":"<session_context>injected"},{"id":"b","type":"user","content":[{"text":"visible"},{"thought":true,"text":"hidden"}]}]}}
{"id":"c","type":"gemini","content":"draft"}
{"id":"c","type":"gemini","content":"final"}
{"id":"d","type":"user","content":"removed"}
{"id":"e","type":"gemini","content":"removed too"}
{"$rewindTo":"d"}
{"id":"f","type":"user","content":"/command"}
{"id":"g","type":"user","content":"last"}"#);
    home.check(
        "gemini",
        &[
            ("user", "visible"),
            ("assistant", "final"),
            ("user", "last"),
        ],
    );
}

#[test]
fn kimi_selects_committed_main_agent_turns_and_keeps_legacy_input_separate() {
    let home = Home::new();
    home.put(".kimi-code/sessions/work/s1/agents/main/wire.jsonl", r#"{"type":"context.append_message","message":{"role":"user","content":"duplicate"}}
{"type":"human.agent.message.appended","message":{"message":{"role":"user","content":[{"type":"text","text":"first"}]}}}
{"type":"agent.message.appended","message":{"message":{"role":"user","content":"undone"}}}
{"type":"agent.switched","branch":"fork","base":{"branch":"main","line":2}}
{"type":"llm.request","message":{"role":"user","content":"injected"}}
{"type":"agent.message.appended","message":{"message":{"role":"assistant","content":[{"type":"think","text":"hidden"},{"type":"text","text":"final"}]}}}"#);
    let session = home.check("kimi", &[("user", "first"), ("assistant", "final")]);
    assert_eq!(session.session_id, "s1");
    home.put(
        ".kimi-code/sessions/work/s1/agents/main/wire.jsonl",
        r#"{"type":"context.append_message","message":{"role":"user","content":"old wire"}}"#,
    );
    home.check("kimi", &[("user", "old wire")]);
    home.put(
        ".kimi/sessions/work/s2/context.jsonl",
        r#"{"role":"_system_prompt","content":"hidden"}
{"role":"user","content":[{"type":"text","text":"<system>CHECKPOINT 0</system>"}]}
{"role":"user","content":[{"type":"text","text":"old CLI"},{"type":"text","text":"<system-reminder>private</system-reminder>"}]}
{"role":"tool","content":"result"}"#,
    );
    assert_eq!(
        home.check("kimi-cli", &[("user", "old CLI")]).session_id,
        "s2"
    );
}

#[test]
fn copilot_excludes_subagents_and_scrubs_without_modifying_the_file() {
    let home = Home::new();
    let source = r#"{"type":"user.message","data":{"content":"token ghp_1234567890abcdefghij123456"}}
{"type":"user.message","data":{"parentToolCallId":"call","content":"private worker task"}}
{"type":"tool.execution_complete","data":{"role":"user","content":"fake prompt"}}
{"type":"assistant.message","data":{"content":"reply","toolRequests":[{"text":"tool"}]}}"#;
    home.put(".copilot/session-state/s1/events.jsonl", source);
    let session = home.read("copilot").unwrap().pop().unwrap();
    assert_eq!(session.session_id, "s1");
    assert_eq!(session.turns.len(), 2);
    assert!(!session.redactions.is_empty());
    assert!(!session.turns[0].text.contains("ghp_"));
    assert_eq!(session.turns[1].text, "reply");
    assert_eq!(fs::read_to_string(&session.source_path).unwrap(), source);
    home.cursors
        .upsert_precise(
            &session.source_path,
            "copilot",
            session.size_bytes,
            session.mtime_secs,
            session.subsec_nanos,
        )
        .unwrap();
    assert!(home.read("copilot").unwrap().is_empty());
}

#[test]
fn workbuddy_codebuddy_and_qoder_filter_injected_context_and_tools() {
    let home = Home::new();
    for id in ["workbuddy", "workbuddy-ai"] {
        home.put(&format!(".{id}/projects/a/s.jsonl"), r#"{"type":"message","role":"user","content":[{"type":"input_text","text":"<system>hidden</system> <user_query>visible</user_query> hidden"}]}
{"type":"message","role":"user","content":"injected only"}"#);
        home.check(id, &[("user", "visible")]);
    }
    home.put(
        ".codebuddy/projects/a/s.jsonl",
        r#"{"type":"message","role":"user","providerData":{"isMeta":true},"content":"injected"}
{"type":"message","role":"user","content":[{"type":"input_text","text":"visible"}]}
{"type":"function_call_result","role":"user","content":"tool"}"#,
    );
    home.check("codebuddy", &[("user", "visible")]);
    for id in ["qoder", "qoder-cn"] {
        home.put(
            &format!(".{id}/projects/a/s.jsonl"),
            r#"{"type":"user","message":{"role":"user","content":"visible"}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","text":"hidden"}]}}
{"type":"user","isMeta":true,"message":{"role":"user","content":"injected"}}"#,
        );
        home.check(id, &[("user", "visible")]);
    }
}

#[test]
fn grok_openclaw_and_hermes_only_take_conversation_text() {
    let home = Home::new();
    home.put(
        ".grok/archived_sessions/project/s1/chat_history.jsonl",
        r#"{"type":"user","content":"request"}
{"type":"reasoning","role":"user","content":"inner"}
{"type":"tool","content":"ignored"}"#,
    );
    assert_eq!(
        home.check("grokbuild", &[("user", "request")]).session_id,
        "s1"
    );
    home.put(
        ".openclaw/agents/main/sessions/s2.jsonl",
        r#"{"type":"message","message":{"role":"user","content":"request\n[message_id: xx]"}}
{"type":"custom","message":{"role":"user","content":"ignored"}}"#,
    );
    home.check("openclaw", &[("user", "request")]);
    let root = if cfg!(windows) {
        "AppData/Local/hermes"
    } else {
        ".hermes"
    };
    home.put(
        &format!("{root}/sessions/a.jsonl"),
        r#"{"type":"message","message":{"role":"user","content":"request"}}
{"role":"tool","content":"secret"}
{"role":"assistant","content":"response"}"#,
    );
    home.check("hermes", &[("user", "request"), ("assistant", "response")]);
}

#[test]
fn cline_reads_pretty_printed_lead_documents_without_task_metadata_or_files() {
    let home = Home::new();
    home.put(".cline/data/sessions/s1/s1.messages.json", r#"{
        "agent":"lead", "origin":{"mode":"user"},
        "system_prompt":"not dialogue",
        "messages":[
          {"role":"user","content":[{"type":"text","text":"visible"},{"type":"file","text":"private"}]},
          {"role":"user","metadata":{"kind":"auto_compaction"},"content":"hidden"},
          {"role":"user","metadata":{"userRunSpan":0},"content":"hidden"},
          {"role":"user","content":"[TASK RESUMPTION] hidden"}
        ]
    }"#);
    home.put(".cline/data/sessions/s1/worker.messages.json", r#"{"agent":"subagent","origin":{"mode":"user"},"messages":[{"role":"user","content":"worker"}]}"#);
    assert_eq!(home.check("cline", &[("user", "visible")]).session_id, "s1");
}

#[test]
fn qwen_filters_notifications_rejected_prompts_and_rewinds() {
    let home = Home::new();
    home.put(".qwen/projects/a/chats/s1.jsonl", r#"{"uuid":"a","type":"user","message":{"parts":[{"text":"expanded input"}]},"systemPayload":{"displayText":"visible"}}
{"uuid":"b","parentUuid":"a","type":"user","message":{"parts":[{"text":"old branch"}]}}
{"uuid":"c","parentUuid":"a","type":"system","subtype":"rewind"}
{"uuid":"d","parentUuid":"c","type":"user","subtype":"notification","message":{"parts":[{"text":"hidden"}]}}
{"uuid":"e","parentUuid":"d","type":"user","provenance":"mod_prompt","message":{"parts":[{"text":"hidden"}]}}
{"uuid":"f","parentUuid":"e","type":"user","promptId":"p","message":{"parts":[{"text":"rejected"}]}}
{"uuid":"g","parentUuid":"f","type":"system","subtype":"input_rejected","promptId":"p"}
{"uuid":"h","parentUuid":"g","type":"user","message":{"parts":[{"text":"last"},{"functionResponse":{"text":"hidden"}}]}}"#);
    home.check("qwen-code", &[("user", "visible"), ("user", "last")]);
}

#[test]
fn oversized_documents_and_incomplete_replay_logs_fail_closed() {
    let home = Home::new();
    home.put(
        ".gemini/tmp/hash/chats/session-x.json",
        &" ".repeat(8 * 1024 * 1024 + 1),
    );
    assert!(home
        .read("gemini")
        .unwrap_err()
        .to_string()
        .contains("exceeds 8 MiB"));
    home.put(".pi/agent/sessions/project/s.jsonl", "{\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"potentially undone\"}}\n{");
    assert!(home
        .read("pi")
        .unwrap_err()
        .to_string()
        .contains("malformed"));
    home.put(".pi/agent/sessions/project/s.jsonl", &"{}\n".repeat(65_537));
    assert!(home.read("pi").unwrap_err().to_string().contains("65536"));
}
