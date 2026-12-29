//! Per-project projections update only an instruction fence. They never register a
//! global MCP server, grant vault access or move any skills.
use pcontext_core::{
    files::write_atomic, HarnessBinding, PContextStore, ProjectBinding, VaultAccess, WritePolicy,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::discovery::{
    backup_bucket_key, compute_unified_diff, validate_agent_file_path, DiffPreview,
};
use crate::surgical::{
    backup_file, check_fence, expand_home, read_optional, remove_managed_fence,
    upsert_managed_fence,
};
use crate::{AdapterError, AdapterRegistry, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectAction {
    Preview,
    Apply,
    Detach,
}

#[derive(Serialize)]
pub struct ProjectReport {
    pub path: PathBuf,
    pub resolved_scenes: Vec<String>,
    pub estimated_tokens: usize,
    pub omitted_items: usize,
    pub diff: DiffPreview,
    pub backup: Option<PathBuf>,
}

fn error(msg: &str) -> AdapterError {
    AdapterError::InvalidConfig("project".into(), msg.into())
}

fn validate_target(
    store: &PContextStore,
    registry: &AdapterRegistry,
    path: &Path,
) -> Result<PathBuf> {
    let home = registry.home_dir();
    let cfg = store.load_config()?;
    let target = validate_agent_file_path(path, registry, home, &cfg.workspace_roots)?;
    // A global instruction path may also happen to sit under a configured root.
    if registry
        .list_specs()
        .iter()
        .filter_map(|(spec, _)| spec.instructions.as_ref())
        .any(|spec| {
            let global = expand_home(&spec.path, home);
            global == target
                || global
                    .canonicalize()
                    .is_ok_and(|g| target.canonicalize().is_ok_and(|t| g == t))
        })
    {
        return Err(error("Use the tool's global binding for this path"));
    }
    let parent = target
        .parent()
        .ok_or_else(|| error("Choose a project instruction file"))?
        .canonicalize()?;
    if !cfg.workspace_roots.iter().any(|root| {
        expand_home(root, home)
            .canonicalize()
            .is_ok_and(|p| parent.starts_with(&p))
    }) {
        return Err(error("Register the workspace before projecting"));
    }
    Ok(parent.join(
        target
            .file_name()
            .ok_or_else(|| error("Missing instruction filename"))?,
    ))
}

pub fn project(
    store: &PContextStore,
    registry: &AdapterRegistry,
    target: ProjectBinding,
    action: ProjectAction,
    expected_raw: Option<&str>,
) -> Result<ProjectReport> {
    project_inner(store, registry, target, action, expected_raw, None)
}

/// A read-only comparison for the dashboard and doctor, sharing the current library read.
pub fn projection_issues(
    store: &PContextStore,
    registry: &AdapterRegistry,
    projects: &[ProjectBinding],
    snapshot: &pcontext_core::CompilationSnapshot,
) -> Vec<String> {
    projects
        .iter()
        .filter_map(|project| {
            let label = project.path.display().to_string();
            match project_inner(
                store,
                registry,
                project.clone(),
                ProjectAction::Preview,
                None,
                Some(snapshot),
            ) {
                Ok(report) if report.diff.changed => Some(label),
                Err(e) => Some(format!("{label}: {e}")),
                _ => None,
            }
        })
        .collect()
}

fn project_inner(
    store: &PContextStore,
    registry: &AdapterRegistry,
    mut target: ProjectBinding,
    action: ProjectAction,
    expected_raw: Option<&str>,
    snapshot: Option<&pcontext_core::CompilationSnapshot>,
) -> Result<ProjectReport> {
    let _guard = store.lock("projection")?;
    let _settings = store.lock("settings")?;
    let mut config = store.load_config()?;
    target.path = validate_target(store, registry, &target.path)?;
    let path = &target.path;
    let before = read_optional(path)?.unwrap_or_default();
    if expected_raw.is_some_and(|text| text != before) {
        return Err(error(
            "File changed since preview. Reload and review again.",
        ));
    }
    check_fence(&before)?;
    let key = backup_bucket_key(path);
    let id = key.replacen("agent-files-", "project-", 1);
    if before.contains("<!-- pcontext:start")
        && !before.contains(&format!("<!-- pcontext:start binding=\"{id}\""))
    {
        return Err(error(
            "This file contains a different managed block. Review it before applying.",
        ));
    }
    let (after, resolved_scenes, estimated_tokens, omitted_items) = if action
        == ProjectAction::Detach
    {
        if !config.projects.iter().any(|p| p.path == *path) {
            return Err(error("No PContext project binding for this file"));
        }
        (remove_managed_fence(&before).0, vec![], 0, 0)
    } else {
        store.validate_scenes(&target.scenes)?;
        let mut binding = HarnessBinding::new("project", target.scenes.clone(), VaultAccess::Deny);
        binding.write_policy = WritePolicy::ReadOnly;
        binding.projection.mcp = false;
        binding.projection.skills = false;
        target.max_tokens = target.max_tokens.clamp(200, 16_000);
        binding.projection.max_static_tokens = target.max_tokens;
        let loaded;
        let view = match snapshot {
            Some(view) => view,
            None => {
                loaded = pcontext_core::CompilationSnapshot::load(store)?;
                &loaded
            }
        };
        let c = view.compile_with_handwritten(&binding, &remove_managed_fence(&before).0)?;
        let after = upsert_managed_fence(&before, &id, &c.resolved_scenes, &c.static_markdown);
        check_fence(&after)?;
        (
            after,
            c.resolved_scenes,
            c.estimated_tokens,
            c.omitted_items,
        )
    };
    let diff = compute_unified_diff(&before, &after);
    let mut backup = None;
    if action != ProjectAction::Preview {
        let existed = path.exists();
        if diff.changed {
            if read_optional(path)?.unwrap_or_default() != before {
                return Err(error("The file has changed. Reload before applying."));
            }
            backup = backup_file(path, &store.backups_dir(), &key)?;
            if action == ProjectAction::Detach && after.is_empty() {
                fs::remove_file(path)?;
            } else {
                write_atomic(path, &after)?;
            }
        }
        config.projects.retain(|p| p.path != *path);
        if action == ProjectAction::Apply {
            config.projects.push(target.clone());
        }
        config.projects.sort_by(|a, b| a.path.cmp(&b.path));
        if let Err(e) = store.save_config(&config) {
            if diff.changed {
                if existed {
                    write_atomic(path, &before)?;
                } else if path.exists() {
                    fs::remove_file(path)?;
                }
            }
            return Err(e.into());
        }
    }
    Ok(ProjectReport {
        path: path.clone(),
        resolved_scenes,
        estimated_tokens,
        omitted_items,
        diff,
        backup,
    })
}

pub fn sync_projects(
    store: &PContextStore,
    registry: &AdapterRegistry,
    done: &mut Vec<String>,
    errors: &mut Vec<String>,
) -> Result<()> {
    for target in store.load_config()?.projects {
        let name = format!("project:{}", target.path.display());
        if !target.path.is_file() {
            errors.push(format!(
                "{name}: missing file. Preview before re-creating it."
            ));
            continue;
        }
        match project(store, registry, target, ProjectAction::Apply, None) {
            Ok(_) => done.push(name),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    Ok(())
}
