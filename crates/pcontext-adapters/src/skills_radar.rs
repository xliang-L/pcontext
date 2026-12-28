use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use pcontext_core::markdown::{parse_skill_md, split_frontmatter};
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdoptSkillsReport {
    pub adopted: Vec<String>,
    pub skipped: Vec<String>,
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
    let mut seen_canon: HashSet<PathBuf> = HashSet::new();
    let mut name_to_idx: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    for (harness_id, skills_dir) in roots {
        let Ok(entries) = fs::read_dir(&skills_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir_path = entry.path();
            let canon = dir_path.canonicalize().unwrap_or_else(|_| dir_path.clone());
            let skill_md = dir_path.join("SKILL.md");
            if !skill_md.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&skill_md) else {
                continue;
            };
            // Skip PContext's own generated `pcontext-core` skill bundle (e.g. inside ~/.dsh/skills)
            if raw.contains("managed_by: pcontext") {
                continue;
            }
            let Ok(meta) = parse_skill_md(&raw, &dir_path, &skill_md) else {
                continue;
            };

            // Deduplicate identical skills installed/symlinked across multiple harnesses
            if let Some(&idx) = name_to_idx.get(&meta.name) {
                let existing = &mut discovered[idx];
                if !existing.source_harness.split(", ").any(|h| h == harness_id) {
                    existing.source_harness.push_str(", ");
                    existing.source_harness.push_str(&harness_id);
                }
                continue;
            }
            if !seen_canon.insert(canon) {
                continue;
            }

            let is_link = is_managed_skill_link(&dir_path, &pcontext_skills_root);
            let display_path = dir_path
                .strip_prefix(home_dir)
                .map(|r| format!("~/{}", r.display()))
                .unwrap_or_else(|_| dir_path.display().to_string());

            name_to_idx.insert(meta.name.clone(), discovered.len());
            discovered.push(DiscoveredExternalSkill {
                already_in_pcontext: canonical_names.contains(&meta.name),
                name: meta.name,
                description: meta.description,
                source_harness: harness_id.clone(),
                source_dir: dir_path,
                display_path,
                is_pcontext_symlink: is_link,
            });
        }
    }

    discovered.sort_by(|a, b| {
        a.already_in_pcontext
            .cmp(&b.already_in_pcontext)
            .then_with(|| a.name.cmp(&b.name))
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
    store.ensure_initialized()?;

    // Verify every source_dir came from an authorized discovered external skill directory
    let allowed_dirs: HashSet<PathBuf> = scan_external_skills(store, registry, home_dir)
        .into_iter()
        .map(|s| s.source_dir)
        .collect();

    let mut adopted = Vec::new();
    let mut skipped = Vec::new();

    for (src_dir, scenes) in selections {
        if !allowed_dirs.contains(src_dir) {
            return Err(AdapterError::InvalidConfig(
                "adopt-skill".into(),
                format!("unauthorized skill source path: {}", src_dir.display()),
            ));
        }
        let skill_md_src = src_dir.join("SKILL.md");
        let raw = fs::read_to_string(&skill_md_src)?;
        let meta = parse_skill_md(&raw, src_dir, &skill_md_src)?;
        let safe_name = slugify(&meta.name);
        let dst_dir = store.skills_dir().join(&safe_name);

        if dst_dir.exists() {
            if overwrite {
                fs::remove_dir_all(&dst_dir)?;
            } else {
                skipped.push(safe_name);
                continue;
            }
        }

        copy_dir_recursive(src_dir, &dst_dir)?;

        let target_scenes = if scenes.is_empty() {
            vec!["core".to_string()]
        } else {
            scenes.clone()
        };
        let patched_md =
            inject_scenes_frontmatter(&raw, &safe_name, &meta.description, &target_scenes);
        fs::write(dst_dir.join("SKILL.md"), patched_md)?;
        adopted.push(safe_name);
    }

    Ok(AdoptSkillsReport { adopted, skipped })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src).min_depth(1).max_depth(6) {
        let Ok(entry) = entry else { continue };
        let rel = entry.path().strip_prefix(src).unwrap_or(entry.path());
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn inject_scenes_frontmatter(raw: &str, name: &str, desc: &str, scenes: &[String]) -> String {
    let scenes_yaml = scenes
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(", ");

    if let Ok((yaml, body)) = split_frontmatter(raw, Path::new("SKILL.md")) {
        let filtered_yaml: Vec<&str> = yaml
            .lines()
            .filter(|l| !l.trim_start().starts_with("scenes:"))
            .collect();
        format!(
            "---\n{}\nscenes: [{scenes_yaml}]\n---\n\n{}\n",
            filtered_yaml.join("\n").trim(),
            body.trim()
        )
    } else {
        let escaped_desc = serde_yaml::to_string(desc)
            .unwrap_or_else(|_| format!("\"{desc}\""))
            .trim()
            .to_string();
        format!(
            "---\nname: {name}\ndescription: {escaped_desc}\nscenes: [{scenes_yaml}]\n---\n\n{}\n",
            raw.trim()
        )
    }
}
