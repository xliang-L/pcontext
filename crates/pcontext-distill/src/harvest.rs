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

use crate::cursor::{CursorStore, MessageProgress};
use crate::error::{DistillError, Result};

mod transcripts;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTurn {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestedSession {
    #[serde(default)]
    pub project: Option<pcontext_core::ProjectScope>,
    #[serde(skip)]
    pub completed: Vec<Vec<String>>,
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
    let sessions = harvest_with_warnings(
        spec,
        home_dir,
        cursors,
        max_sessions,
        false,
        false,
        &mut warnings,
    )?;
    if sessions.is_empty() && !warnings.is_empty() {
        return Err(DistillError::Distill(warnings.join(" · ")));
    }
    Ok(sessions)
}

pub fn harvest_with_warnings(
    spec: &AdapterSpec,
    home_dir: &Path,
    cursors: &CursorStore,
    max_sessions: usize,
    rescan: bool,
    learn: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<HarvestedSession>> {
    let files = session_files(spec, home_dir, cursors, rescan, false, warnings)?;
    Ok(files
        .into_iter()
        .filter_map(|file| file.read(spec, learn, false, warnings))
        .take(max_sessions.max(1))
        .collect())
}

/// Snapshot file metadata once. Opening transcripts lazily keeps memory bounded
/// and prevents a rescan, preview or failed session from re-entering the queue.
pub(crate) struct SessionFile {
    path: PathBuf,
    size: u64,
    secs: i64,
    nanos: Option<u32>,
    pub progress: Option<MessageProgress>,
}

pub(crate) fn session_files(
    spec: &AdapterSpec,
    home_dir: &Path,
    cursors: &CursorStore,
    rescan: bool,
    backfill: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<SessionFile>> {
    let Some(harvest) = &spec.harvest else {
        return Ok(vec![]);
    };
    // Home is literal data, including when the user's directory name contains glob syntax.
    let home = PathBuf::from(glob::Pattern::escape(&home_dir.to_string_lossy()));
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for pattern in &harvest.globs {
        let pattern = expand_home(pattern, &home);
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
            // Resuming a legacy Gemini chat can leave the original JSON next to its
            // replacement. A rewind in the new stream must not revive the old turns.
            if (harvest.format == "gemini" || spec.id == "gemini")
                && path.extension().is_some_and(|ext| ext == "json")
                && path.with_extension("jsonl").exists()
            {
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
            let mut progress = None;
            if !rescan {
                if let Some(prev) = cursors.get(&path)?.filter(|prev| prev.harness == spec.id) {
                    // Older cursors only covered a recent tail. Revisit them once
                    // when the user chooses the whole history.
                    if prev.size_bytes == size
                        && prev.mtime_secs == secs
                        && (prev.subsec_nanos.is_none() || prev.subsec_nanos == nanos)
                        && prev.progress.as_ref().map_or(!backfill, |p| p.complete)
                    {
                        continue;
                    }
                    progress = prev.progress;
                }
            }
            files.push(SessionFile {
                path,
                size,
                secs,
                nanos,
                progress,
            });
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse((f.secs, f.nanos)));
    Ok(files)
}

impl SessionFile {
    pub fn read(
        &self,
        spec: &AdapterSpec,
        learn: bool,
        user_only: bool,
        warnings: &mut Vec<String>,
    ) -> Option<HarvestedSession> {
        let path = &self.path;
        if path.is_symlink() || !path.is_file() {
            warn(
                warnings,
                format!("Skipped changed path: {}", path.display()),
            );
            return None;
        }
        let dialect = match spec.harvest.as_ref()?.format.as_str() {
            "gemini" => "gemini",
            _ => &spec.id,
        };
        let mut project = None;
        let mut observations =
            (learn && dialect == "codex").then(crate::workflow::Completed::default);
        match read_turns(
            path,
            dialect,
            user_only,
            warnings,
            &mut project,
            &mut observations,
        ) {
            Ok((turns, redactions))
                if turns
                    .iter()
                    .any(|turn| dialect != "codex" || turn.role == "user")
                    || observations.as_ref().is_some_and(|x| !x.batches.is_empty()) =>
            {
                let session_id = transcripts::session_id(dialect, path).to_owned();
                Some(HarvestedSession {
                    project,
                    completed: observations.map(|o| o.batches).unwrap_or_default(),
                    harness: spec.id.clone(),
                    session_id,
                    source_path: path.clone(),
                    size_bytes: self.size,
                    mtime_secs: self.secs,
                    subsec_nanos: self.nanos,
                    turns,
                    redactions,
                })
            }
            Ok(_) => None,
            Err(err) => {
                warn(warnings, format!("Skipped {}: {err}", path.display()));
                None
            }
        }
    }
}

fn warn(warnings: &mut Vec<String>, message: String) {
    if warnings.len() < 20 {
        warnings.push(message);
    }
}

/// Direct JSONL streams retain recent turns. Documents and replay logs are bounded
/// separately so an oversized or damaged branch cannot expose an undone message.
fn read_turns(
    path: &Path,
    dialect: &str,
    user_only: bool,
    warnings: &mut Vec<String>,
    project: &mut Option<pcontext_core::ProjectScope>,
    observations: &mut Option<crate::workflow::Completed>,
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
    let mut project_paths = std::collections::BTreeSet::new();
    let mut turns = VecDeque::new();
    let mut redactions = Vec::new();
    let mut raw = Vec::new();
    let (mut trimmed, mut invalid, mut bytes) = (0usize, 0usize, 0usize);
    let mut append = |(role, text): transcripts::Turn| {
        if (user_only && role != "user") || text.trim().is_empty() {
            return;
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
    };
    if matches!(dialect, "gemini" | "cline") && path.extension().is_some_and(|e| e == "json") {
        reader.take(MAX_LINE + 1).read_to_end(&mut raw)?;
        if raw.len() as u64 > MAX_LINE {
            return Err(DistillError::Distill("JSON session exceeds 8 MiB".into()));
        }
        transcripts::document(dialect, &serde_json::from_slice(&raw)?, &mut append)?;
    } else {
        let mut parser = transcripts::Parser::new(dialect, path);
        let mut line = 0;
        loop {
            raw.clear();
            let n = reader
                .by_ref()
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut raw)?;
            if n == 0 {
                break;
            }
            line += 1;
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
            if let Some(obs) = observations {
                obs.push(&v);
            }
            let cwd = match (dialect, v["type"].as_str()) {
                ("claude-code", Some("user" | "assistant")) => v["cwd"].as_str(),
                ("codex", Some("session_meta" | "turn_context")) => v["payload"]["cwd"].as_str(),
                _ => None,
            };
            if let Some(cwd) = cwd.filter(|dir| !dir.is_empty()) {
                // Avoid resolving the same working directory on every turn.
                if project_paths.len() < 32 {
                    project_paths.insert(cwd.to_owned());
                }
            }
            if let Some(turn) = parser.push(&v, line, n)? {
                append(turn);
            }
        }
        // Only replay complete logs. A missing control record may have removed turns.
        if invalid > 0 && parser.requires_replay() {
            return Err(DistillError::Distill(format!(
                "{invalid} malformed or oversized records in replay log"
            )));
        }
        for turn in parser.finish() {
            append(turn);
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
    // A missing repository or multiple unrelated roots must never make a
    // project-specific instruction portable by accident.
    for cwd in &project_paths {
        let resolved = pcontext_core::ProjectScope::at(Path::new(cwd));
        if resolved.is_none()
            || project_paths.len() >= 32
            || (project.is_some() && *project != resolved)
        {
            *project = Some(pcontext_core::ProjectScope {
                id: pcontext_core::guidance::fingerprint(
                    format!("unresolved:{}", path.display()).as_bytes(),
                ),
                name: pcontext_core::guidance::UNASSIGNED.into(),
            });
            *observations = None;
            warn(warnings, "项目无法唯一确定，开发经验请手动指定目录 / Assign a project before using coding suggestions".into());
            break;
        }
        *project = resolved;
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
    match val? {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let parts = items.iter().filter_map(text_part).collect::<Vec<_>>();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn text_part(item: &Value) -> Option<&str> {
    if let Some(s) = item.as_str() {
        return Some(s);
    }
    // Tool results, reasoning and attachments may also carry a text field.
    if !matches!(
        item.get("type").and_then(Value::as_str),
        None | Some("text" | "input_text" | "output_text")
    ) || item["thought"] == true
        || item.get("functionResponse").is_some()
        || item.get("functionCall").is_some()
    {
        return None;
    }
    item.get("text")
        .or_else(|| item.get("input_text"))
        .or_else(|| item.get("output_text"))
        .and_then(Value::as_str)
}

fn merge_redaction(list: &mut Vec<RedactionRecord>, incoming: RedactionRecord) {
    if let Some(existing) = list.iter_mut().find(|r| r.kind == incoming.kind) {
        existing.count += incoming.count;
    } else {
        list.push(incoming);
    }
}
