//! Check ownership using the projected argv. A matching server key alone is not proof.
//! Treat host-side reformatting of an unchanged entry as a no-op.
use crate::{surgical, types::McpConfigSpec, AdapterError, ConfigFormat, Result};
use serde_json::Value;
use std::path::Path;

pub(crate) fn entry(raw: &str, mcp: &McpConfigSpec) -> Result<Option<Value>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    if mcp.format == ConfigFormat::Yaml && mcp.key_path == crate::dsh::KEY {
        return crate::dsh::entry(raw);
    }
    if mcp.format == ConfigFormat::Toml && mcp.key_path == crate::vibe::KEY {
        return crate::vibe::entry(raw);
    }
    let keys = mcp.key_segments();
    if keys.is_empty() {
        return Err(AdapterError::InvalidConfig(
            "mcp".into(),
            "Missing server key".into(),
        ));
    }
    match mcp.format {
        ConfigFormat::Json => crate::json_config::entry(raw, mcp),
        ConfigFormat::Toml => {
            let root: toml::Value = toml::from_str(raw)?;
            Ok(keys
                .iter()
                .try_fold(&root, |v, k| v.get(k.as_str()))
                .map(serde_json::to_value)
                .transpose()?)
        }
        ConfigFormat::Yaml => {
            let root: serde_yaml::Value = serde_yaml::from_str(raw)?;
            Ok(keys
                .iter()
                .try_fold(&root, |v, k| v.get(k.as_str()))
                .map(serde_json::to_value)
                .transpose()?)
        }
    }
}

/// The caller has already verified ownership. An absent launcher removes
/// only the previously identified entry.
pub(crate) fn render(
    before: Option<&str>,
    spec: &McpConfigSpec,
    id: &str,
    launch: Option<(&str, &[String])>,
) -> Result<Option<String>> {
    let raw = before.unwrap_or_default();
    let keys = spec.key_segments();
    Ok(Some(match (spec.format, launch) {
        (ConfigFormat::Json, _) => crate::json_config::render(raw, spec, id, launch)?,
        (ConfigFormat::Toml, _) if spec.key_path == crate::vibe::KEY => {
            crate::vibe::render(raw, launch)?
        }
        (ConfigFormat::Toml, Some((cmd, args))) => {
            surgical::upsert_toml_mcp(before, &keys, cmd, args)?
        }
        (ConfigFormat::Toml, None) => surgical::remove_toml_mcp(raw, &keys)?.0,
        (ConfigFormat::Yaml, _) if spec.key_path == crate::dsh::KEY => {
            return crate::dsh::render(before, launch)
        }
        (ConfigFormat::Yaml, Some((cmd, args))) if id == "goose" => {
            surgical::upsert_goose_mcp(before, &keys, cmd, args)?
        }
        (ConfigFormat::Yaml, Some((cmd, args))) => {
            surgical::upsert_yaml_mcp(before, &keys, cmd, args, spec.include_transport_field)?
        }
        (ConfigFormat::Yaml, None) => surgical::remove_yaml_mcp(raw, &keys)?.0,
    }))
}

pub(crate) fn owned(
    server: &Value,
    args: &[String],
    executable: &str,
    previous: Option<&str>,
) -> bool {
    let (cmd, argv) = match server.get("command").unwrap_or(&server["cmd"]) {
        Value::String(cmd) => {
            let Some(argv) = server["args"].as_array() else {
                return false;
            };
            (cmd.as_str(), argv.as_slice())
        }
        Value::Array(command) => {
            let Some((Value::String(cmd), argv)) = command.split_first() else {
                return false;
            };
            (cmd.as_str(), argv)
        }
        _ => return false,
    };
    if cmd != executable
        && Some(cmd) != previous
        && !matches!(
            Path::new(cmd).file_stem().and_then(|s| s.to_str()),
            Some("pcontext" | "pcontext-desktop")
        )
    {
        return false;
    }
    argv.len() == args.len()
        && argv
            .iter()
            .zip(args)
            .enumerate()
            .all(|(index, (actual, expected))| {
                let Some(actual) = actual.as_str() else {
                    return false;
                };
                actual == expected
                    || (index == 1
                        && Path::new(actual).is_absolute()
                        && Path::new(actual).canonicalize().is_ok_and(|a| {
                            Path::new(expected).canonicalize().is_ok_and(|b| a == b)
                        }))
            })
}
