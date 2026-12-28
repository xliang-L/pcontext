use std::collections::HashSet;
use std::io::{BufRead, Write};

use chrono::Utc;
use pcontext_core::{
    resolve_scenes, slugify, CandidateStatus, ContextKind, HarnessBinding, InboxCandidate,
    PContextStore, Priority, SearchIndex, WritePolicy,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

const SERVER_NAME: &str = "pcontext-mcp";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Error)]
pub enum McpError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("core error: {0}")]
    Core(#[from] pcontext_core::CoreError),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, McpError>;

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

pub struct McpServer {
    store: PContextStore,
    binding: HarnessBinding,
    resolved_scenes: Vec<String>,
}

impl McpServer {
    pub fn new(store: PContextStore, binding_name: &str) -> Result<Self> {
        let binding = store.get_binding(binding_name)?;
        let resolved_scenes = resolve_scenes(&store, &binding.scenes)?;
        Ok(Self {
            store,
            binding,
            resolved_scenes,
        })
    }

    pub fn from_binding(store: PContextStore, binding: HarnessBinding) -> Result<Self> {
        let resolved_scenes = resolve_scenes(&store, &binding.scenes)?;
        Ok(Self {
            store,
            binding,
            resolved_scenes,
        })
    }

    /// Run newline-delimited JSON-RPC 2.0 MCP loop over any `BufRead` / `Write` pair.
    pub fn run_io<R: BufRead, W: Write>(&mut self, reader: R, mut writer: W) -> Result<()> {
        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
                Ok(r) => r,
                Err(err) => {
                    let resp = JsonRpcResponse {
                        jsonrpc: "2.0",
                        id: Value::Null,
                        result: None,
                        error: Some(JsonRpcError {
                            code: -32700,
                            message: format!("parse error: {err}"),
                        }),
                    };
                    writeln!(writer, "{}", serde_json::to_string(&resp)?)?;
                    writer.flush()?;
                    continue;
                }
            };

            // Notifications have no `id` and expect no reply.
            let Some(id) = req.id.clone() else {
                continue;
            };

            let resp = self.handle_request(id, &req.method, &req.params);
            writeln!(writer, "{}", serde_json::to_string(&resp)?)?;
            writer.flush()?;
        }
        Ok(())
    }

    fn handle_request(&mut self, id: Value, method: &str, params: &Value) -> JsonRpcResponse {
        match method {
            "initialize" => {
                let protocol = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);
                ok_response(
                    id,
                    json!({
                        "protocolVersion": protocol,
                        "capabilities": {
                            "tools": {}
                        },
                        "serverInfo": {
                            "name": SERVER_NAME,
                            "version": SERVER_VERSION
                        }
                    }),
                )
            }
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": self.tool_definitions() })),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.call_tool(name, &args) {
                    Ok(payload) => ok_response(
                        id,
                        json!({
                            "content": [
                                {
                                    "type": "text",
                                    "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
                                }
                            ]
                        }),
                    ),
                    Err(msg) => ok_response(
                        id,
                        json!({
                            "isError": true,
                            "content": [
                                {
                                    "type": "text",
                                    "text": msg
                                }
                            ]
                        }),
                    ),
                }
            }
            _ => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: format!("method not found: {method}"),
                }),
            },
        }
    }

    fn tool_definitions(&self) -> Vec<Value> {
        let mut tools = vec![
            json!({
                "name": "pcontext_scenes",
                "description": "List mounted scenes, write policy, and vault access policy for this harness binding.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "pcontext_search",
                "description": "Search personal memories and methodologies strictly within this harness's mounted scenes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Keywords to search for (leave empty to list recent active items)." },
                        "kind": { "type": "string", "enum": ["memory", "methodology"], "description": "Optional filter by context kind." },
                        "scenes": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional subset of mounted scenes to narrow search."
                        },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "default": 10 }
                    },
                    "required": ["query"]
                }
            }),
            json!({
                "name": "pcontext_skill_list",
                "description": "List available personal skills mounted for this harness's scenes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }),
            json!({
                "name": "pcontext_skill_load",
                "description": "Load the full SKILL.md instructions for a permitted skill in mounted scenes.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Skill name from pcontext_skill_list." }
                    },
                    "required": ["name"]
                }
            }),
        ];

        if self.binding.write_policy != WritePolicy::ReadOnly {
            tools.push(json!({
                "name": "pcontext_memory_propose",
                "description": "Propose a new long-term memory or personal methodology into the user's Review Inbox (requires human approval before entering canonical context).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["memory", "methodology"] },
                        "title": { "type": "string" },
                        "body": { "type": "string" },
                        "scenes": {
                            "type": "array",
                            "items": { "type": "string" }
                        },
                        "priority": { "type": "string", "enum": ["critical", "high", "normal", "low"], "default": "normal" }
                    },
                    "required": ["kind", "title", "body"]
                }
            }));
        }

        tools
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> std::result::Result<Value, String> {
        let allowed_set: HashSet<&str> = self.resolved_scenes.iter().map(String::as_str).collect();

        match name {
            "pcontext_scenes" => Ok(json!({
                "harness": self.binding.harness,
                "mounted_scenes": self.resolved_scenes,
                "write_policy": self.binding.write_policy,
                "vault_policy": self.binding.vault.policy.to_string(),
            })),
            "pcontext_search" => {
                let query = args
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .clamp(1, 50) as usize;
                let kind_filter = match args.get("kind").and_then(Value::as_str) {
                    Some("memory") => Some(ContextKind::Memory),
                    Some("methodology") => Some(ContextKind::Methodology),
                    Some(other) => return Err(format!("invalid kind '{other}'")),
                    None => None,
                };

                // Hard server-side scene enforcement: intersect requested scenes with mounted scenes
                let effective_scenes: Vec<String> =
                    match args.get("scenes").and_then(Value::as_array) {
                        Some(arr) if !arr.is_empty() => {
                            let requested: Vec<String> = arr
                                .iter()
                                .filter_map(Value::as_str)
                                .map(String::from)
                                .collect();
                            for sc in &requested {
                                if !allowed_set.contains(sc.as_str()) {
                                    return Err(format!(
                                        "scene '{sc}' is not mounted for binding '{}'",
                                        self.binding.harness
                                    ));
                                }
                            }
                            requested
                        }
                        _ => self.resolved_scenes.clone(),
                    };

                let mut index = SearchIndex::open_for_store(&self.store)
                    .map_err(|e| format!("failed to open index: {e}"))?;
                index
                    .rebuild(&self.store)
                    .map_err(|e| format!("failed to refresh index: {e}"))?;
                let hits = index
                    .search(query, &effective_scenes, kind_filter, limit)
                    .map_err(|e| format!("search error: {e}"))?;

                Ok(json!({
                    "scenes": effective_scenes,
                    "count": hits.len(),
                    "hits": hits
                }))
            }
            "pcontext_skill_list" => {
                let skills: Vec<Value> = self
                    .store
                    .list_skills()
                    .map_err(|e| format!("failed to list skills: {e}"))?
                    .into_iter()
                    .filter(|s| s.scenes.iter().any(|sc| allowed_set.contains(sc.as_str())))
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "description": s.description,
                            "scenes": s.scenes,
                        })
                    })
                    .collect();
                Ok(json!({ "skills": skills }))
            }
            "pcontext_skill_load" => {
                let skill_name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing required argument 'name'".to_string())?;
                let (meta, body) = self
                    .store
                    .load_skill_body(skill_name)
                    .map_err(|e| format!("{e}"))?;
                if !meta
                    .scenes
                    .iter()
                    .any(|sc| allowed_set.contains(sc.as_str()))
                {
                    return Err(format!(
                        "skill '{skill_name}' is outside mounted scenes for binding '{}'",
                        self.binding.harness
                    ));
                }
                Ok(json!({
                    "name": meta.name,
                    "scenes": meta.scenes,
                    "path": meta.skill_md_path,
                    "content": body
                }))
            }
            "pcontext_memory_propose" => {
                if self.binding.write_policy == WritePolicy::ReadOnly {
                    return Err("this binding is read-only".to_string());
                }
                let kind = match args.get("kind").and_then(Value::as_str) {
                    Some("memory") => ContextKind::Memory,
                    Some("methodology") => ContextKind::Methodology,
                    _ => return Err("kind must be 'memory' or 'methodology'".to_string()),
                };
                let title = args
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "missing required argument 'title'".to_string())?;
                let body = args
                    .get("body")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "missing required argument 'body'".to_string())?;
                let priority = match args.get("priority").and_then(Value::as_str) {
                    Some("critical") => Priority::Critical,
                    Some("high") => Priority::High,
                    Some("low") => Priority::Low,
                    _ => Priority::Normal,
                };
                let scenes: Vec<String> = args
                    .get("scenes")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .filter(|v: &Vec<String>| !v.is_empty())
                    .unwrap_or_else(|| self.binding.scenes.clone());

                let id = format!("prop-{}", slugify(title));
                let candidate = InboxCandidate {
                    id: id.clone(),
                    kind,
                    title: title.to_string(),
                    body: body.to_string(),
                    scenes: scenes.clone(),
                    priority,
                    proposed_by: self.binding.harness.clone(),
                    created_at: Utc::now(),
                    status: CandidateStatus::Pending,
                };
                self.store
                    .add_inbox_candidate(&candidate)
                    .map_err(|e| format!("failed to write inbox candidate: {e}"))?;

                Ok(json!({
                    "queued": true,
                    "candidate_id": id,
                    "scenes": scenes,
                    "message": "Queued in Review Inbox for human approval."
                }))
            }
            other => Err(format!("unknown tool: '{other}'")),
        }
    }
}

fn ok_response(id: Value, result: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use pcontext_core::{new_context_item, VaultAccess};
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn mcp_enforces_scene_isolation_and_inbox_proposal() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        store
            .save_context_item(&new_context_item(
                "coding-rule".into(),
                ContextKind::Methodology,
                "Always run cargo clippy".into(),
                vec!["coding".into()],
                Priority::High,
                "Run cargo clippy before pushing Rust crates.".into(),
            ))
            .unwrap();

        store
            .save_context_item(&new_context_item(
                "life-secret".into(),
                ContextKind::Memory,
                "Family dentist address".into(),
                vec!["life-admin".into()],
                Priority::Normal,
                "Dentist is near clippy avenue.".into(),
            ))
            .unwrap();

        store
            .create_skill("dev-skill", "Coding skill", &["coding".into()], "# Dev")
            .unwrap();
        store
            .create_skill("life-skill", "Life skill", &["life-admin".into()], "# Life")
            .unwrap();

        let binding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
        store.save_binding(&binding).unwrap();

        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"pcontext_search","arguments":{"query":"clippy"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"pcontext_skill_load","arguments":{"name":"life-skill"}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"pcontext_memory_propose","arguments":{"kind":"methodology","title":"Use toml_edit for config","body":"Preserve user comments in TOML."}}}),
        ]
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");

        let mut server = McpServer::new(store.clone(), "codex").unwrap();
        let mut output = Vec::new();
        server
            .run_io(Cursor::new(input.as_bytes()), &mut output)
            .unwrap();

        let lines: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();

        // 5 responses (notification produces none)
        assert_eq!(lines.len(), 5);

        // Search returns ONLY coding-rule, NEVER life-secret
        let search_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(search_text.contains("coding-rule"));
        assert!(!search_text.contains("life-secret"));

        // Loading out-of-scope life-skill MUST fail with isError: true
        assert_eq!(lines[3]["result"]["isError"], Value::Bool(true));

        // Proposing a memory queues it into Review Inbox without mutating canonical items
        assert_eq!(store.list_inbox(true).unwrap().len(), 1);
        assert_eq!(store.list_context_items(None).unwrap().len(), 2);
    }
}
