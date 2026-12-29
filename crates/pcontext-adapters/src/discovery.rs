use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use pcontext_core::{
    estimate_tokens, CandidateStatus, ContextKind, InboxCandidate, PContextStore, Priority,
};
use pcontext_vault::scrub_secrets;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::{AdapterError, Result};
use crate::registry::AdapterRegistry;
use crate::surgical::{backup_file, expand_home, split_user_and_managed, stitch_user_and_managed};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".venv",
    "venv",
    "__pycache__",
    ".turbo",
    ".cache",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentFileScope {
    Global,
    Project,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredAgentFile {
    pub path: PathBuf,
    pub is_link: bool,
    pub display_path: String,
    pub harness: String,
    pub scope: AgentFileScope,
    pub project_name: Option<String>,
    pub kind: String,
    pub exists: bool,
    pub line_count: usize,
    pub byte_size: u64,
    pub estimated_tokens: usize,
    pub has_managed_block: bool,
    pub managed_scenes: Vec<String>,
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSnapshot {
    pub backup_path: PathBuf,
    pub filename: String,
    pub size_bytes: u64,
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectedAgentFile {
    pub path: PathBuf,
    pub link_target: Option<String>,
    pub display_path: String,
    pub exists: bool,
    pub user_content: String,
    pub read_only: bool,
    pub managed_block: Option<String>,
    pub managed_scenes: Vec<String>,
    pub raw_content: String,
    pub estimated_tokens: usize,
    pub duplicate_lines: Vec<String>,
    pub backups: Vec<BackupSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    /// "ctx" | "add" | "del"
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffPreview {
    pub added: usize,
    pub removed: usize,
    pub changed: bool,
    pub lines: Vec<DiffLine>,
    pub proposed_raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbsorbReport {
    pub source_path: PathBuf,
    pub secrets_scrubbed: usize,
    pub candidates_created: usize,
    pub duplicates_skipped: usize,
    pub candidates: Vec<InboxCandidate>,
}

/// Discover all global harness instruction files AND project-level agent instruction files
/// (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, `.cursorrules`, `.cursor/rules/*.mdc`, `.github/copilot-instructions.md`).
pub fn scan_agent_files(
    registry: &AdapterRegistry,
    home_dir: &Path,
    workspace_roots: &[String],
) -> Vec<DiscoveredAgentFile> {
    let mut by_path: BTreeMap<PathBuf, DiscoveredAgentFile> = BTreeMap::new();

    // 1. Global harness instruction files from every registered adapter
    for det in registry.detect_all() {
        if let Ok(spec) = registry.get(&det.id) {
            if let Some(ref instr) = spec.instructions {
                let path = expand_home(&instr.path, home_dir);
                // Do not fill the editor with nonexistent files for the entire catalog.
                if det.source == crate::AdapterSource::Preset && !det.installed && !path.exists() {
                    continue;
                }
                let kind = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("AGENTS.md")
                    .to_string();
                let item = build_discovered_entry(
                    path.clone(),
                    home_dir,
                    spec.id.clone(),
                    AgentFileScope::Global,
                    None,
                    kind,
                );
                by_path.insert(path, item);
            }
        }
    }

    // 2. Project-level agent instruction files inside user-configured workspace roots
    for raw_root in workspace_roots {
        let root = expand_home(raw_root, home_dir);
        if !root.is_dir() {
            continue;
        }
        let walker = WalkDir::new(&root)
            .min_depth(1)
            .max_depth(4)
            .into_iter()
            .filter_entry(|e| {
                if e.file_type().is_dir() {
                    let name = e.file_name().to_str().unwrap_or("");
                    if SKIP_DIRS.contains(&name) {
                        return false;
                    }
                }
                true
            });

        for entry in walker.flatten() {
            let path = entry.path();
            if !entry.file_type().is_file() {
                continue;
            }
            let Some((harness, kind)) = classify_agent_filename(path) else {
                continue;
            };
            if by_path.contains_key(path) {
                continue;
            }
            let project_name = infer_project_name(path, &root);
            let item = build_discovered_entry(
                path.to_path_buf(),
                home_dir,
                harness.to_string(),
                AgentFileScope::Project,
                project_name,
                kind.to_string(),
            );
            by_path.insert(path.to_path_buf(), item);
        }
    }

    let mut out: Vec<DiscoveredAgentFile> = by_path.into_values().collect();
    out.sort_by(|a, b| {
        let scope_rank = |s: AgentFileScope| match s {
            AgentFileScope::Global => 0,
            AgentFileScope::Project => 1,
        };
        scope_rank(a.scope)
            .cmp(&scope_rank(b.scope))
            .then_with(|| b.exists.cmp(&a.exists))
            .then_with(|| a.display_path.cmp(&b.display_path))
    });
    out
}

/// Strictly verify that an arbitrary path supplied by the UI/API is an authorized Agent instruction file
/// inside `home_dir` or configured `workspace_roots`. Blocks `/etc/passwd`, `~/.ssh/*`, and `..` traversal.
pub fn validate_agent_file_path(
    raw_path: &Path,
    registry: &AdapterRegistry,
    home_dir: &Path,
    workspace_roots: &[String],
) -> Result<PathBuf> {
    let expanded = if let Some(s) = raw_path.to_str() {
        expand_home(s, home_dir)
    } else {
        raw_path.to_path_buf()
    };

    if expanded.is_symlink() {
        return Err(AdapterError::InvalidConfig(
            "agent-file".into(),
            "Open the original instruction file, not a link".into(),
        ));
    }

    if expanded
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(AdapterError::InvalidConfig(
            "agent-file".into(),
            "path traversal ('..') is not allowed".into(),
        ));
    }

    // 1. Exact match against any registered adapter instruction path
    for det in registry.detect_all() {
        if let Ok(spec) = registry.get(&det.id) {
            if let Some(ref instr) = spec.instructions {
                let target = expand_home(&instr.path, home_dir);
                if !target.is_symlink() && paths_match(&expanded, &target) {
                    return Ok(target);
                }
            }
        }
    }

    // 2. Recognized agent instruction filename strictly inside an allowed workspace root
    if classify_agent_filename(&expanded).is_none() {
        return Err(AdapterError::InvalidConfig(
            "agent-file".into(),
            format!(
                "'{}' is not a recognized agent instruction file (AGENTS.md, CLAUDE.md, GEMINI.md, .cursorrules, *.mdc, copilot-instructions.md)",
                expanded.display()
            ),
        ));
    }

    // Resolve the closest existing parent even when creating a new .cursor/rules directory.
    let ancestor = expanded
        .ancestors()
        .skip(1)
        .find(|p| p.exists() || p.is_symlink())
        .and_then(|p| p.canonicalize().ok());
    for raw_root in workspace_roots {
        let root = expand_home(raw_root, home_dir);
        if let (Ok(canon_root), Some(parent)) = (root.canonicalize(), ancestor.as_ref()) {
            if parent.starts_with(&canon_root) && root.is_dir() {
                return Ok(expanded);
            }
        }
    }

    Err(AdapterError::InvalidConfig(
        "agent-file".into(),
        format!(
            "path '{}' is outside registered harnesses and configured workspace_roots",
            expanded.display()
        ),
    ))
}

/// A registered global alias grants preview of that one instruction document,
/// never access to arbitrary neighbours, backups or edits through the link.
pub fn preview_agent_file(
    path: &Path,
    registry: &AdapterRegistry,
    home: &Path,
    roots: &[String],
    backups: &Path,
) -> Result<InspectedAgentFile> {
    let path = expand_home(path.to_string_lossy().as_ref(), home);
    if !path.is_symlink() {
        let checked = validate_agent_file_path(&path, registry, home, roots)?;
        return inspect_agent_file(&checked, home, backups);
    }
    let registered = registry.list_specs().iter().any(|(spec, _)| {
        spec.instructions
            .as_ref()
            .is_some_and(|i| expand_home(&i.path, home) == path)
    });
    if !registered || path.components().any(|c| c == Component::ParentDir) {
        return Err(AdapterError::InvalidConfig(
            "agent-file".into(),
            "Unregistered link".into(),
        ));
    }
    let target = path.canonicalize().map_err(|_| {
        AdapterError::InvalidConfig(
            "agent-file".into(),
            "链接目标不可用，请检查原文件 / Broken or inaccessible link".into(),
        )
    })?;
    let visible_home_file = target.strip_prefix(home.canonicalize()?).is_ok_and(|rel| {
        rel.components()
            .all(|part| !part.as_os_str().to_string_lossy().starts_with('.'))
    });
    let allowed = roots.iter().any(|root| {
        expand_home(root, home)
            .canonicalize()
            .is_ok_and(|p| p.is_dir() && target.starts_with(p))
    });
    if !target.is_file()
        || classify_agent_filename(&target).is_none()
        || !(visible_home_file || allowed)
    {
        return Err(AdapterError::InvalidConfig("agent-file".into(),
            "仅可预览个人目录下的公开指令路径或已登记工作区内的指令文件 / Link target outside allowed instruction paths".into()));
    }
    let raw = crate::surgical::read_optional(&target)?.ok_or_else(|| {
        AdapterError::InvalidConfig("agent-file".into(), "Link target disappeared".into())
    })?;
    let mut file = describe_file(&path, home, true, raw, vec![]);
    file.read_only = true;
    file.link_target = Some(shorten_home(&target, home));
    Ok(file)
}

/// Inspect an agent file, splitting hand-written user rules from PContext's managed block,
/// detecting duplicate lines, and listing available backup snapshots.
pub fn inspect_agent_file(
    path: &Path,
    home_dir: &Path,
    backups_root: &Path,
) -> Result<InspectedAgentFile> {
    let exists = path.is_file();
    let raw_content = crate::surgical::read_optional(path)?.unwrap_or_default();
    import_legacy_snapshots(path, home_dir, backups_root)?;
    let backups = list_file_backups(path, backups_root);
    Ok(describe_file(path, home_dir, exists, raw_content, backups))
}

fn describe_file(
    path: &Path,
    home_dir: &Path,
    exists: bool,
    raw_content: String,
    backups: Vec<BackupSnapshot>,
) -> InspectedAgentFile {
    let (user_content, managed_block, managed_scenes) = split_user_and_managed(&raw_content);
    let duplicate_lines = match managed_block.as_deref() {
        Some(block) => find_duplicate_lines(&user_content, block),
        None => Vec::new(),
    };
    let estimated_tokens = estimate_tokens(&raw_content);
    InspectedAgentFile {
        path: path.to_path_buf(),
        link_target: None,
        display_path: shorten_home(path, home_dir),
        exists,
        user_content,
        read_only: crate::surgical::managed_bundle_scenes(&raw_content).is_some(),
        managed_block,
        managed_scenes,
        raw_content,
        estimated_tokens,
        duplicate_lines,
        backups,
    }
}

/// Compute a line-level unified diff preview between current content and proposed content.
pub fn compute_unified_diff(old_text: &str, new_text: &str) -> DiffPreview {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();

    // Standard LCS dynamic programming table (capped cleanly for huge files)
    let m = old_lines.len();
    let n = new_lines.len();
    if m.saturating_mul(n) > 400_000 {
        let mut lines = Vec::new();
        for l in &old_lines {
            lines.push(DiffLine {
                kind: "del".into(),
                text: (*l).to_string(),
            });
        }
        for l in &new_lines {
            lines.push(DiffLine {
                kind: "add".into(),
                text: (*l).to_string(),
            });
        }
        return DiffPreview {
            added: n,
            removed: m,
            changed: old_text != new_text,
            lines,
            proposed_raw: new_text.to_string(),
        };
    }

    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            if old_lines[i] == new_lines[j] {
                dp[i][j] = dp[i + 1][j + 1] + 1;
            } else {
                dp[i][j] = dp[i + 1][j].max(dp[i][j + 1]);
            }
        }
    }

    let mut diff = Vec::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if old_lines[i] == new_lines[j] {
            diff.push(DiffLine {
                kind: "ctx".into(),
                text: old_lines[i].to_string(),
            });
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            diff.push(DiffLine {
                kind: "del".into(),
                text: old_lines[i].to_string(),
            });
            removed += 1;
            i += 1;
        } else {
            diff.push(DiffLine {
                kind: "add".into(),
                text: new_lines[j].to_string(),
            });
            added += 1;
            j += 1;
        }
    }
    while i < m {
        diff.push(DiffLine {
            kind: "del".into(),
            text: old_lines[i].to_string(),
        });
        removed += 1;
        i += 1;
    }
    while j < n {
        diff.push(DiffLine {
            kind: "add".into(),
            text: new_lines[j].to_string(),
        });
        added += 1;
        j += 1;
    }

    DiffPreview {
        added,
        removed,
        changed: added > 0 || removed > 0 || old_text != new_text,
        lines: diff,
        proposed_raw: new_text.to_string(),
    }
}

/// Strip lines in `user_content` that duplicate rules already covered in PContext's `managed_block`.
pub fn deduplicate_user_vs_managed(user_content: &str, managed_block: &str) -> String {
    let managed_norms: HashSet<String> = managed_block
        .lines()
        .map(normalize_rule_line)
        .filter(|s| s.chars().count() >= 10)
        .collect();

    let kept: Vec<&str> = user_content
        .lines()
        .filter(|line| {
            let norm = normalize_rule_line(line);
            if norm.chars().count() < 10 {
                return true;
            }
            !managed_norms
                .iter()
                .any(|m| m == &norm || (norm.len() >= 16 && m.contains(&norm)))
        })
        .collect();

    let mut joined = kept.join("\n");
    while joined.contains("\n\n\n") {
        joined = joined.replace("\n\n\n", "\n\n");
    }
    joined.trim().to_string()
}

/// Safely save edited user content, automatically backing up the previous version and preserving
/// PContext's managed fence block cleanly.
pub fn save_agent_file_safely(
    path: &Path,
    new_user_content: &str,
    preserve_managed: bool,
    backups_root: &Path,
) -> Result<(Option<PathBuf>, String)> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let existing = crate::surgical::read_optional(path)?.unwrap_or_default();
    if crate::surgical::managed_bundle_scenes(&existing).is_some() {
        return Err(AdapterError::InvalidConfig(
            "agent-file".into(),
            "This entire file is managed by PContext. Edit its source scenes instead.".into(),
        ));
    }
    crate::surgical::check_fence(&existing)?;
    let (_, managed_block, _) = split_user_and_managed(&existing);
    let final_raw = if preserve_managed {
        stitch_user_and_managed(new_user_content, managed_block.as_deref())
    } else {
        new_user_content.to_string()
    };

    crate::surgical::check_fence(&final_raw)?;
    if final_raw == existing {
        return Ok((None, final_raw));
    }
    let key = backup_bucket_key(path);
    let backup = backup_file(path, backups_root, &key)?;
    pcontext_core::files::write_atomic(path, &final_raw)?;
    Ok((backup, final_raw))
}

/// Older releases placed instructions beside unrelated MCP configs. Only import exact
/// built-in paths and filenames, never another project's AGENTS.md or a config file.
fn import_legacy_snapshots(path: &Path, home: &Path, backups: &Path) -> Result<()> {
    for spec in crate::builtins::builtin_specs() {
        if !spec
            .instructions
            .is_some_and(|i| expand_home(&i.path, home) == path)
        {
            continue;
        }
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(backups.join(spec.id)) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&format!("{file}."))
                || !name.ends_with(".bak")
                || !entry.file_type()?.is_file()
            {
                continue;
            }
            let bucket = backups.join(backup_bucket_key(path));
            fs::create_dir_all(&bucket)?;
            let dst = bucket.join(&name);
            if !dst.try_exists()? {
                match fs::hard_link(entry.path(), dst) {
                    Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

/// List backup snapshots saved for a specific agent file (most recent first).
pub fn list_file_backups(path: &Path, backups_root: &Path) -> Vec<BackupSnapshot> {
    let mut buckets = vec![backup_bucket_key(path)];
    let legacy = legacy_bucket_key(path);
    if legacy != buckets[0] {
        buckets.push(legacy);
    }
    let entries = buckets
        .into_iter()
        .filter_map(|key| fs::read_dir(backups_root.join(key)).ok())
        .flatten();
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_symlink() || !p.is_file() {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        let created_at = meta.modified().ok().map(DateTime::<Utc>::from);
        let filename = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.bak")
            .to_string();
        list.push(BackupSnapshot {
            backup_path: p,
            filename,
            size_bytes: meta.len(),
            created_at,
        });
    }
    list.sort_by_key(|b| std::cmp::Reverse(b.created_at));
    list.truncate(20);
    list
}

/// Restore a target agent file from a verified backup inside `backups_root`.
pub fn restore_file_backup(
    target_path: &Path,
    backup_filename: &str,
    backups_root: &Path,
) -> Result<Option<PathBuf>> {
    if backup_filename.contains('/')
        || backup_filename.contains('\\')
        || backup_filename.contains("..")
    {
        return Err(AdapterError::InvalidConfig(
            "backup".into(),
            "invalid backup filename".into(),
        ));
    }
    let key = backup_bucket_key(target_path);
    let mut src = backups_root.join(&key).join(backup_filename);
    if !src.try_exists()? {
        src = backups_root
            .join(legacy_bucket_key(target_path))
            .join(backup_filename);
    }
    if src.is_symlink() || !src.is_file() {
        return Err(AdapterError::InvalidConfig(
            "backup".into(),
            format!("backup snapshot '{backup_filename}' not found"),
        ));
    }
    let restored = fs::read_to_string(&src)?;
    crate::surgical::check_fence(&restored)?;
    let pre_restore_backup = backup_file(target_path, backups_root, &key)?;
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    pcontext_core::files::write_atomic(target_path, restored)?;
    Ok(pre_restore_backup)
}

/// Starter template for creating a missing AGENTS.md / CLAUDE.md / GEMINI.md cleanly.
pub fn starter_agent_template(kind: &str, project_name: Option<&str>) -> String {
    let title = match project_name {
        Some(p) => format!("# {p} — Agent Instructions ({kind})"),
        None => format!("# Personal Global Agent Instructions ({kind})"),
    };
    format!(
        "{title}\n\n## Core Working Rules\n\n- Keep changes minimal, surgical, and verified with tests before reporting done.\n- Ask before making irreversible or destructive actions.\n\n## Project / Environment Notes\n\n- (Add workspace-specific conventions here; cross-harness rules are managed below by PContext.)\n"
    )
}

/// Reverse-absorb hand-written sections and bullet rules from an existing `CLAUDE.md` / `AGENTS.md`
/// into PContext's Review Inbox (or directly into canonical context), scrubbing secrets first.
pub fn absorb_agent_file(
    store: &PContextStore,
    path: &Path,
    target_scenes: &[String],
    auto_approve: bool,
) -> Result<AbsorbReport> {
    store.ensure_initialized()?;
    let mut op = pcontext_core::operations::Operation::start(store, "absorb");
    let raw = fs::read_to_string(path)?;
    let (user_only, _, _) = split_user_and_managed(&raw);
    let scrubbed = scrub_secrets(&user_only);

    let scenes = if target_scenes.is_empty() {
        vec!["coding".to_string()]
    } else {
        target_scenes.to_vec()
    };

    store.validate_scenes(&scenes)?;
    let clean_lines = scrubbed
        .scrubbed_text
        .lines()
        .filter(|l| !l.contains("<REDACTED:"))
        .collect::<Vec<_>>()
        .join("\n");
    let sections = parse_markdown_sections(&clean_lines);
    let mut seen = pcontext_core::review::Seen::load(store)?;

    let source_label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("agent-file");

    let mut created = Vec::new();
    let mut duplicates_skipped = 0usize;

    for (title, body) in sections {
        let mut cand = InboxCandidate {
            guidance: Default::default(),
            id: pcontext_core::review::candidate_id("abs", &title),
            kind: ContextKind::Methodology,
            title,
            body,
            scenes: scenes.clone(),
            priority: Priority::High,
            proposed_by: format!("absorb:{source_label}"),
            created_at: Utc::now(),
            status: CandidateStatus::Pending,
            skill_name: None,
            is_vault_hint: false,
            source_quote: None,
            source_model: None,
        };
        if !seen.reserve(&mut cand) {
            duplicates_skipped += 1;
            continue;
        }
        store.add_inbox_candidate(&cand)?;
        if auto_approve {
            store.approve_inbox_candidate(&cand.id, None)?;
            cand.status = CandidateStatus::Approved;
        }
        created.push(cand);
    }

    op.finish(
        false,
        &[("added", created.len()), ("duplicates", duplicates_skipped)],
    );
    Ok(AbsorbReport {
        source_path: path.to_path_buf(),
        secrets_scrubbed: scrubbed.total_redactions(),
        candidates_created: created.len(),
        duplicates_skipped,
        candidates: created,
    })
}

fn parse_markdown_sections(text: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if let Some(heading) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
        {
            if let Some(prev) = current_title.take() {
                let body = current_lines.join("\n").trim().to_string();
                if body.chars().count() >= 12 {
                    sections.push((prev, vec![body]));
                }
            }
            current_title = Some(heading.trim().to_string());
            current_lines.clear();
        } else if !trimmed.starts_with("# ") {
            current_lines.push(raw_line.to_string());
        }
    }
    if let Some(prev) = current_title {
        let body = current_lines.join("\n").trim().to_string();
        if body.chars().count() >= 12 {
            sections.push((prev, vec![body]));
        }
    }

    // Fallback: if no H2/H3 headings exist, extract top-level bullet items
    if sections.is_empty() {
        for raw_line in text.lines() {
            let trimmed = raw_line.trim();
            if let Some(bullet) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                if bullet.chars().count() >= 12 {
                    let title: String = bullet.chars().take(60).collect();
                    sections.push((title, vec![bullet.to_string()]));
                }
            }
        }
    }

    sections
        .into_iter()
        .map(|(t, b)| (t, b.join("\n")))
        .collect()
}

fn find_duplicate_lines(user_content: &str, managed_block: &str) -> Vec<String> {
    let managed_norms: HashSet<String> = managed_block
        .lines()
        .map(normalize_rule_line)
        .filter(|s| s.chars().count() >= 10)
        .collect();

    user_content
        .lines()
        .filter_map(|line| {
            let norm = normalize_rule_line(line);
            if norm.chars().count() < 10 {
                return None;
            }
            if managed_norms
                .iter()
                .any(|m| m == &norm || (norm.len() >= 16 && m.contains(&norm)))
            {
                Some(line.trim().to_string())
            } else {
                None
            }
        })
        .collect()
}

fn normalize_rule_line(line: &str) -> String {
    line.trim()
        .trim_start_matches(['-', '*', '>', '#'])
        .trim()
        .to_ascii_lowercase()
}

fn classify_agent_filename(path: &Path) -> Option<(&'static str, &'static str)> {
    let fname = path.file_name()?.to_str()?;
    let lower = fname.to_ascii_lowercase();
    if lower == "claude.md" {
        return Some(("claude-code", "CLAUDE.md"));
    }
    if lower == "agents.md" {
        return Some(("codex", "AGENTS.md"));
    }
    if lower == "gemini.md" {
        return Some(("gemini", "GEMINI.md"));
    }
    if lower == "qwen.md" {
        return Some(("qwen-code", "QWEN.md"));
    }
    if lower == "codebuddy.md" {
        return Some(("codebuddy", "CODEBUDDY.md"));
    }
    if lower == ".cursorrules" {
        return Some(("cursor", ".cursorrules"));
    }
    if lower == "copilot-instructions.md" {
        return Some(("copilot", "copilot-instructions.md"));
    }
    if lower.ends_with(".mdc") && path.to_string_lossy().contains(".cursor/rules") {
        return Some(("cursor", ".cursor/rules/*.mdc"));
    }
    None
}

fn infer_project_name(path: &Path, root: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let first = rel.components().next()?;
    if rel.components().count() > 1 {
        Some(first.as_os_str().to_string_lossy().to_string())
    } else {
        root.file_name().map(|n| n.to_string_lossy().to_string())
    }
}

fn build_discovered_entry(
    path: PathBuf,
    home_dir: &Path,
    harness: String,
    scope: AgentFileScope,
    project_name: Option<String>,
    kind: String,
) -> DiscoveredAgentFile {
    let is_link = path.is_symlink();
    let exists = path.is_file();
    let (line_count, byte_size, estimated_tokens, has_managed_block, managed_scenes, modified_at) =
        if exists && !is_link {
            let raw = fs::read_to_string(&path).unwrap_or_default();
            let meta = fs::metadata(&path).ok();
            let byte_size = meta.as_ref().map(|m| m.len()).unwrap_or(raw.len() as u64);
            let modified_at = meta
                .and_then(|m| m.modified().ok())
                .map(DateTime::<Utc>::from);
            let (_, managed, scenes) = split_user_and_managed(&raw);
            (
                raw.lines().count(),
                byte_size,
                estimate_tokens(&raw),
                managed.is_some(),
                scenes,
                modified_at,
            )
        } else {
            (0, 0, 0, false, Vec::new(), None)
        };

    DiscoveredAgentFile {
        is_link,
        display_path: shorten_home(&path, home_dir),
        path,
        harness,
        scope,
        project_name,
        kind,
        exists,
        line_count,
        byte_size,
        estimated_tokens,
        has_managed_block,
        managed_scenes,
        modified_at,
    }
}

fn shorten_home(path: &Path, home_dir: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(home_dir).or_else(|_| {
        path.strip_prefix(
            home_dir
                .canonicalize()
                .unwrap_or_else(|_| home_dir.to_path_buf()),
        )
    }) {
        format!("~/{}", rel.display())
    } else {
        path.display().to_string()
    }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub(crate) fn backup_bucket_key(path: &Path) -> String {
    let normalized = path
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .zip(path.file_name())
        .map(|(p, name)| p.join(name));
    legacy_bucket_key(normalized.as_deref().unwrap_or(path))
}

fn legacy_bucket_key(path: &Path) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("agent-files-{hash:012x}")
}
