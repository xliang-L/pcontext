//! DSH reads a Cordis patch *list*. Do not round-trip user rows through a
//! serializer: they may include comments, custom tags and !!js expressions.
use crate::{AdapterError, Result};
use serde_json::{json, Value};
use serde_yaml::Value as Yaml;

pub(crate) const KEY: &str = "insert.mcp-pcontext.config";
const START: &str = "# pcontext:dsh:start ";
const END: &str = "# pcontext:dsh:end";
const PLUGIN: &str = "@deepseek-ai/dsh-mcp-client";
const ID: &str = "mcp-pcontext";

fn invalid(msg: &str) -> AdapterError {
    AdapterError::InvalidConfig("dsh".into(), format!("cordis.patch.yml: {msg}"))
}

fn config(cmd: &str, args: &[String]) -> Value {
    json!({"serverName":"pcontext","transport":"stdio","command":cmd,"args":args})
}

fn layer(config: &Value) -> Value {
    json!([{"insert":[{"id":ID,"name":PLUGIN,"config":config}]}])
}

fn collision(value: &Yaml) -> bool {
    match value {
        Yaml::Sequence(items) => items.iter().any(collision),
        Yaml::Mapping(map) => {
            value.get("id").and_then(Yaml::as_str) == Some(ID)
                || value.get("serverName").and_then(Yaml::as_str) == Some("pcontext")
                || value
                    .get("servers")
                    .and_then(|m| m.get("pcontext"))
                    .is_some()
                || map.values().any(collision)
        }
        _ => false,
    }
}

struct Document {
    // Content before and after the managed range, exactly as the host wrote it.
    prefix: String,
    suffix: String,
    mode: &'static str,
    server: Option<Value>,
}

impl Document {
    fn parse(raw: &str) -> Result<Self> {
        let conflict = || {
            invalid("Existing pcontext server or modified overlay. Review before replacing. / 已存在同名服务或托管区被改写，已保留原文件。")
        };
        let yaml: Yaml = serde_yaml::from_str(raw)?;
        if let Some(map) = yaml.as_mapping() {
            // Only migrate the exact legacy shape. The registry checks command and
            // profile ownership before it asks for a replacement or a removal.
            let servers = &yaml["mcp"]["servers"];
            if map.len() != 1
                || yaml["mcp"].as_mapping().is_none_or(|m| m.len() != 1)
                || servers.as_mapping().is_none_or(|m| m.len() != 1)
                || servers.get("pcontext").is_none()
            {
                return Err(invalid("Expected a top-level YAML list. Back up and convert other entries first. / dsh 要求顶层列表，请先检查已有配置。"));
            }
            let old = serde_json::to_value(&servers["pcontext"])?;
            if old.as_object().is_none_or(|obj| {
                obj.keys()
                    .any(|k| !matches!(k.as_str(), "command" | "args" | "transport"))
            }) {
                return Err(conflict());
            }
            return Ok(Self {
                prefix: String::new(),
                suffix: "\n".into(),
                mode: "empty",
                server: Some(old),
            });
        }
        if !yaml.is_null() && !yaml.is_sequence() {
            return Err(invalid("Expected a top-level patch list"));
        }
        if raw.matches(START).count() != raw.matches(END).count() || raw.matches(START).count() > 1
        {
            return Err(conflict());
        }
        if let Some((prefix, tail)) = raw.split_once(START) {
            let (mode, tail) = tail.split_once('\n').ok_or_else(conflict)?;
            let mode = match mode.trim() {
                "empty" => "empty",
                "list" => "list",
                "new" => "new",
                _ => return Err(conflict()),
            };
            let (owned, suffix) = tail.split_once(END).ok_or_else(conflict)?;
            let value: Value = serde_yaml::from_str(owned)?;
            let server = &value[0]["insert"][0]["config"];
            if value != layer(server)
                || server["serverName"] != "pcontext"
                || server["transport"] != "stdio"
                || server.as_object().is_none_or(|obj| obj.len() != 4)
            {
                return Err(conflict());
            }
            let suffix = if mode == "empty" {
                suffix
            } else {
                suffix
                    .strip_prefix("\r\n")
                    .or_else(|| suffix.strip_prefix('\n'))
                    .unwrap_or(suffix)
            };
            let rest: Yaml = serde_yaml::from_str(&format!("{prefix}{suffix}"))?;
            if collision(&rest) || (!rest.is_null() && !rest.is_sequence()) {
                return Err(conflict());
            }
            return Ok(Self {
                prefix: prefix.into(),
                suffix: suffix.into(),
                mode,
                server: Some(server.clone()),
            });
        }
        if collision(&yaml) {
            return Err(conflict());
        }
        let mut offset = 0;
        for line in raw.split_inclusive('\n') {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
                offset += line.len();
                continue;
            }
            if trimmed.starts_with("[]") && yaml.as_sequence().is_some_and(Vec::is_empty) {
                let at = offset + line.find("[]").unwrap();
                return Ok(Self {
                    prefix: raw[..at].to_string(),
                    suffix: raw[at + 2..].to_string(),
                    mode: "empty",
                    server: None,
                });
            }
            if line.starts_with("- ") || trimmed == "-" {
                return Ok(Self {
                    prefix: raw[..offset].to_string(),
                    suffix: raw[offset..].to_string(),
                    mode: "list",
                    server: None,
                });
            }
            return Err(invalid("Use block-style YAML patch rows or an empty [] list. / 请使用分行的 YAML 列表或空列表 []。"));
        }
        Ok(Self {
            prefix: String::new(),
            suffix: raw.into(),
            mode: "list",
            server: None,
        })
    }
}

pub(crate) fn entry(raw: &str) -> Result<Option<Value>> {
    Ok(Document::parse(raw)?.server)
}

pub(crate) fn render(
    raw: Option<&str>,
    desired: Option<(&str, &[String])>,
) -> Result<Option<String>> {
    let mut doc = Document::parse(raw.unwrap_or_default())?;
    if raw.is_none() {
        doc.mode = "new";
    }
    let Document {
        prefix,
        suffix,
        mode,
        server,
    } = doc;
    let out = if let Some((cmd, args)) = desired {
        let patch = serde_yaml::to_string(&layer(&config(cmd, args)))?;
        let newline = if mode == "empty" { "" } else { "\n" };
        format!("{prefix}{START}{mode}\n{patch}{END}{newline}{suffix}")
    } else if server.is_none() {
        return Ok(raw.map(str::to_owned));
    } else {
        let rest = format!("{prefix}{suffix}");
        if mode == "new" && rest.is_empty() {
            return Ok(None);
        }
        if serde_yaml::from_str::<Yaml>(&rest)?.is_null() {
            if mode == "empty" {
                format!("{prefix}[]{suffix}")
            } else {
                format!("[]\n{rest}")
            }
        } else {
            rest
        }
    };
    if !serde_yaml::from_str::<Yaml>(&out)?.is_sequence() {
        return Err(invalid("Invalid composed overlay"));
    }
    Ok(Some(out))
}
