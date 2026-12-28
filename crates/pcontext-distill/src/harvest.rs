use std::collections::{HashSet, VecDeque};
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
    #[serde(default)]
    pub subsec_nanos: Option<u32>,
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
    let mut warnings = Vec::new();
    let sessions =
        harvest_with_warnings(spec, home_dir, cursors, max_sessions, false, &mut warnings)?;
    if sessions.is_empty() && !warnings.is_empty() {
        return Err(crate::error::DistillError::Distill(warnings.join(" · ")));
    }
    Ok(sessions)
}

pub(crate) fn harvest_with_warnings(
    spec: &AdapterSpec,
    home_dir: &Path,
    cursors: &CursorStore,
    max_sessions: usize,
    rescan: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<HarvestedSession>> {
    let Some(harvest) = &spec.harvest else {
        return Ok(vec![]);
    };
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for pattern in &harvest.globs {
        let pattern = expand_home(pattern, home_dir);
        for item in glob::glob(&pattern.to_string_lossy())? {
            let path = match item {
                Ok(path) => path,
                Err(err) => {
                    warn(warnings, format!("{}: {err}", spec.id));
                    continue;
                }
            };
            if path.is_symlink() || !path.is_file() || !seen.insert(path.clone()) {
                continue;
            }
            let meta = match fs::metadata(&path) {
                Ok(meta) => meta,
                Err(err) => {
                    warn(warnings, format!("{}: {err}", path.display()));
                    continue;
                }
            };
            let size = meta.len();
            if size == 0 {
                continue;
            }
            let stamp = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            let secs = stamp.map(|t| t.as_secs() as i64).unwrap_or_default();
            let nanos = stamp.map(|t| t.subsec_nanos());
            if !rescan
                && cursors.get(&path)?.is_some_and(|prev| {
                    prev.size_bytes == size
                        && prev.mtime_secs == secs
                        && (prev.subsec_nanos.is_none() || prev.subsec_nanos == nanos)
                })
            {
                continue;
            }
            files.push((path, size, secs, nanos));
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse((f.2, f.3)));
    let mut sessions = Vec::new();
    for (path, size, secs, nanos) in files {
        if sessions.len() >= max_sessions.max(1) {
            break;
        }
        match read_turns(&path, warnings) {
            Ok((turns, redactions)) if !turns.is_empty() => {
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
                    mtime_secs: secs,
                    subsec_nanos: nanos,
                    turns,
                    redactions,
                });
            }
            Ok(_) => {}
            Err(err) => warn(warnings, format!("Skipped {}: {err}", path.display())),
        }
    }
    Ok(sessions)
}

fn warn(warnings: &mut Vec<String>, message: String) {
    if warnings.len() < 20 {
        warnings.push(message);
    }
}

/// Stream the whole file. Tool events do not consume the available dialogue window.
/// If very large conversations exceed the memory budget, keep the newest turns.
fn read_turns(
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<(Vec<SessionTurn>, Vec<RedactionRecord>)> {
    const MAX_LINE: u64 = 8 * 1024 * 1024;
    const MAX_TEXT: usize = 4 * 1024 * 1024;
    const MAX_TURNS: usize = 16_384;
    let mut input = BufReader::new(File::open(path)?);
    let stream: Box<dyn Read> = if input.fill_buf()?.starts_with(&ZSTD_MAGIC) {
        Box::new(zstd::stream::read::Decoder::with_buffer(input)?)
    } else {
        Box::new(input)
    };
    let mut reader = BufReader::new(stream);
    let mut turns = VecDeque::new();
    let mut redactions = Vec::new();
    let mut raw = Vec::new();
    let (mut trimmed, mut invalid, mut bytes) = (0usize, 0usize, 0usize);
    loop {
        raw.clear();
        let n = reader
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut raw)?;
        if n == 0 {
            break;
        }
        if n as u64 > MAX_LINE {
            if !raw.ends_with(b"\n") {
                reader.skip_until(b'\n')?;
            }
            invalid += 1;
            continue;
        }
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
            invalid += 1;
            continue;
        };
        let Some((role, text)) = extract_turn_from_json(&v) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let scrubbed = scrub_secrets(&text);
        for item in scrubbed.redactions {
            merge_redaction(&mut redactions, item);
        }
        let text = scrubbed.scrubbed_text;
        bytes += text.len();
        turns.push_back(SessionTurn { role, text });
        while turns.len() > MAX_TURNS || (turns.len() > 1 && bytes > MAX_TEXT) {
            bytes -= turns.pop_front().unwrap().text.len();
            trimmed += 1;
        }
    }
    if invalid > 0 {
        warn(
            warnings,
            format!(
                "{}: {invalid} malformed or oversized records skipped",
                path.display()
            ),
        );
    }
    if trimmed > 0 {
        warn(
            warnings,
            format!(
                "{}: retained recent messages, omitted {trimmed} early turns",
                path.display()
            ),
        );
    }
    Ok((turns.into(), redactions))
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
