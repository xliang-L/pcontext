//! Reversible changes to the two user-level hook files. Match an exact command
//! for this executable AND this library. Keep other handlers/settings untouched.
use crate::{AdapterError, Result};
use jsonc_parser::{
    cst::{CstInputValue as Input, CstObject, CstRootNode},
    ParseOptions,
};
use pcontext_core::{HarnessBinding, PContextStore};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn path(home: &Path, id: &str) -> Option<PathBuf> {
    match id {
        "codex" => Some(home.join(".codex/hooks.json")),
        "claude-code" => Some(home.join(".claude/settings.json")),
        _ => None,
    }
}

fn invalid(msg: &str) -> AdapterError {
    AdapterError::InvalidConfig("hooks".into(), msg.into())
}

fn quote(s: &str) -> Result<String> {
    if !Path::new(s).is_absolute() || s.chars().any(char::is_control) {
        return Err(invalid(
            "Use absolute paths without control characters for hooks",
        ));
    }
    #[cfg(not(windows))]
    {
        Ok(format!("'{}'", s.replace('\'', "'\\''")))
    }
    #[cfg(windows)]
    {
        if s.contains(['"', '%', '!', '$', '\x60', '^', '&', '|', '<', '>']) {
            return Err(invalid("Unsupported shell characters in hook path"));
        }
        Ok(format!("\"{s}\""))
    }
}

fn command(bin: &str, store: &PContextStore, host: &str) -> Result<String> {
    Ok(format!(
        "{} --home {} hook --binding {host}",
        quote(bin)?,
        quote(
            store
                .root()
                .to_str()
                .ok_or_else(|| invalid("Non-UTF8 profile path"))?
        )?
    ))
}

fn unique(obj: &CstObject, key: &str) -> Result<()> {
    if obj
        .properties()
        .into_iter()
        .filter(|p| p.decoded_name().as_deref() == Some(key))
        .count()
        > 1
    {
        return Err(invalid("Duplicate key in hook settings"));
    }
    Ok(())
}
fn inputs(matcher: &str, cmd: &str) -> Input {
    let handler = Input::Object(vec![
        ("type".into(), "command".into()),
        ("command".into(), cmd.into()),
        ("timeout".into(), 4.into()),
    ]);
    let mut parts = vec![("hooks".into(), Input::Array(vec![handler]))];
    if !matcher.is_empty() {
        parts.push(("matcher".into(), matcher.into()))
    }
    Input::Object(parts)
}

/// Record only the container names. Settings values and other handlers
/// never become part of the PContext binding.
pub fn empty_containers(before: Option<&str>) -> Vec<String> {
    let Some(root) = before.and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
        return Vec::new();
    };
    let Some(hooks) = root.get("hooks").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut empty = vec!["hooks".to_owned()];
    for name in [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "Stop",
    ] {
        if hooks
            .get(name)
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            empty.push(name.into());
        }
    }
    empty
}

pub fn render(
    before: Option<&str>,
    store: &PContextStore,
    bin: &str,
    host: &str,
    old: Option<&HarnessBinding>,
    next: Option<&HarnessBinding>,
) -> Result<Option<String>> {
    let enabled = next.is_some_and(|b| b.recall);
    let learn = next.is_some_and(|b| b.learn_workflows);
    if !enabled && before.is_none() {
        return Ok(None);
    }
    let new_cmd = command(bin, store, host)?;
    let old_cmd = old
        .filter(|b| b.recall)
        .and_then(|x| x.last_projected_command.as_deref())
        .map(|cmd| command(cmd, store, host))
        .transpose()?;
    let raw = before.unwrap_or("{}");
    let options = ParseOptions {
        allow_comments: false,
        allow_trailing_commas: false,
        allow_missing_commas: false,
        allow_loose_object_property_names: false,
        ..Default::default()
    };
    let doc = CstRootNode::parse(raw, &options).map_err(|_| {
        invalid("Invalid hook JSON. Original file preserved. / 事件配置 JSON 无效，原文件已保留。")
    })?;
    let obj = doc
        .object_value_or_create()
        .ok_or_else(|| invalid("Expected a settings object"))?;
    unique(&obj, "hooks")?;
    if !enabled && obj.get("hooks").is_none() {
        return Ok(before.map(str::to_owned));
    }
    let hooks = obj
        .object_value_or_create("hooks")
        .ok_or_else(|| invalid("Invalid hooks object"))?;
    let keep_empty = |name: &str| old.is_some_and(|b| b.hooks_empty.iter().any(|key| key == name));
    let mut changed = false;
    for (name, matcher, wanted) in [
        ("SessionStart", "compact", enabled),
        ("UserPromptSubmit", "", enabled),
        (
            "PreToolUse",
            if host == "codex" {
                "Bash|apply_patch"
            } else {
                "Edit|Write|NotebookEdit|Bash"
            },
            enabled,
        ),
        ("PostToolUse", "Bash", learn),
        ("PostToolUseFailure", "Bash", learn && host == "claude-code"),
        ("Stop", "", learn),
    ] {
        unique(&hooks, name)?;
        let existed = hooks.get(name).is_some();
        if !existed && !wanted {
            continue;
        }
        let groups = hooks
            .array_value_or_create(name)
            .ok_or_else(|| invalid("Expected an array of hook groups"))?;
        let mut found = false;
        let mut removed = false;
        for node in groups.elements() {
            let group = node.to_serde_value().unwrap_or(Value::Null);
            let Some(handlers) = group["hooks"].as_array() else {
                continue;
            };
            for handler in handlers {
                let Some(cmd) = handler["command"].as_str() else {
                    continue;
                };
                if cmd != new_cmd && old_cmd.as_deref() != Some(cmd) {
                    if wanted
                        && cmd.ends_with(&format!(" hook --binding {host}"))
                        && cmd.contains(" --home ")
                    {
                        return Err(invalid("Another PContext profile owns this hook / 另一资料库已接管此工具的事件"));
                    }
                    continue;
                }
                let mut expected = json!({"hooks":[{"type":"command","command":cmd,"timeout":4}]});
                if !matcher.is_empty() {
                    expected["matcher"] = json!(matcher);
                }
                if group != expected {
                    return Err(invalid("A managed hook was edited. Keep or remove it manually before retrying. / 托管事件已被手动修改，保留原配置。"));
                }
                if wanted && !found && cmd == new_cmd {
                    found = true
                } else {
                    node.clone().remove();
                    changed = true;
                    removed = true
                }
            }
        }
        if wanted && !found {
            groups.append(inputs(matcher, &new_cmd));
            changed = true;
        } else if removed && groups.elements().is_empty() && !keep_empty(name) {
            if let Some(prop) = hooks.get(name) {
                prop.remove();
            }
        }
    }
    if !changed {
        return Ok(before.map(str::to_owned));
    }
    if hooks.properties().is_empty() && !keep_empty("hooks") {
        if let Some(p) = obj.get("hooks") {
            p.remove();
        }
    }
    if obj.properties().is_empty() && old.is_some_and(|b| b.hooks_created) {
        return Ok(None);
    }
    let text = doc.to_string();
    serde_json::from_str::<Value>(&text)
        .map_err(|_| invalid("Could not validate updated hook file"))?;
    Ok(Some(text))
}
