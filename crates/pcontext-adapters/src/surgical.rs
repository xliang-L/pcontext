use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use pcontext_core::SkillMeta;
use serde_json::{Map as JsonMap, Value as JsonValue};
use serde_yaml::{Mapping as YamlMap, Value as YamlValue};
use toml_edit::{Array, DocumentMut, Item, Table};

use crate::error::{AdapterError, Result};

const FENCE_START_PREFIX: &str = "<!-- pcontext:start";
const FENCE_END: &str = "<!-- pcontext:end -->";

/// Detect a generated bundle by its YAML header, never by an example inside the body.
pub fn managed_bundle_scenes(raw: &str) -> Option<Vec<String>> {
    let (yaml, _) = pcontext_core::markdown::split_frontmatter(raw, Path::new("SKILL.md")).ok()?;
    let header: YamlValue = serde_yaml::from_str(yaml).ok()?;
    if header["managed_by"].as_str()? != "pcontext" || header["name"].as_str()? != "pcontext-core" {
        return None;
    }
    let scenes = header["scenes"]
        .as_sequence()
        .map(|xs| {
            xs.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| {
            header["description"]
                .as_str()
                .and_then(|s| s.split_once("(scenes: "))
                .map(|(_, s)| {
                    s.trim_end_matches(')')
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .collect()
                })
                .unwrap_or_default()
        });
    Some(scenes)
}

pub fn read_optional(path: &Path) -> Result<Option<String>> {
    if path.is_symlink() {
        return Err(AdapterError::InvalidConfig(
            "file".into(),
            format!("Refusing to replace a symbolic link: {}", path.display()),
        ));
    }
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn check_fence(raw: &str) -> Result<()> {
    let starts = raw.matches(FENCE_START_PREFIX).count();
    let ends = raw.matches(FENCE_END).count();
    if starts != ends || starts > 1 || (starts == 1 && find_fence_span(raw).is_none()) {
        return Err(AdapterError::InvalidConfig(
            "instructions".into(),
            "Incomplete or duplicate PContext block. Repair the markers before saving.".into(),
        ));
    }
    Ok(())
}

/// Extract `(user_content_without_fence, optional_managed_fence_block, managed_scenes)` from Markdown.
pub fn split_user_and_managed(existing: &str) -> (String, Option<String>, Vec<String>) {
    if let Some(scenes) = managed_bundle_scenes(existing) {
        return (String::new(), Some(existing.to_string()), scenes);
    }
    if let Some((start_idx, end_idx)) = find_fence_span(existing) {
        let block = existing[start_idx..end_idx].to_string();
        let scenes = parse_fence_scenes(&block);
        let (user_only, _) = remove_managed_fence(existing);
        (user_only, Some(block), scenes)
    } else {
        (existing.to_string(), None, Vec::new())
    }
}

/// Recombine edited user content with an existing PContext managed fence block safely.
pub fn stitch_user_and_managed(user_content: &str, managed_block: Option<&str>) -> String {
    match managed_block {
        Some(block) if !block.trim().is_empty() => append_fence(user_content, block.trim()),
        _ => user_content.to_string(),
    }
}

fn padding(block: &str) -> Option<usize> {
    let header = block.lines().next()?;
    let (_, tail) = header.split_once(" pad=\"")?;
    let (n, _) = tail.split_once('"')?;
    n.parse::<usize>().ok().filter(|&v| v <= 2)
}

fn append_fence(content: &str, block: &str) -> String {
    // Record the generated separator in the marker. On detach this preserves the
    // user's exact trailing spaces, CRLF endings or absence of a final newline.
    let n = if content.is_empty() || content.ends_with("\n\n") || content.ends_with("\r\n\r\n") {
        0
    } else if content.ends_with('\n') {
        1
    } else {
        2
    };
    let synthetic = format!(" pad=\"{n}\" -->");
    let block = if let Some(old) = padding(block) {
        block.replacen(&format!(" pad=\"{old}\" -->"), &synthetic, 1)
    } else {
        block.replacen(" -->", &synthetic, 1)
    };
    format!("{content}{}{block}\n", "\n".repeat(n))
}

fn parse_fence_scenes(block: &str) -> Vec<String> {
    let first_line = block.lines().next().unwrap_or("");
    let Some(idx) = first_line.find("scenes=\"") else {
        return Vec::new();
    };
    let rest = &first_line[idx + 8..];
    let Some(end) = rest.find('"') else {
        return Vec::new();
    };
    rest[..end]
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

pub fn expand_home(raw: &str, home_dir: &Path) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        home_dir.join(rest)
    } else if raw == "~" {
        home_dir.to_path_buf()
    } else {
        PathBuf::from(raw)
    }
}

/// Copy an existing external file to `~/.pcontext/runtime/backups/<harness>/` before mutating it.
pub fn backup_file(src: &Path, backups_root: &Path, harness_id: &str) -> Result<Option<PathBuf>> {
    if !src.is_file() {
        return Ok(None);
    }
    let dir = backups_root.join(harness_id);
    fs::create_dir_all(&dir)?;
    let fname = src.file_name().and_then(|n| n.to_str()).unwrap_or("config");
    let ts = Utc::now().format("%Y%m%dT%H%M%S%.6fZ");
    let mut dst = dir.join(format!("{fname}.{ts}.bak"));
    let mut seq = 1u32;
    while dst.exists() {
        dst = dir.join(format!("{fname}.{ts}.{seq}.bak"));
        seq += 1;
    }
    fs::copy(src, &dst)?;
    Ok(Some(dst))
}

/// Insert or replace the PContext managed fence block without altering any surrounding user content.
pub fn upsert_managed_fence(
    existing: &str,
    binding_id: &str,
    scenes: &[String],
    body: &str,
) -> String {
    let block = format!(
        "<!-- pcontext:start binding=\"{binding_id}\" scenes=\"{}\" -->\n{}\n{FENCE_END}",
        scenes.join(","),
        body.trim()
    );

    if let Some((start_idx, end_idx)) = find_fence_span(existing) {
        let block = if let Some(n) = padding(&existing[start_idx..end_idx]) {
            block.replacen(" -->", &format!(" pad=\"{n}\" -->"), 1)
        } else {
            block
        };
        let mut out = String::with_capacity(existing.len() + block.len());
        out.push_str(&existing[..start_idx]);
        out.push_str(&block);
        out.push_str(&existing[end_idx..]);
        out
    } else {
        append_fence(existing, &block)
    }
}

/// Remove the managed fence block cleanly, preserving all user-written Markdown.
pub fn remove_managed_fence(existing: &str) -> (String, bool) {
    if let Some((start_idx, end_idx)) = find_fence_span(existing) {
        if let Some(n) = padding(&existing[start_idx..end_idx]) {
            let before = &existing[..start_idx];
            let after = &existing[end_idx..];
            let before = before.strip_suffix(&"\n".repeat(n)).unwrap_or(before);
            let after = after
                .strip_prefix("\r\n")
                .or_else(|| after.strip_prefix('\n'))
                .unwrap_or(after);
            return (format!("{before}{after}"), true);
        }
        // Legacy blocks had no separator marker and normalized the final newline.
        let before = existing[..start_idx].trim_end();
        let after = existing[end_idx..].trim_start();
        let cleaned = match (before.is_empty(), after.is_empty()) {
            (true, true) => String::new(),
            (false, true) => format!("{before}\n"),
            (true, false) => format!("{after}\n"),
            (false, false) => format!("{before}\n\n{after}\n"),
        };
        (cleaned, true)
    } else {
        (existing.to_string(), false)
    }
}

fn find_fence_span(text: &str) -> Option<(usize, usize)> {
    let start = text.find(FENCE_START_PREFIX)?;
    let rest = &text[start..];
    let rel_end = rest.find(FENCE_END)?;
    Some((start, start + rel_end + FENCE_END.len()))
}

fn ensure_trailing_newline(mut s: String) -> String {
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// Render a standalone SKILL.md bundle for harnesses like DeepSeek Harness (`dsh`)
/// that surface context through filesystem skill discovery.
pub fn render_managed_skill_bundle(binding_id: &str, scenes: &[String], body: &str) -> String {
    let scenes_csv = scenes.join(", ");
    format!(
        "---\nname: pcontext-core\ndescription: \"PContext managed personal context for binding '{binding_id}' (scenes: {scenes_csv})\"\nmanaged_by: pcontext\nscenes: [{scenes_csv}]\n---\n\n{}\n",
        body.trim()
    )
}

// ---- JSON surgical merge ----

pub fn upsert_json_mcp(
    existing: Option<&str>,
    key_segments: &[String],
    command: &str,
    args: &[String],
    include_transport: bool,
) -> Result<String> {
    if key_segments.is_empty() {
        return Err(AdapterError::InvalidConfig(
            "json".into(),
            "empty mcp key_path".into(),
        ));
    }
    let mut root: JsonValue = match existing {
        Some(raw) if !raw.trim().is_empty() => serde_json::from_str(raw)?,
        _ => JsonValue::Object(JsonMap::new()),
    };

    let mut cur = &mut root;
    for seg in &key_segments[..key_segments.len() - 1] {
        let obj = cur.as_object_mut().ok_or_else(|| {
            AdapterError::InvalidConfig("json".into(), format!("expected object before '{seg}'"))
        })?;
        cur = obj
            .entry(seg.clone())
            .or_insert_with(|| JsonValue::Object(JsonMap::new()));
    }

    let leaf_parent = cur.as_object_mut().ok_or_else(|| {
        AdapterError::InvalidConfig("json".into(), "expected object at leaf parent".into())
    })?;
    let mut entry = JsonMap::new();
    if include_transport {
        entry.insert("transport".into(), JsonValue::String("stdio".into()));
    }
    entry.insert("command".into(), JsonValue::String(command.to_string()));
    entry.insert(
        "args".into(),
        JsonValue::Array(args.iter().cloned().map(JsonValue::String).collect()),
    );
    leaf_parent.insert(
        key_segments.last().unwrap().clone(),
        JsonValue::Object(entry),
    );

    Ok(format!("{}\n", serde_json::to_string_pretty(&root)?))
}

pub fn upsert_opencode_mcp(
    existing: Option<&str>,
    segments: &[String],
    command: &str,
    args: &[String],
) -> Result<String> {
    let rendered = upsert_json_mcp(existing, segments, command, args, false)?;
    let mut root: JsonValue = serde_json::from_str(&rendered)?;
    let mut leaf = &mut root;
    for key in segments {
        leaf = &mut leaf[key];
    }
    let argv: Vec<_> = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .collect();
    *leaf = serde_json::json!({"type":"local","command":argv,"enabled":true});
    Ok(format!("{}\n", serde_json::to_string_pretty(&root)?))
}

pub fn upsert_copilot_mcp(
    existing: Option<&str>,
    segments: &[String],
    command: &str,
    args: &[String],
) -> Result<String> {
    let rendered = upsert_json_mcp(existing, segments, command, args, false)?;
    let mut root: JsonValue = serde_json::from_str(&rendered)?;
    let mut leaf = &mut root;
    for key in segments {
        leaf = &mut leaf[key];
    }
    leaf["type"] = serde_json::json!("local");
    leaf["tools"] = serde_json::json!(["*"]);
    Ok(format!("{}\n", serde_json::to_string_pretty(&root)?))
}

pub fn remove_json_mcp(existing: &str, key_segments: &[String]) -> Result<(String, bool)> {
    if existing.trim().is_empty() || key_segments.is_empty() {
        return Ok((existing.to_string(), false));
    }
    let mut root: JsonValue = serde_json::from_str(existing)?;
    let mut cur = &mut root;
    for seg in &key_segments[..key_segments.len() - 1] {
        let Some(next) = cur.as_object_mut().and_then(|m| m.get_mut(seg)) else {
            return Ok((existing.to_string(), false));
        };
        cur = next;
    }
    let removed = cur
        .as_object_mut()
        .and_then(|m| m.remove(key_segments.last().unwrap()))
        .is_some();
    if removed {
        Ok((format!("{}\n", serde_json::to_string_pretty(&root)?), true))
    } else {
        Ok((existing.to_string(), false))
    }
}

// ---- TOML surgical edit (preserves comments & formatting via toml_edit) ----

pub fn upsert_toml_mcp(
    existing: Option<&str>,
    key_segments: &[String],
    command: &str,
    args: &[String],
) -> Result<String> {
    if key_segments.is_empty() {
        return Err(AdapterError::InvalidConfig(
            "toml".into(),
            "empty mcp key_path".into(),
        ));
    }
    let mut doc: DocumentMut = match existing {
        Some(raw) if !raw.trim().is_empty() => raw.parse::<DocumentMut>()?,
        _ => DocumentMut::new(),
    };

    let mut table = doc.as_table_mut();
    for seg in &key_segments[..key_segments.len() - 1] {
        if !table.contains_key(seg) {
            let mut new_tbl = Table::new();
            new_tbl.set_implicit(true);
            table.insert(seg, Item::Table(new_tbl));
        }
        table = table
            .get_mut(seg)
            .and_then(|i| i.as_table_mut())
            .ok_or_else(|| {
                AdapterError::InvalidConfig("toml".into(), format!("'{seg}' is not a TOML table"))
            })?;
    }

    let mut entry = Table::new();
    entry["command"] = toml_edit::value(command);
    let mut arr = Array::new();
    for a in args {
        arr.push(a.as_str());
    }
    entry["args"] = toml_edit::value(arr);
    table.insert(key_segments.last().unwrap(), Item::Table(entry));

    Ok(ensure_trailing_newline(doc.to_string()))
}

pub fn remove_toml_mcp(existing: &str, key_segments: &[String]) -> Result<(String, bool)> {
    if existing.trim().is_empty() || key_segments.is_empty() {
        return Ok((existing.to_string(), false));
    }
    let mut doc = existing.parse::<DocumentMut>()?;
    let mut table = doc.as_table_mut();
    for seg in &key_segments[..key_segments.len() - 1] {
        let Some(next) = table.get_mut(seg).and_then(|i| i.as_table_mut()) else {
            return Ok((existing.to_string(), false));
        };
        table = next;
    }
    let removed = table.remove(key_segments.last().unwrap()).is_some();
    if removed {
        Ok((ensure_trailing_newline(doc.to_string()), true))
    } else {
        Ok((existing.to_string(), false))
    }
}

// ---- YAML surgical merge ----

pub fn upsert_yaml_mcp(
    existing: Option<&str>,
    key_segments: &[String],
    command: &str,
    args: &[String],
    include_transport: bool,
) -> Result<String> {
    if key_segments.is_empty() {
        return Err(AdapterError::InvalidConfig(
            "yaml".into(),
            "empty mcp key_path".into(),
        ));
    }
    let mut root: YamlValue = match existing {
        Some(raw) if !raw.trim().is_empty() => serde_yaml::from_str(raw)?,
        _ => YamlValue::Mapping(YamlMap::new()),
    };
    if root.is_null() {
        root = YamlValue::Mapping(YamlMap::new());
    }

    let mut cur = &mut root;
    for seg in &key_segments[..key_segments.len() - 1] {
        let map = cur.as_mapping_mut().ok_or_else(|| {
            AdapterError::InvalidConfig("yaml".into(), format!("expected mapping before '{seg}'"))
        })?;
        let key = YamlValue::String(seg.clone());
        if !map.contains_key(&key) {
            map.insert(key.clone(), YamlValue::Mapping(YamlMap::new()));
        }
        cur = map.get_mut(&key).unwrap();
    }

    let leaf_parent = cur.as_mapping_mut().ok_or_else(|| {
        AdapterError::InvalidConfig("yaml".into(), "expected mapping at leaf parent".into())
    })?;
    let mut entry = YamlMap::new();
    if include_transport {
        entry.insert(
            YamlValue::String("transport".into()),
            YamlValue::String("stdio".into()),
        );
    }
    entry.insert(
        YamlValue::String("command".into()),
        YamlValue::String(command.to_string()),
    );
    entry.insert(
        YamlValue::String("args".into()),
        YamlValue::Sequence(args.iter().cloned().map(YamlValue::String).collect()),
    );
    leaf_parent.insert(
        YamlValue::String(key_segments.last().unwrap().clone()),
        YamlValue::Mapping(entry),
    );

    Ok(ensure_trailing_newline(serde_yaml::to_string(&root)?))
}

pub(crate) fn upsert_goose_mcp(
    existing: Option<&str>,
    segments: &[String],
    command: &str,
    args: &[String],
) -> Result<String> {
    let raw = upsert_yaml_mcp(existing, segments, command, args, false)?;
    let mut document: YamlValue = serde_yaml::from_str(&raw)?;
    let mut entry = &mut document;
    for key in segments {
        entry = &mut entry[key.as_str()];
    }
    *entry = serde_yaml::to_value(serde_json::json!({
        "type":"stdio", "name":"pcontext", "enabled":true, "cmd":command,
        "args":args, "env_keys":[], "envs":{}
    }))?;
    Ok(ensure_trailing_newline(serde_yaml::to_string(&document)?))
}

pub fn remove_yaml_mcp(existing: &str, key_segments: &[String]) -> Result<(String, bool)> {
    if existing.trim().is_empty() || key_segments.is_empty() {
        return Ok((existing.to_string(), false));
    }
    let mut root: YamlValue = serde_yaml::from_str(existing)?;
    let mut cur = &mut root;
    for seg in &key_segments[..key_segments.len() - 1] {
        let key = YamlValue::String(seg.clone());
        let Some(next) = cur.as_mapping_mut().and_then(|m| m.get_mut(&key)) else {
            return Ok((existing.to_string(), false));
        };
        cur = next;
    }
    let leaf_key = YamlValue::String(key_segments.last().unwrap().clone());
    let removed = cur
        .as_mapping_mut()
        .and_then(|m| m.remove(&leaf_key))
        .is_some();
    if removed {
        Ok((ensure_trailing_newline(serde_yaml::to_string(&root)?), true))
    } else {
        Ok((existing.to_string(), false))
    }
}

// ---- Collision-safe skill symlink management ----

pub fn is_managed_skill_link(link_path: &Path, pcontext_skills_root: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(link_path) else {
        return false;
    };
    if !meta.file_type().is_symlink() {
        return false;
    }
    let Ok(target) = fs::read_link(link_path) else {
        return false;
    };
    let canonical_root = pcontext_skills_root
        .canonicalize()
        .unwrap_or_else(|_| pcontext_skills_root.to_path_buf());
    let target = if target.is_relative() {
        link_path.parent().unwrap_or(Path::new(".")).join(target)
    } else {
        target
    };
    let resolved_target = target.canonicalize().unwrap_or(target);
    resolved_target.starts_with(&canonical_root)
        || resolved_target.starts_with(pcontext_skills_root)
}

#[derive(Debug, Default)]
pub struct SkillSyncOutcome {
    pub linked: Vec<String>,
    pub reused: Vec<String>,
    pub skipped_conflicts: Vec<String>,
    pub stale_removed: Vec<String>,
}

#[derive(Debug, Default)]
pub struct SkillSyncPlan {
    pub to_link: Vec<(String, PathBuf, PathBuf)>,
    pub reused: Vec<(String, PathBuf)>,
    pub conflicts: Vec<(String, PathBuf)>,
    pub stale: Vec<(String, PathBuf)>,
}

// Adoption rewrites YAML formatting and adds routing fields. All other metadata
// (including allowed-tools), the full body and every companion file must agree.
fn skill_document(path: &Path) -> Result<(YamlMap, String)> {
    let raw = fs::read_to_string(path)?;
    let (mut fields, body) = match pcontext_core::markdown::split_frontmatter(&raw, path) {
        Ok((yaml, body)) => (serde_yaml::from_str::<YamlMap>(yaml)?, body),
        Err(_) => (YamlMap::new(), raw.trim()),
    };
    fields.remove("scenes");
    fields.remove("pcontext");
    let dir = path.parent().unwrap();
    let meta = pcontext_core::markdown::parse_skill_md(&raw, dir, path)?;
    fields.insert("name".into(), meta.name.into());
    fields.insert("description".into(), meta.description.into());
    Ok((fields, body.to_owned()))
}

fn bundle_files(root: &Path) -> std::io::Result<HashSet<PathBuf>> {
    let mut files = HashSet::new();
    for entry in walkdir::WalkDir::new(root).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(std::io::Error::other("Nested link or special file"));
        }
        files.insert(entry.path().strip_prefix(root).unwrap().to_owned());
    }
    Ok(files)
}

fn same_skill(existing: &Path, library: &Path) -> Result<bool> {
    use std::io::Read;
    let existing = existing.canonicalize()?;
    if !existing.join("SKILL.md").symlink_metadata()?.is_file() {
        return Ok(false);
    }
    let files = bundle_files(library)?;
    if !files.contains(Path::new("SKILL.md")) || files != bundle_files(&existing)? {
        return Ok(false);
    }
    for file in files {
        let (a, b) = (existing.join(&file), library.join(&file));
        if file == Path::new("SKILL.md") {
            if skill_document(&a)? != skill_document(&b)? {
                return Ok(false);
            }
            continue;
        }
        let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
        let (ma, mb) = (a.metadata()?, b.metadata()?);
        if ma.len() != mb.len() {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if ma.permissions().mode() & 0o111 != mb.permissions().mode() & 0o111 {
                return Ok(false);
            }
        }
        let (mut left, mut right) = ([0; 8192], [0; 8192]);
        loop {
            let n = a.read(&mut left)?;
            if n == 0 {
                break;
            }
            b.read_exact(&mut right[..n])?;
            if left[..n] != right[..n] {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Inspect existing skill directory and compute which links to add, skip, or prune.
pub fn inspect_skill_sync(
    skills_dir: &Path,
    desired: &[SkillMeta],
    pcontext_skills_root: &Path,
) -> SkillSyncPlan {
    let mut plan = SkillSyncPlan::default();

    let desired_names: HashSet<&str> = desired.iter().map(|s| s.name.as_str()).collect();

    for skill in desired {
        let link_path = skills_dir.join(&skill.name);
        if fs::symlink_metadata(&link_path).is_ok() {
            if is_managed_skill_link(&link_path, pcontext_skills_root) {
                plan.to_link
                    .push((skill.name.clone(), link_path, skill.dir.clone()));
            } else if matches!(same_skill(&link_path, &skill.dir), Ok(true)) {
                plan.reused.push((skill.name.clone(), link_path));
            } else {
                // A missing or unreadable file is never proof of equivalence.
                plan.conflicts.push((skill.name.clone(), link_path));
            }
        } else {
            plan.to_link
                .push((skill.name.clone(), link_path, skill.dir.clone()));
        }
    }

    if let Ok(entries) = fs::read_dir(skills_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if !desired_names.contains(name.as_str())
                && is_managed_skill_link(&path, pcontext_skills_root)
            {
                plan.stale.push((name, path));
            }
        }
    }

    plan
}

pub fn apply_skill_symlinks(
    skills_dir: &Path,
    desired: &[SkillMeta],
    pcontext_skills_root: &Path,
) -> Result<SkillSyncOutcome> {
    sync_skill_links(Some(skills_dir), desired, pcontext_skills_root, |_| Ok(()))
}

pub fn remove_all_managed_skill_links(
    skills_dir: &Path,
    pcontext_skills_root: &Path,
) -> Result<Vec<String>> {
    Ok(apply_skill_symlinks(skills_dir, &[], pcontext_skills_root)?.stale_removed)
}

enum LinkUndo {
    Added(PathBuf, PathBuf),
    Removed(PathBuf, PathBuf, Option<PathBuf>),
}

impl LinkUndo {
    fn revert(self) -> Result<()> {
        match self {
            Self::Added(path, target) => {
                // If a user replaced it meanwhile, leave the new file alone.
                if fs::read_link(&path).ok() == Some(target) {
                    remove_dir_link(&path)?;
                }
            }
            Self::Removed(path, target, backup) => {
                if let Some(original) = backup {
                    if path.is_symlink() || !path.is_dir() || original.try_exists()? {
                        return Err(AdapterError::InvalidConfig(
                            "skill".into(),
                            format!("Cannot safely restore link at {}", path.display()),
                        ));
                    }
                    fs::rename(&path, &original)?;
                    if let Err(e) = create_dir_symlink(&target, &path) {
                        fs::rename(&original, &path)?;
                        return Err(e.into());
                    }
                } else {
                    create_dir_symlink(&target, &path)?;
                }
            }
        }
        Ok(())
    }
}

/// The commit callback publishes the binding. If a later link or the binding fails,
/// undo every earlier link operation, including a temporarily restored source directory.
pub(crate) fn sync_skill_links(
    skills_dir: Option<&Path>,
    desired: &[SkillMeta],
    root: &Path,
    commit: impl FnOnce(&SkillSyncOutcome) -> Result<()>,
) -> Result<SkillSyncOutcome> {
    let mut outcome = SkillSyncOutcome::default();
    let Some(dir) = skills_dir else {
        commit(&outcome)?;
        return Ok(outcome);
    };
    if !desired.is_empty() {
        fs::create_dir_all(dir)?;
    }
    if dir.try_exists()? {
        fs::read_dir(dir)?;
    }
    let plan = inspect_skill_sync(dir, desired, root);
    outcome.reused = plan.reused.into_iter().map(|(name, _)| name).collect();
    let mut undo = Vec::new();
    let result = (|| {
        for (name, path) in plan.stale {
            let old = fs::read_link(&path)?;
            let backup = crate::skills_radar::original_path(root, &path)?;
            let restored = crate::skills_radar::unlink_or_restore(root, &path)?;
            undo.push(LinkUndo::Removed(path, old, restored.then_some(backup)));
            outcome.stale_removed.push(name);
        }
        outcome
            .skipped_conflicts
            .extend(plan.conflicts.into_iter().map(|(name, _)| name));
        for (name, path, dir) in plan.to_link {
            let target = dir.canonicalize()?;
            if fs::symlink_metadata(&path).is_ok() {
                if !is_managed_skill_link(&path, root) {
                    outcome.skipped_conflicts.push(name);
                    continue;
                }
                if path.canonicalize().is_ok_and(|current| current == target) {
                    outcome.linked.push(name);
                    continue;
                }
                let old = fs::read_link(&path)?;
                remove_dir_link(&path)?;
                undo.push(LinkUndo::Removed(path.clone(), old, None));
            }
            create_dir_symlink(&target, &path)?;
            undo.push(LinkUndo::Added(path, target));
            outcome.linked.push(name);
        }
        commit(&outcome)
    })();
    if let Err(error) = result {
        let mut problems = vec![];
        for action in undo.into_iter().rev() {
            if let Err(e) = action.revert() {
                problems.push(e.to_string());
            }
        }
        if !problems.is_empty() {
            return Err(AdapterError::InvalidConfig(
                "skill".into(),
                format!("{error}. Rollback issues: {}", problems.join(", ")),
            ));
        }
        return Err(error);
    }
    Ok(outcome)
}

pub(crate) fn remove_dir_link(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        fs::remove_dir(path)
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(path)
    }
}

#[cfg(unix)]
pub(crate) fn create_dir_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
pub(crate) fn create_dir_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
}
