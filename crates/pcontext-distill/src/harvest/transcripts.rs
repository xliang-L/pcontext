//! Native transcript readers. Never recursively search unknown events for a user-like
//! object: tool output, hidden context and subagent prompts often look just like one.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;

use super::{extract_content_text, extract_turn_from_json, text_part};
use crate::error::{DistillError, Result};

pub(super) type Turn = (String, String);

pub(super) fn session_id<'a>(id: &str, path: &'a Path) -> &'a str {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("session");
    let depth = match (id, stem) {
        ("kimi", "wire") => 3, // <session>/agents/main/wire.jsonl
        ("copilot", "events") | ("grokbuild", "chat_history") | ("kimi-cli", "context") => 1,
        ("cline", _) => return stem.strip_suffix(".messages").unwrap_or(stem),
        _ => return stem,
    };
    path.ancestors()
        .nth(depth)
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .unwrap_or(stem)
}

fn turn(role: &str, content: &Value) -> Option<Turn> {
    if !matches!(role, "user" | "assistant") {
        return None;
    }
    let visible = |s: &str| {
        role != "user"
            || ![
                "<system>",
                "<system-reminder>",
                "<session_context>",
                "<hook_context>",
            ]
            .iter()
            .any(|tag| s.trim_start().starts_with(tag))
    };
    let text = match content {
        Value::String(s) if visible(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(text_part)
            .filter(|s| visible(s))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    if text.trim().is_empty() {
        return None;
    }
    Some((role.to_owned(), text))
}

fn message(v: &Value) -> Option<Turn> {
    turn(v["role"].as_str()?, &v["content"])
}

// Codex stores client-injected context as user-role input_text, sometimes alongside
// a real request. Strip only leading protocol blocks, never mentions in prose.
fn codex_input(mut text: &str) -> Option<&str> {
    loop {
        text = text.trim_start();
        if text.lines().next().is_some_and(|line| {
            line.trim_end() == "# AGENTS.md instructions"
                || line.starts_with("# AGENTS.md instructions for ")
        }) {
            text = text.split_once('\n')?.1.trim_start();
            if !text.starts_with("<INSTRUCTIONS>") {
                return None;
            }
        }
        let Some((_, end)) = [
            ("<INSTRUCTIONS>", "</INSTRUCTIONS>"),
            ("<environment_context>", "</environment_context>"),
            ("<user_instructions>", "</user_instructions>"),
            ("<turn_aborted>", "</turn_aborted>"),
            ("<skill>", "</skill>"),
            ("<system>", "</system>"),
            ("<developer_instructions>", "</developer_instructions>"),
            ("<system-reminder>", "</system-reminder>"),
            ("<hook_context>", "</hook_context>"),
            ("<session_context>", "</session_context>"),
            ("<subagent_notification>", "</subagent_notification>"),
        ]
        .into_iter()
        .find(|(start, _)| text.starts_with(start)) else {
            return (!text.is_empty() && !text.starts_with("<!-- pcontext:start")).then_some(text);
        };
        text = text.split_once(end)?.1;
    }
}

fn codex_message(v: &Value) -> Option<Turn> {
    // event_msg mirrors response_item. Do not recurse into tool results or
    // harvest the same prompt from both channels.
    let msg = match v["type"].as_str() {
        Some("response_item") => &v["payload"],
        None | Some("message") => v,
        _ => return None,
    };
    if !matches!(msg["type"].as_str(), None | Some("message")) {
        return None;
    }
    if msg["role"] != "user" && msg["role"] != "human" {
        return message(msg);
    }
    let content = msg.get("content").or_else(|| msg.get("text"))?;
    let text = match content {
        Value::String(s) => codex_input(s)?.to_owned(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(text_part)
            .filter_map(codex_input)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    (!text.is_empty()).then(|| ("user".into(), text))
}

fn linear(id: &str, v: &Value) -> Option<Turn> {
    let event = v["type"].as_str().unwrap_or_default();
    match id {
        "codex" => codex_message(v),
        "copilot" => {
            let data = &v["data"];
            if !data["parentToolCallId"].is_null() {
                return None;
            }
            let role = match event {
                "user.message" => "user",
                "assistant.message" => "assistant",
                _ => return None,
            };
            turn(role, &data["content"])
        }
        "grokbuild" => turn(event, &v["content"]),
        "hermes" => message(if event == "message" { &v["message"] } else { v }),
        "openclaw" if event == "message" => {
            let (role, mut text) = message(&v["message"])?;
            if role == "user" {
                if let Some((query, suffix)) = text.rsplit_once("\n[message_id:") {
                    if suffix.trim_end().ends_with(']') && !suffix.contains('\n') {
                        text.truncate(query.len());
                    }
                }
            }
            Some((role, text))
        }
        "openclaw" => None,
        "kimi" | "kimi-cli" => message(v),
        "codebuddy" | "workbuddy" | "workbuddy-ai" => {
            if event != "message" || v["providerData"]["isMeta"] == true {
                return None;
            }
            if v["role"] == "user" && id != "codebuddy" {
                let text = extract_content_text(v.get("content"))?;
                let query = text
                    .rsplit_once("<user_query>")?
                    .1
                    .split_once("</user_query>")?
                    .0;
                return Some(("user".to_owned(), query.trim().to_owned()));
            }
            message(v)
        }
        "qoder" | "qoder-cn" => {
            if !matches!(event, "user" | "assistant")
                || v["isMeta"] == true
                || v["isSidechain"] == true
            {
                return None;
            }
            message(&v["message"])
        }
        "cline" => {
            let meta = &v["metadata"];
            if !meta["kind"].is_null()
                || meta["userRunSpan"] == 0
                || meta["displayRole"]
                    .as_str()
                    .is_some_and(|r| !matches!(r, "user" | "assistant"))
            {
                return None;
            }
            let (role, text) = message(v)?;
            const MODE_NOTICE: &str =
                "The user approved switching to act mode. Continue with the approved plan now.";
            if role == "user"
                && (text.trim_start().starts_with("[TASK RESUMPTION]")
                    || text.trim() == MODE_NOTICE)
            {
                return None;
            }
            Some((role, text))
        }
        "gemini" => {
            let role = match event {
                "user" => "user",
                "gemini" => "assistant",
                _ => return None,
            };
            let (role, text) = turn(role, &v["content"])?;
            if role == "user" && text.trim_start().starts_with(['/', '?']) {
                return None;
            }
            Some((role, text))
        }
        _ => extract_turn_from_json(v),
    }
}

pub(super) fn document(id: &str, doc: &Value, append: impl FnMut(Turn)) -> Result<()> {
    if id == "cline" && (doc["agent"] != "lead" || doc["origin"]["mode"] != "user") {
        return Ok(());
    }
    let messages = doc["messages"]
        .as_array()
        .ok_or_else(|| DistillError::Distill("missing session messages".into()))?;
    messages
        .iter()
        .filter_map(|v| linear(id, v))
        .for_each(append);
    Ok(())
}

// Replay needs ordering metadata until EOF. Bound both allocations (many tiny events)
// and decoded text (a few enormous events). Never guess the active branch on overflow.
const MAX_EVENTS: usize = 65_536;
const MAX_BYTES: usize = 64 * 1024 * 1024;

enum Replay {
    Direct,
    Tree(Tree),
    Gemini(Gemini),
    Kimi(Kimi),
}

pub(super) struct Parser<'a> {
    id: &'a str,
    replay: Replay,
    bytes: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(id: &'a str, path: &Path) -> Self {
        let replay = match id {
            "pi" | "omp" | "stepcode" | "qwen" | "qwen-code" => Replay::Tree(Tree::default()),
            "gemini" => Replay::Gemini(Gemini::default()),
            "kimi" | "kimi-cli" if path.file_name().is_some_and(|n| n == "wire.jsonl") => {
                Replay::Kimi(Kimi::default())
            }
            _ => Replay::Direct,
        };
        Self {
            id,
            replay,
            bytes: 0,
        }
    }

    pub(super) fn requires_replay(&self) -> bool {
        !matches!(self.replay, Replay::Direct)
    }

    pub(super) fn push(&mut self, v: &Value, line: usize, n: usize) -> Result<Option<Turn>> {
        if self.requires_replay() {
            self.bytes += n;
            if self.bytes > MAX_BYTES || line > MAX_EVENTS {
                return Err(DistillError::Distill(
                    "session replay exceeds 64 MiB or 65536 records".into(),
                ));
            }
        }
        match &mut self.replay {
            Replay::Direct => return Ok(linear(self.id, v)),
            Replay::Tree(tree) => tree.push(v, matches!(self.id, "qwen" | "qwen-code")),
            Replay::Gemini(log) => log.push(v)?,
            Replay::Kimi(log) => log.push(v, line)?,
        }
        Ok(None)
    }

    pub(super) fn finish(self) -> Vec<Turn> {
        match self.replay {
            Replay::Direct => vec![],
            Replay::Tree(tree) => tree.active(),
            Replay::Gemini(log) => log.rows.into_iter().filter_map(|(_, t)| t).collect(),
            Replay::Kimi(log) => log.active(),
        }
    }
}

// Pi, Oh My Pi, Step Code and Qwen retain abandoned branches in the same file.
// Edges point strictly backwards by index, even if IDs are duplicated or cyclic.
#[derive(Default)]
struct Tree {
    ids: HashMap<String, usize>,
    entries: Vec<Node>,
    rejected: HashSet<String>,
}

struct Node {
    parent: Option<usize>,
    turn: Option<Turn>,
    prompt: Option<String>,
}

impl Tree {
    fn push(&mut self, v: &Value, qwen: bool) {
        let (key, parent_key) = if qwen {
            ("uuid", "parentUuid")
        } else {
            ("id", "parentId")
        };
        if !qwen && matches!(v["type"].as_str(), Some("title" | "session")) {
            return;
        }
        let parent = match v.get(parent_key) {
            None => self.entries.len().checked_sub(1), // older, linear streams
            Some(p) => p.as_str().and_then(|id| self.ids.get(id).copied()),
        };
        if let Some(id) = v[key].as_str() {
            self.ids.insert(id.to_owned(), self.entries.len());
        }
        let mut prompt = None;
        let turn = if qwen {
            prompt = v["promptId"].as_str().map(str::to_owned);
            if v["subtype"] == "input_rejected" {
                if let Some(id) = &prompt {
                    self.rejected.insert(id.clone());
                }
            }
            qwen_turn(v)
        } else if v["type"] == "message" {
            message(&v["message"])
        } else {
            None
        };
        self.entries.push(Node {
            parent,
            turn,
            prompt,
        });
    }

    fn active(mut self) -> Vec<Turn> {
        let mut at = self.entries.len().checked_sub(1);
        let mut turns = vec![];
        while let Some(i) = at {
            let node = &mut self.entries[i];
            at = node.parent;
            if node
                .prompt
                .as_ref()
                .is_some_and(|p| self.rejected.contains(p))
            {
                continue;
            }
            if let Some(turn) = node.turn.take() {
                turns.push(turn);
            }
        }
        turns.reverse();
        turns
    }
}

fn qwen_turn(v: &Value) -> Option<Turn> {
    let role = v["type"].as_str()?;
    if role == "user" {
        if !matches!(v["subtype"].as_str(), None | Some("mid_turn_user_message"))
            || !matches!(v["provenance"].as_str(), None | Some("real_user"))
        {
            return None;
        }
        // Prefer the visible prompt over the expanded API input (which may contain files).
        if let Some(text) = v.pointer("/systemPayload/displayText") {
            return turn(role, text);
        }
    }
    turn(role, &v["message"]["parts"])
}

#[derive(Default)]
struct Gemini {
    index: HashMap<String, usize>,
    rows: Vec<(String, Option<Turn>)>,
}

impl Gemini {
    fn push(&mut self, v: &Value) -> Result<()> {
        if let Some(id) = v["$rewindTo"].as_str() {
            let cut = self.index.get(id).copied().unwrap_or(0);
            for (key, _) in self.rows.drain(cut..) {
                self.index.remove(&key);
            }
        } else if let Some(rows) = v.pointer("/$set/messages").or_else(|| v.get("messages")) {
            self.index.clear();
            self.rows.clear();
            for row in rows
                .as_array()
                .ok_or_else(|| DistillError::Distill("invalid Gemini checkpoint".into()))?
            {
                self.upsert(row)?;
            }
        } else {
            self.upsert(v)?;
        }
        Ok(())
    }

    fn upsert(&mut self, row: &Value) -> Result<()> {
        let Some(id) = row["id"].as_str() else {
            return Ok(());
        };
        let turn = linear("gemini", row);
        if let Some(&n) = self.index.get(id) {
            self.rows[n].1 = turn;
        } else {
            if self.rows.len() >= MAX_EVENTS {
                return Err(DistillError::Distill(
                    "too many Gemini checkpoint records".into(),
                ));
            }
            self.index.insert(id.to_owned(), self.rows.len());
            self.rows.push((id.to_owned(), turn));
        }
        Ok(())
    }
}

// Kimi's base.line counts physical wire records. Prefer committed UI messages to
// the context stream, but only after resolving the last active branch.
#[derive(Default)]
struct Kimi {
    branches: HashMap<String, Branch>,
    current: String,
}

#[derive(Default)]
struct Branch {
    parent: Option<(String, usize)>,
    rows: Vec<(usize, bool, Option<Turn>)>,
}

impl Kimi {
    fn push(&mut self, v: &Value, line: usize) -> Result<()> {
        if self.current.is_empty() {
            self.current = "main".to_owned();
            self.branches
                .insert(self.current.clone(), Branch::default());
        }
        let (committed, msg) = match v["type"].as_str() {
            Some("agent.switched") => {
                let invalid = || DistillError::Distill("invalid Kimi branch".into());
                let name = v["branch"].as_str().ok_or_else(invalid)?;
                let base = v["base"]["branch"].as_str().ok_or_else(invalid)?;
                let cut = v["base"]["line"].as_u64().ok_or_else(invalid)?;
                if name.is_empty()
                    || self.branches.contains_key(name)
                    || !self.branches.contains_key(base)
                    || cut >= line as u64
                {
                    return Err(invalid());
                }
                self.current = name.to_owned();
                self.branches.insert(
                    self.current.clone(),
                    Branch {
                        parent: Some((base.to_owned(), cut as usize)),
                        ..Default::default()
                    },
                );
                return Ok(());
            }
            Some("agent.message.appended" | "human.agent.message.appended") => {
                (true, &v["message"]["message"])
            }
            Some("context.append_message") => (false, &v["message"]),
            _ => return Ok(()),
        };
        self.branches
            .get_mut(&self.current)
            .unwrap()
            .rows
            .push((line, committed, message(msg)));
        Ok(())
    }

    fn active(mut self) -> Vec<Turn> {
        let mut turns = vec![];
        let mut current = Some((self.current, usize::MAX));
        let mut has_committed = false;
        while let Some((name, cut)) = current {
            let Some(branch) = self.branches.remove(&name) else {
                break;
            };
            for (line, committed, turn) in branch.rows.into_iter().rev() {
                if line <= cut {
                    has_committed |= committed;
                    turns.push((committed, turn));
                }
            }
            current = branch.parent;
        }
        turns
            .into_iter()
            .rev()
            .filter(|(committed, _)| *committed == has_committed)
            .filter_map(|(_, turn)| turn)
            .collect()
    }
}
