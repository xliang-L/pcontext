//! Only edit the server property. Editor settings may also contain comments,
//! unrelated accounts, dotted setting names, and very large numeric literals.
use crate::{types::McpConfigSpec, AdapterError, Result};
use jsonc_parser::{
    cst::{CstInputValue as Input, CstObject, CstObjectProp, CstRootNode},
    ParseOptions,
};
use serde_json::Value;

fn invalid(message: impl Into<String>) -> AdapterError {
    AdapterError::InvalidConfig("MCP JSON".into(), message.into())
}

fn parse(raw: &str, spec: &McpConfigSpec) -> Result<CstRootNode> {
    let path = spec.path.replace('\\', "/");
    let json5 = path.ends_with("/openclaw.json");
    let comments = json5
        || path.ends_with(".jsonc")
        || path.ends_with("/User/mcp.json")
        || path.ends_with("/zed/settings.json")
        || path.ends_with("/Zed/settings.json")
        || path.ends_with("/amp/settings.json")
        || path.ends_with("/opencode/opencode.json")
        || path.ends_with("/.qoder/settings.json")
        || path.ends_with("/.qoder-cn/settings.json")
        || path.ends_with("/.codebuddy/.mcp.json")
        || path.ends_with("/.codebuddy/mcp.json")
        || path.ends_with("/.cursor/mcp.json");
    let options = ParseOptions {
        allow_comments: comments,
        allow_trailing_commas: comments,
        allow_loose_object_property_names: json5,
        allow_single_quoted_strings: json5,
        allow_hexadecimal_numbers: json5,
        allow_unary_plus_numbers: json5,
        allow_bare_decimal_point_numbers: json5,
        allow_extended_string_escapes: json5,
        allow_missing_commas: false,
        allow_non_finite_numbers: false,
    };
    // Avoid echoing potentially sensitive lines from host configuration.
    CstRootNode::parse(raw, &options).map_err(|e| {
        invalid(format!(
            "Could not parse {} at line {}, column {}",
            spec.path,
            e.line_display(),
            e.column_display()
        ))
    })
}

fn property(object: &CstObject, key: &str) -> Result<Option<CstObjectProp>> {
    let mut matches = object
        .properties()
        .into_iter()
        .filter(|p| p.decoded_name().as_deref() == Some(key));
    let found = matches.next();
    if matches.next().is_some() {
        return Err(invalid(format!("Duplicate key '{key}' in MCP path")));
    }
    Ok(found)
}

pub(crate) fn entry(raw: &str, spec: &McpConfigSpec) -> Result<Option<Value>> {
    let doc = parse(raw, spec)?;
    let keys = spec.key_segments();
    let (name, parents) = keys
        .split_last()
        .ok_or_else(|| invalid("Missing server key"))?;
    let Some(mut parent) = doc.object_value() else {
        if doc.value().is_none() {
            return Ok(None);
        }
        return Err(invalid("Expected an object at root"));
    };
    for key in parents {
        let Some(p) = property(&parent, key)? else {
            return Ok(None);
        };
        parent = p
            .object_value()
            .ok_or_else(|| invalid(format!("Expected object at '{key}'")))?;
    }
    Ok(property(&parent, name)?.map(|p| p.to_serde_value().unwrap_or(Value::Null)))
}

fn server(id: &str, command: &str, args: &[String], transport: bool) -> Vec<(String, Input)> {
    let args = args.iter().map(Input::from).collect::<Vec<_>>();
    let mut fields = vec![
        ("command".into(), command.into()),
        ("args".into(), Input::Array(args.clone())),
    ];
    match id {
        "opencode" | "kilo" | "codearts" => {
            fields = vec![
                ("type".into(), "local".into()),
                (
                    "command".into(),
                    Input::Array(std::iter::once(command.into()).chain(args).collect()),
                ),
                ("enabled".into(), true.into()),
            ];
        }
        "copilot" => {
            fields.push(("type".into(), "local".into()));
            fields.push(("tools".into(), Input::Array(vec!["*".into()])));
        }
        "vscode" | "vscode-insiders" | "droid" | "cortex" | "crush" | "codebuddy" | "workbuddy"
        | "workbuddy-ai" | "qoder" | "qoder-cn" | "mcode" | "zcode" => {
            fields.push(("type".into(), "stdio".into()));
            if id == "zcode" {
                fields.push(("enabled".into(), true.into()));
            }
        }
        _ if transport => fields.push(("transport".into(), "stdio".into())),
        _ => {}
    }
    fields
}

pub(crate) fn render(
    raw: &str,
    spec: &McpConfigSpec,
    id: &str,
    launch: Option<(&str, &[String])>,
) -> Result<String> {
    let doc = parse(raw, spec)?;
    let keys = spec.key_segments();
    let (name, parents) = keys
        .split_last()
        .ok_or_else(|| invalid("Missing server key"))?;
    let mut parent = doc
        .object_value_or_create()
        .ok_or_else(|| invalid("Expected an object at root"))?;
    for key in parents {
        parent = parent
            .object_value_or_create(key)
            .ok_or_else(|| invalid(format!("Expected object at '{key}'")))?;
    }
    let existing = property(&parent, name)?;
    if let Some((command, args)) = launch {
        let fields = server(id, command, args, spec.include_transport_field);
        if let Some(p) = existing {
            let object = p
                .object_value()
                .ok_or_else(|| invalid("Expected a server object"))?;
            for (field, value) in fields {
                // Keep host-managed settings, including narrower tool allowlists and disabled servers.
                if let Some(prev) = property(&object, &field)? {
                    if !matches!(field.as_str(), "tools" | "enabled") {
                        prev.set_value(value);
                    }
                } else {
                    object.append(&field, value);
                }
            }
        } else {
            parent.append(name, Input::Object(fields));
        }
    } else if let Some(p) = existing {
        p.remove();
    } else {
        return Ok(raw.to_owned());
    }
    let mut output = doc.to_string();
    if raw.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    if entry(&output, spec)?.is_some() != launch.is_some() {
        return Err(invalid("Failed to verify server after editing"));
    }
    Ok(output)
}
