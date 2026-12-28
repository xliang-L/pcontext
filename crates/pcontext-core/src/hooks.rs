//! Shared CLI/desktop event boundary. Never grant permissions or modify tool inputs.
use crate::{
    guidance::fingerprint, learning::Journal, recall, PContextStore, ProjectScope, Result,
};
use serde_json::{json, Value};
use std::{io::Read, path::Path};

const MAX_INPUT: u64 = 1024 * 1024;
pub fn run(store: &PContextStore, host: &str) {
    if std::env::var_os("PCONTEXT_INTERNAL_DISTILL").is_some() {
        return;
    }
    let mut bytes = Vec::new();
    if std::io::stdin()
        .lock()
        .take(MAX_INPUT + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_INPUT
    {
        return;
    }
    let Ok(payload) = serde_json::from_slice(&bytes) else {
        return;
    };
    if let Ok(Some(reply)) = handle(store, host, &payload) {
        println!("{reply}")
    }
}

fn tool_query(payload: &Value) -> Option<String> {
    let args = &payload["tool_input"];
    match payload["tool_name"].as_str()? {
        "Bash" => Some(
            args["command"]
                .as_str()?
                .lines()
                .next()?
                .chars()
                .take(450)
                .collect(),
        ),
        "Edit" | "Write" | "NotebookEdit" => {
            let name = Path::new(args["file_path"].as_str()?)
                .file_name()?
                .to_str()?;
            let snippet = args["new_string"]
                .as_str()
                .or_else(|| args["content"].as_str())
                .unwrap_or("");
            Some(format!(
                "{name} {}",
                snippet.chars().take(240).collect::<String>()
            ))
        }
        "apply_patch" => Some(
            args["command"]
                .as_str()?
                .lines()
                .filter_map(|s| {
                    ["*** Add File: ", "*** Update File: ", "*** Delete File: "]
                        .iter()
                        .find_map(|prefix| Path::new(s.strip_prefix(prefix)?).file_name()?.to_str())
                })
                .take(5)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    }
}

/// Only allowlisted, literal task labels. No arbitrary arguments, env assignments,
/// shell expressions, URLs, project paths, output or credentials enter the journal.
pub fn safe_step(command: &str) -> Option<String> {
    let command = command.trim();
    if command.len() > 240
        || command.contains(['\n', '\r', '|', ';', '&', '>', '<', '\x60', '$', '\\'])
    {
        return None;
    }
    let parts: Vec<_> = command.split_whitespace().collect();
    let (action, tail) = match parts.as_slice() {
        ["npm" | "pnpm" | "yarn" | "bun", "run", action, tail @ ..] => (*action, tail),
        ["npm" | "pnpm" | "yarn" | "bun" | "cargo" | "make" | "go" | "swift" | "uv" | "docker"
        | "git", action, tail @ ..] => (*action, tail),
        ["pytest", tail @ ..] if tail.iter().all(|s| matches!(*s, "-q" | "-v" | "-x")) => {
            return Some("pytest".into())
        }
        _ => return None,
    };
    if !matches!(
        action,
        "test"
            | "test:unit"
            | "test:e2e"
            | "dev"
            | "dev:all"
            | "build"
            | "check"
            | "typecheck"
            | "lint"
            | "fmt"
            | "format"
            | "clippy"
            | "install"
            | "ci"
            | "verify"
            | "status"
            | "diff"
            | "bundle"
            | "package"
            | "preview"
            | "clean"
            | "generate"
            | "doc"
            | "vet"
            | "bench"
    ) || !tail.iter().all(|s| {
        matches!(
            *s,
            "--workspace"
                | "--all"
                | "--all-targets"
                | "--release"
                | "--locked"
                | "--offline"
                | "--all-features"
                | "--frozen-lockfile"
                | "--check"
                | "--run"
                | "--"
                | "--quiet"
                | "-q"
                | "./..."
                | "-D"
                | "warnings"
                | "--ignore-scripts"
                | "--no-audit"
                | "--no-fund"
        )
    }) {
        return None;
    }
    Some(parts.join(" "))
}

fn tool_success(host: &str, payload: &Value) -> Option<bool> {
    if payload["hook_event_name"] == "PostToolUseFailure" {
        return Some(false);
    }
    let response = &payload["tool_response"];
    if response["interrupted"] == true
        || response["is_error"] == true
        || payload["is_error"] == true
    {
        return Some(false);
    }
    for field in [
        &response["exit_code"],
        &response["exitCode"],
        &response["metadata"]["exit_code"],
        &payload["exit_code"],
    ] {
        if let Some(n) = field.as_i64() {
            return Some(n == 0);
        }
    }
    if let Some(ok) = response["success"].as_bool() {
        return Some(ok);
    }
    // Claude emits a separate failure event. Codex can send plain stdout even
    // for failed commands, so no success is inferred from arbitrary output.
    if host == "claude-code"
        && response["interrupted"] == false
        && response.get("stdout").is_some()
        && response.get("backgroundTaskId").is_none()
    {
        return Some(true);
    }
    None
}

pub fn handle(store: &PContextStore, host: &str, payload: &Value) -> Result<Option<Value>> {
    if !matches!(host, "codex" | "claude-code")
        || !store.is_initialized()
        || payload.get("agent_id").is_some_and(|x| !x.is_null())
        || payload["subagent_id"].is_string()
    {
        return Ok(None);
    }
    let Some(session) = payload["session_id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 512)
    else {
        return Ok(None);
    };
    let Some(event) = payload["hook_event_name"].as_str() else {
        return Ok(None);
    };
    let binding = store.get_binding(host)?;
    if !binding.enabled || binding.harness != host || !binding.recall {
        return Ok(None);
    }
    let cwd = payload["cwd"].as_str().map(Path::new);
    let project = cwd.and_then(ProjectScope::at);
    let scope = fingerprint(
        format!(
            "{}\0{}\0{}",
            host,
            session,
            project.as_ref().map_or("", |x| x.id.as_str())
        )
        .as_bytes(),
    );
    let learn = binding.learn_workflows
        && binding.harvest.enabled
        && binding.write_policy == crate::WritePolicy::Propose
        && resolve_coding(store, &binding);
    let query = match event {
        "SessionStart" if payload["source"] == "compact" => {
            Journal::open(store)?.reset_session(&scope)?;
            return Ok(None);
        }
        "UserPromptSubmit" => payload["prompt"].as_str().map(str::to_owned),
        "PreToolUse" => tool_query(payload),
        "PostToolUse" | "PostToolUseFailure"
            if learn && project.is_some() && payload["tool_name"] == "Bash" =>
        {
            if let (Some(cmd), Some(call), Some(ok)) = (
                payload["tool_input"]["command"]
                    .as_str()
                    .and_then(safe_step),
                payload["tool_use_id"].as_str().filter(|v| !v.is_empty()),
                tool_success(host, payload),
            ) {
                Journal::open(store)?.step(
                    host,
                    &scope,
                    call,
                    &format!("{} {cmd}", if ok { "ok" } else { "failed" }),
                )?;
            }
            return Ok(None);
        }
        "Stop" if learn => {
            if let Some(project) = project {
                Journal::open(store)?.finish(host, &scope, &project)?;
            }
            return Ok(None);
        }
        _ => None,
    };
    let Some(q) = query else { return Ok(None) };
    if q.starts_with("PCONTEXT_INTERNAL_DISTILL_V1") {
        return Ok(None);
    }
    let selected = recall::select(store, &binding, cwd, &q, Some(&scope))?;
    if selected.is_empty() {
        return Ok(None);
    }
    let text = format!(
        "{}{}",
        recall::HEADER,
        selected
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(Some(
        json!({"hookSpecificOutput":{"hookEventName":event,"additionalContext":text}}),
    ))
}

pub fn resolve_coding(store: &PContextStore, binding: &crate::HarnessBinding) -> bool {
    crate::resolve_scenes(store, &binding.scenes).is_ok_and(|ids| ids.iter().any(|x| x == "coding"))
}
