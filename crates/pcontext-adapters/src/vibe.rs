//! Vibe stores stdio servers as named entries in a TOML array of tables.
use crate::{AdapterError, Result};
use toml_edit::{value, Array, ArrayOfTables, DocumentMut, Item, Table};

pub(crate) const KEY: &str = "mcp_servers[name=pcontext]";

fn invalid(why: &str) -> AdapterError {
    AdapterError::InvalidConfig("mistral-vibe".into(), why.into())
}

fn locate(doc: &DocumentMut) -> Result<Option<usize>> {
    let Some(items) = doc.get("mcp_servers") else {
        return Ok(None);
    };
    if items.as_array().is_some_and(Array::is_empty) {
        return Ok(None);
    }
    let servers = items
        .as_array_of_tables()
        .ok_or_else(|| invalid("Expected [[mcp_servers]] tables"))?;
    let mut found = servers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.get("name").and_then(Item::as_str) == Some("pcontext"));
    let index = found.next().map(|(idx, _)| idx);
    if found.next().is_some() {
        return Err(invalid("Duplicate pcontext server name"));
    }
    Ok(index)
}

pub(crate) fn entry(raw: &str) -> Result<Option<serde_json::Value>> {
    let Some(idx) = locate(&raw.parse()?)? else {
        return Ok(None);
    };
    let root: toml::Value = toml::from_str(raw)?;
    Ok(Some(serde_json::to_value(&root["mcp_servers"][idx])?))
}

pub(crate) fn render(raw: &str, launch: Option<(&str, &[String])>) -> Result<String> {
    let mut doc: DocumentMut = raw.parse()?;
    let idx = locate(&doc)?;
    if !doc.get("mcp_servers").is_some_and(Item::is_array_of_tables) {
        if launch.is_none() {
            return Ok(raw.into());
        }
        doc["mcp_servers"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let servers = doc["mcp_servers"]
        .as_array_of_tables_mut()
        .ok_or_else(|| invalid("Expected [[mcp_servers]]"))?;
    if let Some((command, args)) = launch {
        let server = if let Some(index) = idx {
            servers.get_mut(index).unwrap()
        } else {
            servers.push(Table::new());
            servers.get_mut(servers.len() - 1).unwrap()
        };
        server["name"] = value("pcontext");
        server["transport"] = value("stdio");
        server["command"] = value(command);
        server["args"] = value(args.iter().map(String::as_str).collect::<Array>());
    } else if let Some(index) = idx {
        servers.remove(index);
    }
    Ok(doc.to_string())
}
