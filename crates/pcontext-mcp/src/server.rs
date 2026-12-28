use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::time::Duration;

use chrono::Utc;
use pcontext_core::{
    resolve_scenes, slugify, CandidateStatus, ContextKind, HarnessBinding, InboxCandidate,
    PContextStore, Priority, SearchIndex, VaultAccess, WritePolicy,
};
use reqwest::blocking::Client;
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
    daemon_base_url: String,
}

impl McpServer {
    pub fn new(store: PContextStore, binding_name: &str) -> Result<Self> {
        let binding = store.get_binding(binding_name)?;
        let daemon_base_url = resolve_daemon_url(&store);
        Self::from_binding_with_daemon(store, binding, daemon_base_url)
    }

    pub fn from_binding(store: PContextStore, binding: HarnessBinding) -> Result<Self> {
        let daemon_base_url = resolve_daemon_url(&store);
        Self::from_binding_with_daemon(store, binding, daemon_base_url)
    }

    pub fn from_binding_with_daemon(
        store: PContextStore,
        binding: HarnessBinding,
        daemon_base_url: String,
    ) -> Result<Self> {
        let resolved_scenes = resolve_scenes(&store, &binding.scenes)?;
        Ok(Self {
            store,
            binding,
            resolved_scenes,
            daemon_base_url,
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

            let Some(id) = req.id.clone() else {
                continue;
            };

            let resp = self.handle_request(id, &req.method, &req.params);
            writeln!(writer, "{}", serde_json::to_string(&resp)?)?;
            writer.flush()?;
        }
        Ok(())
    }

    /// Hot-reload the harness binding & resolved scenes from disk so live MCP sessions pick up
    /// scene or vault-policy updates made in the Web UI / CLI without restarting the harness.
    fn refresh_binding(&mut self) {
        if let Ok(latest) = self.store.get_binding(&self.binding.harness) {
            if let Ok(resolved) = resolve_scenes(&self.store, &latest.scenes) {
                self.binding = latest;
                self.resolved_scenes = resolved;
            }
        }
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
            "tools/list" => {
                self.refresh_binding();
                ok_response(id, json!({ "tools": self.tool_definitions() }))
            }
            "tools/call" => {
                self.refresh_binding();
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

        if self.binding.vault.policy != VaultAccess::Deny {
            tools.push(json!({
                "name": "pcontext_vault_list",
                "description": "List non-sensitive metadata (IDs, labels, field names, document filenames) of L0 Vault items allowed for this harness's scenes. Never returns secrets.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            }));
        }

        if self.binding.vault.policy == VaultAccess::AskEachTime {
            tools.push(json!({
                "name": "pcontext_vault_request",
                "description": "Request specific fields or an ephemeral decrypted document path from L0 Vault. Triggers a real-time Just-in-Time (JIT) human approval prompt in PContext Desktop/Web and logs an audit entry.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "item_id": { "type": "string", "description": "Vault item ID from pcontext_vault_list." },
                        "fields": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Specific field names needed (least privilege)."
                        },
                        "include_blob": { "type": "boolean", "default": false, "description": "If true, request a TTL-bounded ephemeral decrypted path for a binary asset (e.g. ID photo)." },
                        "reason": { "type": "string", "description": "Clear user-facing explanation of why this sensitive data is needed right now." }
                    },
                    "required": ["item_id", "reason"]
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
                "daemon_url": self.daemon_base_url,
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
                    .sync_if_stale(&self.store)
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
                    skill_name: None,
                    is_vault_hint: false,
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
            "pcontext_vault_list" => {
                if self.binding.vault.policy == VaultAccess::Deny {
                    return Err(format!(
                        "vault access is denied for binding '{}'",
                        self.binding.harness
                    ));
                }
                let url = format!(
                    "{}/api/vault/items?binding={}",
                    self.daemon_base_url.trim_end_matches('/'),
                    self.binding.harness
                );
                let client = Client::builder()
                    .timeout(Duration::from_secs(10))
                    .build()
                    .map_err(|e| format!("http client error: {e}"))?;
                let resp = client.get(&url).send().map_err(|e| {
                    format!(
                        "cannot reach PContext daemon at {} ({e}); start `pcontext daemon` or open PContext Desktop",
                        self.daemon_base_url
                    )
                })?;
                let status = resp.status();
                let payload: Value = resp
                    .json()
                    .map_err(|e| format!("invalid daemon response: {e}"))?;
                if !status.is_success() {
                    return Err(payload["error"]
                        .as_str()
                        .unwrap_or("daemon rejected vault_list")
                        .to_string());
                }
                Ok(payload)
            }
            "pcontext_vault_request" => {
                if self.binding.vault.policy != VaultAccess::AskEachTime {
                    return Err(format!(
                        "vault_request requires policy 'ask-each-time'; binding '{}' has '{}'",
                        self.binding.harness, self.binding.vault.policy
                    ));
                }
                let item_id = args
                    .get("item_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "missing required argument 'item_id'".to_string())?;
                let reason = args
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "missing required argument 'reason'".to_string())?;
                let fields: Vec<String> = args
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                let include_blob = args
                    .get("include_blob")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);

                let url = format!(
                    "{}/api/approvals/request",
                    self.daemon_base_url.trim_end_matches('/')
                );
                let client = Client::builder()
                    .timeout(Duration::from_secs(75))
                    .build()
                    .map_err(|e| format!("http client error: {e}"))?;
                let resp = client
                    .post(&url)
                    .json(&json!({
                        "harness": self.binding.harness,
                        "item_id": item_id,
                        "fields": fields,
                        "include_blob": include_blob,
                        "reason": reason,
                        "timeout_seconds": 60
                    }))
                    .send()
                    .map_err(|e| {
                        format!(
                            "cannot reach PContext daemon at {} for JIT approval ({e}); start `pcontext daemon` or open PContext Desktop",
                            self.daemon_base_url
                        )
                    })?;
                let status = resp.status();
                let payload: Value = resp
                    .json()
                    .map_err(|e| format!("invalid daemon response: {e}"))?;
                if !status.is_success() {
                    return Err(payload["error"]
                        .as_str()
                        .unwrap_or("vault approval failed")
                        .to_string());
                }
                Ok(payload)
            }
            other => Err(format!("unknown tool: '{other}'")),
        }
    }
}

fn resolve_daemon_url(store: &PContextStore) -> String {
    if let Ok(url) = std::env::var("PCONTEXT_DAEMON_URL") {
        if !url.trim().is_empty() {
            return url;
        }
    }
    if let Ok(cfg) = store.load_config() {
        return format!("http://{}:{}", cfg.daemon_host, cfg.daemon_port);
    }
    "http://127.0.0.1:4720".to_string()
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
    fn mcp_enforces_scene_isolation_vault_policy_and_inbox_proposal() {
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
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"pcontext_vault_request","arguments":{"item_id":"cn-id","reason":"steal"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"pcontext_memory_propose","arguments":{"kind":"methodology","title":"Use toml_edit for config","body":"Preserve user comments in TOML."}}}),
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

        assert_eq!(lines.len(), 6);

        // tools/list MUST NOT advertise vault tools when vault == deny
        let listed_tools = lines[1]["result"]["tools"].as_array().unwrap();
        assert!(!listed_tools
            .iter()
            .any(|t| t["name"].as_str().unwrap_or("").contains("vault")));

        // Search returns ONLY coding-rule, NEVER life-secret
        let search_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(search_text.contains("coding-rule"));
        assert!(!search_text.contains("life-secret"));

        // Loading out-of-scope life-skill MUST fail
        assert_eq!(lines[3]["result"]["isError"], Value::Bool(true));

        // Direct call to pcontext_vault_request MUST fail when vault == deny
        assert_eq!(lines[4]["result"]["isError"], Value::Bool(true));

        // Proposing a memory queues it into Review Inbox without mutating canonical items
        assert_eq!(store.list_inbox(true).unwrap().len(), 1);
        assert_eq!(store.list_context_items(None).unwrap().len(), 2);

        // Hot-reload test: update binding on disk to include `life-admin` + `metadata-only`
        // without recreating McpServer -> next tools/list and search immediately reflect new scope!
        let upgraded = HarnessBinding::new(
            "codex",
            vec!["coding".into(), "life-admin".into()],
            VaultAccess::MetadataOnly,
        );
        store.save_binding(&upgraded).unwrap();
        let hot_input = [
            json!({"jsonrpc":"2.0","id":7,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"pcontext_search","arguments":{"query":"dentist"}}}),
        ]
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let mut hot_out = Vec::new();
        server
            .run_io(Cursor::new(hot_input.as_bytes()), &mut hot_out)
            .unwrap();
        let hot_lines: Vec<Value> = String::from_utf8(hot_out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let upgraded_tools = hot_lines[0]["result"]["tools"].as_array().unwrap();
        assert!(upgraded_tools
            .iter()
            .any(|t| t["name"].as_str() == Some("pcontext_vault_list")));
        let hot_search = hot_lines[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(hot_search.contains("life-secret"));
    }
}
