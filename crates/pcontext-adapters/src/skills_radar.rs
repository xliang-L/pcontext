use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use pcontext_core::markdown::{parse_skill_md, render_skill_md, split_frontmatter};
use pcontext_core::{slugify, PContextStore};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::{AdapterError, Result};
use crate::registry::AdapterRegistry;
use crate::surgical::{expand_home, is_managed_skill_link};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredExternalSkill {
    pub name: String,
    pub description: String,
    pub source_harness: String,
    pub source_dir: PathBuf,
    pub display_path: String,
    pub already_in_pcontext: bool,
    pub is_pcontext_symlink: bool,
    pub can_take_over: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdoptSkillsReport {
    pub adopted: Vec<String>,
    pub skipped: Vec<String>,
    pub linked: Vec<PathBuf>,
    pub backups: Vec<PathBuf>,
}

/// Scan existing skill directories across all installed harnesses (plus shared `~/.agents/skills`)
/// so users can adopt their pre-existing skills into PContext in 1 click without cold-start friction.
pub fn scan_external_skills(
    store: &PContextStore,
    registry: &AdapterRegistry,
    home_dir: &Path,
) -> Vec<DiscoveredExternalSkill> {
    let canonical_names: HashSet<String> = store
        .list_skills()
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.name)
        .collect();
    let pcontext_skills_root = store.skills_dir();

    let mut roots: Vec<(String, PathBuf)> = Vec::new();
    for det in registry.detect_all() {
        if let Ok(spec) = registry.get(&det.id) {
            if let Some(ref skills_spec) = spec.skills {
                roots.push((spec.id.clone(), expand_home(&skills_spec.dir, home_dir)));
            }
        }
    }
    // Also scan shared cross-agent skills folder (~/.agents/skills)
    roots.push(("shared-agents".to_string(), home_dir.join(".agents/skills")));

    let mut discovered: Vec<DiscoveredExternalSkill> = Vec::new();
    let mut sources: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    let canonical_root = pcontext_skills_root
        .canonicalize()
        .unwrap_or_else(|_| pcontext_skills_root.clone());

    for (harness_id, skills_dir) in roots {
        let Ok(entries) = fs::read_dir(&skills_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir_path = entry.path();
            let Ok(canon) = dir_path.canonicalize() else {
                continue;
            };
            if canon.starts_with(&canonical_root)
                || canonical_root.starts_with(&canon)
                || is_managed_skill_link(&dir_path, &pcontext_skills_root)
                || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            let skill_md = dir_path.join("SKILL.md");
            if skill_md.is_symlink() || !skill_md.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&skill_md) else {
                continue;
            };
            // Skip PContext's own generated `pcontext-core` skill bundle (e.g. inside ~/.dsh/skills)
            if crate::surgical::managed_bundle_scenes(&raw).is_some() {
                continue;
            }
            let Ok(meta) = parse_skill_md(&raw, &dir_path, &skill_md) else {
                continue;
            };

            // Deduplicate identical skills installed/symlinked across multiple harnesses
            if let Some(&idx) = sources.get(&canon) {
                let existing = &mut discovered[idx];
                if !existing.source_harness.split(", ").any(|h| h == harness_id) {
                    existing.source_harness.push_str(", ");
                    existing.source_harness.push_str(&harness_id);
                }
                continue;
            }
            let display_path = dir_path
                .strip_prefix(home_dir)
                .map(|r| format!("~/{}", r.display()))
                .unwrap_or_else(|_| dir_path.display().to_string());

            sources.insert(canon, discovered.len());
            discovered.push(DiscoveredExternalSkill {
                can_take_over: can_take_over(&dir_path, &skill_id(&meta.name)),
                already_in_pcontext: canonical_names.contains(&skill_id(&meta.name)),
                name: meta.name,
                description: meta.description,
                source_harness: harness_id.clone(),
                source_dir: dir_path,
                display_path,
                is_pcontext_symlink: false,
            });
        }
    }

    discovered.sort_by(|a, b| {
        a.already_in_pcontext
            .cmp(&b.already_in_pcontext)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.source_dir.cmp(&b.source_dir))
    });
    discovered
}

/// Safely copy selected external skill directories into `~/.pcontext/skills/<slug>/`
/// and stamp their YAML frontmatter with the chosen `scenes` (never mutates original files).
pub fn adopt_external_skills(
    store: &PContextStore,
    registry: &AdapterRegistry,
    home_dir: &Path,
    selections: &[(PathBuf, Vec<String>)],
) -> Result<AdoptSkillsReport> {
    adopt_external_skills_with_options(store, registry, home_dir, selections, false)
}

pub fn adopt_external_skills_with_options(
    store: &PContextStore,
    registry: &AdapterRegistry,
    home_dir: &Path,
    selections: &[(PathBuf, Vec<String>)],
    overwrite: bool,
) -> Result<AdoptSkillsReport> {
    adopt_skills(store, registry, home_dir, selections, overwrite, false)
}

fn skill_id(name: &str) -> String {
    if pcontext_core::validate_id(name).is_ok() {
        name.to_string()
    } else {
        slugify(name)
    }
}

fn invalid(msg: impl Into<String>) -> AdapterError {
    AdapterError::InvalidConfig("adopt-skill".into(), msg.into())
}

fn can_take_over(source: &Path, name: &str) -> bool {
    !source.is_symlink() && source.file_name().is_some_and(|n| n == name)
}

/// Copy by default. Explicit takeover backs up the source and replaces it with a link.
/// Re-use an existing canonical bundle unless overwrite was explicitly chosen.
pub fn adopt_skills(
    store: &PContextStore,
    registry: &AdapterRegistry,
    home_dir: &Path,
    selections: &[(PathBuf, Vec<String>)],
    overwrite: bool,
    take_over: bool,
) -> Result<AdoptSkillsReport> {
    let mut op = pcontext_core::operations::Operation::start(
        store,
        if take_over { "takeover" } else { "adopt" },
    );
    let _lock = store.lock("skills")?;
    let root = store.skills_dir().canonicalize()?;
    let allowed: HashSet<_> = scan_external_skills(store, registry, home_dir)
        .into_iter()
        .map(|s| s.source_dir)
        .collect();
    let mut targets = HashSet::new();
    let mut prepared = Vec::new();
    let mut report = AdoptSkillsReport {
        adopted: vec![],
        skipped: vec![],
        linked: vec![],
        backups: vec![],
    };
    // Preflight the whole selection. Order must never silently pick a winner for two different
    // directories that happen to declare the same name.
    for (source, scenes) in selections {
        if !allowed.contains(source) {
            return Err(invalid(format!(
                "Unknown or managed skill source: {}",
                source.display()
            )));
        }
        let src = source.canonicalize()?;
        if src.starts_with(&root) || root.starts_with(&src) {
            return Err(invalid("Cannot import a managed directory into itself"));
        }
        let md_path = src.join("SKILL.md");
        if md_path.is_symlink() {
            return Err(invalid("SKILL.md must be a regular file"));
        }
        let raw = fs::read_to_string(&md_path)?;
        let meta = parse_skill_md(&raw, source, &md_path)?;
        let name = skill_id(&meta.name);
        let dest = root.join(&name);
        if dest.is_symlink() || (dest.exists() && !dest.join("SKILL.md").is_file()) {
            return Err(invalid(format!(
                "Unmanaged destination: {}",
                dest.display()
            )));
        }
        // Keep external links in place. A copy is a separate explicit action.
        if (take_over && !can_take_over(source, &name))
            || (dest.exists() && !overwrite && !take_over)
        {
            report.skipped.push(name);
            continue;
        }
        if !targets.insert(dest.clone()) && (overwrite || !dest.exists()) {
            return Err(invalid(format!(
                "Multiple sources for {name}. Choose one source to import first."
            )));
        }
        let scenes = if scenes.is_empty() {
            vec!["core".into()]
        } else {
            scenes.clone()
        };
        store.validate_scenes(&scenes)?;
        let stage = if overwrite || !dest.exists() {
            let stage = tempfile::Builder::new()
                .prefix(".import-")
                .tempdir_in(&root)?;
            copy_dir_recursive(&src, stage.path())?;
            let body = split_frontmatter(&raw, &md_path)
                .map(|(_, body)| body)
                .unwrap_or(&raw);
            let patched = render_skill_md(Some(&raw), &name, &meta.description, &scenes, body)?;
            parse_skill_md(&patched, stage.path(), &md_path)?;
            pcontext_core::files::write_atomic(&stage.path().join("SKILL.md"), patched)?;
            Some(stage)
        } else {
            None
        };
        if take_over && original_path(&root, source)?.exists() {
            return Err(invalid(
                "A previous source backup exists. Release that takeover before retrying.",
            ));
        }
        prepared.push((source, src, name, dest, stage));
    }

    for (source, src, name, dest, stage) in prepared {
        if source.canonicalize()? != src
            || dest.is_symlink()
            || (take_over && !can_take_over(source, &name))
        {
            return Err(invalid("Source or destination changed. Rescan and retry."));
        }
        if let Some(stage) = stage {
            let backup = if dest.exists() {
                if !overwrite {
                    return Err(invalid("Destination changed during import"));
                }
                let dir = store.backups_dir().join("skills");
                fs::create_dir_all(&dir)?;
                let path = dir.join(format!(
                    "{}-{}",
                    name,
                    chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                ));
                fs::rename(&dest, &path)?;
                Some(path)
            } else {
                None
            };
            if let Err(e) = fs::rename(stage.path(), &dest) {
                if let Some(old) = backup {
                    fs::rename(old, &dest)?;
                }
                return Err(e.into());
            }
            report.backups.extend(backup);
            report.adopted.push(name);
        }
        if take_over {
            let original = original_path(&root, source)?;
            fs::create_dir_all(original.parent().unwrap())?;
            fs::rename(source, &original)?;
            if let Err(e) = crate::surgical::create_dir_symlink(&dest, source) {
                fs::rename(&original, source)?;
                return Err(e.into());
            }
            report.backups.push(original);
            report.linked.push(source.clone());
        }
    }
    op.finish(
        !report.skipped.is_empty(),
        &[
            ("imported", report.adopted.len()),
            ("linked", report.linked.len()),
            ("skipped", report.skipped.len()),
        ],
    );
    Ok(report)
}

pub(crate) fn original_path(root: &Path, source: &Path) -> Result<PathBuf> {
    let parent = source
        .parent()
        .ok_or_else(|| invalid("Invalid skill source"))?
        .canonicalize()?;
    let name = source
        .file_name()
        .ok_or_else(|| invalid("Missing skill name"))?;
    let key = crate::discovery::backup_bucket_key(&parent.join(name));
    Ok(root
        .canonicalize()?
        .parent()
        .ok_or_else(|| invalid("Invalid root"))?
        .join("runtime/backups/skill-sources")
        .join(key)
        .join(name))
}

/// A normal re-projection or detach must not strand a user's previous skill.
pub(crate) fn unlink_or_restore(root: &Path, source: &Path) -> Result<bool> {
    if !is_managed_skill_link(source, root) {
        return Err(invalid("Source is no longer a managed link"));
    }
    let original = original_path(root, source)?;
    let old_link = fs::read_link(source)?;
    crate::surgical::remove_dir_link(source)?;
    if original.is_dir() {
        if let Err(e) = fs::rename(&original, source) {
            crate::surgical::create_dir_symlink(&old_link, source)?;
            return Err(e.into());
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn release_skill(store: &PContextStore, source: &Path) -> Result<()> {
    let _lock = store.lock("skills")?;
    if !original_path(&store.skills_dir(), source)?.is_dir() {
        return Err(invalid("No saved original for this source"));
    }
    unlink_or_restore(&store.skills_dir(), source)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    for entry in WalkDir::new(src).min_depth(1) {
        let entry = entry.map_err(std::io::Error::other)?;
        let target = dst.join(
            entry
                .path()
                .strip_prefix(src)
                .map_err(std::io::Error::other)?,
        );
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            fs::copy(entry.path(), &target)?;
        } else {
            return Err(invalid(format!(
                "Unsupported link or special file: {}. Nothing was replaced.",
                entry.path().display()
            )));
        }
    }
    Ok(())
}
