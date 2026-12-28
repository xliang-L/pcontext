use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use pcontext_adapters::surgical::expand_home;
use pcontext_adapters::AdapterSpec;
use pcontext_vault::{scrub_secrets, RedactionRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cursor::CursorStore;
use crate::error::Result;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTurn {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestedSession {
    pub harness: String,
    pub session_id: String,
    pub source_path: PathBuf,
    pub size_bytes: u64,
    pub mtime_secs: i64,
    pub turns: Vec<SessionTurn>,
    pub redactions: Vec<RedactionRecord>,
}

/// Harvest updated session files for an adapter spec strictly read-only,
/// decompressing zstd streams natively and scrubbing secrets deterministically.
pub fn harvest_adapter_sessions(
    spec: &AdapterSpec,
    home_dir: &Path,
    cursors: &CursorStore,
    max_sessions: usize,
) -> Result<Vec<HarvestedSession>> {
    let Some(ref harvest) = spec.harvest else {
        return Ok(Vec::new());
    };

    let mut matched_files: Vec<(PathBuf, u64, i64)> = Vec::new();
    for raw_glob in &harvest.globs {
        let expanded = expand_home(raw_glob, home_dir);
        let pattern = expanded.display().to_string();
        for entry in glob::glob(&pattern)? {
            let Ok(path) = entry else { continue };
            if !path.is_file() {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let size = meta.len();
            if size == 0 {
                continue;
            }
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            if let Some(prev) = cursors.get(&path)? {
                if prev.size_bytes == size && prev.mtime_secs == mtime {
                    continue; // Already harvested and unchanged
                }
            }
            matched_files.push((path, size, mtime));
        }
    }

    // Most recently modified first
    matched_files.sort_by_key(|f| std::cmp::Reverse(f.2));
    matched_files.truncate(max_sessions.max(1));

    let mut sessions = Vec::new();
    for (path, size, mtime) in matched_files {
        let is_zstd = harvest.compression.eq_ignore_ascii_case("zstd") || has_zstd_magic(&path);
        let raw_lines = read_session_lines(&path, is_zstd)?;

        let mut turns = Vec::new();
        let mut all_redactions: Vec<RedactionRecord> = Vec::new();

        for line in raw_lines {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if let Some((role, text)) = extract_turn_from_json(&val) {
                if text.trim().is_empty() {
                    continue;
                }
                let scrubbed = scrub_secrets(&text);
                for r in scrubbed.redactions {
                    merge_redaction(&mut all_redactions, r);
                }
                turns.push(SessionTurn {
                    role,
                    text: scrubbed.scrubbed_text,
                });
            }
        }

        if turns.is_empty() {
            continue;
        }

        let session_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("session")
            .to_string();

        sessions.push(HarvestedSession {
            harness: spec.id.clone(),
            session_id,
            source_path: path,
            size_bytes: size,
            mtime_secs: mtime,
            turns,
            redactions: all_redactions,
        });
    }

    Ok(sessions)
}

fn has_zstd_magic(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == ZSTD_MAGIC
}

fn read_session_lines(path: &Path, is_zstd: bool) -> Result<Vec<String>> {
    let file = File::open(path)?;
    let mut lines = Vec::new();
    const MAX_LINES_PER_SESSION: usize = 4000;

    if is_zstd {
        let decoder = zstd::stream::read::Decoder::new(file)?;
        let reader = BufReader::new(decoder);
        for l in reader.lines().take(MAX_LINES_PER_SESSION).flatten() {
            lines.push(l);
        }
    } else {
        let reader = BufReader::new(file);
        for l in reader.lines().take(MAX_LINES_PER_SESSION).flatten() {
            lines.push(l);
        }
    }
    Ok(lines)
}

/// Normalize JSONL records across Claude Code, Codex, Antigravity, DeepSeek Harness (`dsh`),
/// and generic agent session formats into `(role, text)`.
fn extract_turn_from_json(val: &Value) -> Option<(String, String)> {
    // 1. Direct `{ "role": "user"|"assistant", "content": ... }` (Codex / OpenAI / DSH / generic)
    if let Some(role) = val.get("role").and_then(Value::as_str) {
        if matches!(role, "user" | "assistant" | "human") {
            if let Some(text) = extract_content_text(val.get("content").or_else(|| val.get("text")))
            {
                return Some((normalize_role(role), text));
            }
        }
    }

    // 2. Claude Code `{ "type": "user"|"assistant", "message": { "role": ..., "content": ... } }`
    if let Some(msg) = val.get("message").and_then(Value::as_object) {
        let role = msg
            .get("role")
            .and_then(Value::as_str)
            .or_else(|| val.get("type").and_then(Value::as_str))
            .unwrap_or("unknown");
        if matches!(role, "user" | "assistant" | "human") {
            if let Some(text) = extract_content_text(msg.get("content")) {
                return Some((normalize_role(role), text));
            }
        }
    }

    // 3. Codex / DSH event wrapper `{ "payload": { "role": ..., "content": ... } }` or `{ "data": ... }`
    for wrapper in ["payload", "data", "event"] {
        if let Some(inner) = val.get(wrapper) {
            if let Some(found) = extract_turn_from_json(inner) {
                return Some(found);
            }
        }
    }

    // 4. Antigravity transcript records `{ "kind"|"type": "user_input"|"model_output", "text": ... }`
    if let Some(kind) = val
        .get("type")
        .or_else(|| val.get("kind"))
        .and_then(Value::as_str)
    {
        let role = if kind.contains("user") || kind.contains("human") {
            Some("user")
        } else if kind.contains("assistant") || kind.contains("model") {
            Some("assistant")
        } else {
            None
        };
        if let Some(r) = role {
            if let Some(text) = extract_content_text(
                val.get("text")
                    .or_else(|| val.get("content"))
                    .or_else(|| val.get("prompt")),
            ) {
                return Some((r.to_string(), text));
            }
        }
    }

    None
}

fn normalize_role(role: &str) -> String {
    match role {
        "human" | "user" => "user".to_string(),
        _ => "assistant".to_string(),
    }
}

fn extract_content_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    match val {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let mut parts = Vec::new();
            for item in items {
                if let Some(s) = item.as_str() {
                    parts.push(s.to_string());
                } else if let Some(obj) = item.as_object() {
                    if let Some(text) = obj
                        .get("text")
                        .or_else(|| obj.get("input_text"))
                        .or_else(|| obj.get("output_text"))
                        .and_then(Value::as_str)
                    {
                        parts.push(text.to_string());
                    }
                }
            }
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

fn merge_redaction(list: &mut Vec<RedactionRecord>, incoming: RedactionRecord) {
    if let Some(existing) = list.iter_mut().find(|r| r.kind == incoming.kind) {
        existing.count += incoming.count;
    } else {
        list.push(incoming);
    }
}
