//! Check ownership using the projected argv. A matching server key alone is not proof.
//! Treat host-side reformatting of an unchanged entry as a no-op.
use crate::{types::McpConfigSpec, AdapterError, ConfigFormat, Result};
use serde_json::Value;
use std::path::Path;

pub(crate) fn entry(raw: &str, mcp: &McpConfigSpec) -> Result<Option<Value>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    if mcp.format == ConfigFormat::Yaml && mcp.key_path == crate::dsh::KEY {
        return crate::dsh::entry(raw);
    }
    let keys = mcp.key_segments();
    if keys.is_empty() {
        return Err(AdapterError::InvalidConfig(
            "mcp".into(),
            "Missing server key".into(),
        ));
    }
    match mcp.format {
        ConfigFormat::Json => {
            let root: Value = serde_json::from_str(raw)?;
            Ok(keys.iter().try_fold(&root, |v, k| v.get(k)).cloned())
        }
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

pub(crate) fn owned(
    server: &Value,
    args: &[String],
    executable: &str,
    previous: Option<&str>,
) -> bool {
    let (cmd, argv) = match &server["command"] {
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
