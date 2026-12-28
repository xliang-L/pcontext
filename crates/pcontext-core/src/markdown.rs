use std::path::Path;

use serde::Deserialize;

use crate::error::{CoreError, Result};
use crate::model::{ContextItem, SkillMeta};

/// Split a Markdown file with YAML frontmatter (`--- ... ---`) into (yaml, body).
pub fn split_frontmatter<'a>(raw: &'a str, path: &Path) -> Result<(&'a str, &'a str)> {
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let rest = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
        .ok_or_else(|| CoreError::InvalidFrontmatter {
            path: path.display().to_string(),
            reason: "missing opening `---` YAML frontmatter delimiter".to_string(),
        })?;

    if let Some(pos) = rest.find("\n---") {
        let yaml = &rest[..pos];
        let after = &rest[pos + 4..];
        let body = after
            .strip_prefix("\r\n")
            .or_else(|| after.strip_prefix('\n'))
            .unwrap_or(after);
        Ok((yaml, body.trim()))
    } else {
        Err(CoreError::InvalidFrontmatter {
            path: path.display().to_string(),
            reason: "missing closing `---` YAML frontmatter delimiter".to_string(),
        })
    }
}

pub fn parse_context_item(raw: &str, path: &Path) -> Result<ContextItem> {
    let (yaml, body) = split_frontmatter(raw, path)?;
    let mut item: ContextItem = serde_yaml::from_str(yaml)?;
    item.body = body.to_string();
    Ok(item)
}

pub fn render_context_item(item: &ContextItem) -> Result<String> {
    let yaml = serde_yaml::to_string(item)?;
    let yaml_trimmed = yaml.trim_end();
    Ok(format!(
        "---\n{yaml_trimmed}\n---\n\n{}\n",
        item.body.trim()
    ))
}

#[derive(Debug, Deserialize)]
struct SkillFrontmatter {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    scenes: Option<Vec<String>>,
    #[serde(default)]
    metadata: Option<SkillExtraMetadata>,
}

#[derive(Debug, Deserialize)]
struct SkillExtraMetadata {
    #[serde(default)]
    scenes: Option<Vec<String>>,
}

/// Parse a SKILL.md file into `SkillMeta`. Supports both top-level `scenes:` and `metadata.scenes:`.
/// Falls back to `["core"]` if no explicit scenes are declared so standard SKILL.md bundles work out of the box.
pub fn parse_skill_md(raw: &str, dir: &Path, skill_md_path: &Path) -> Result<SkillMeta> {
    let fallback_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unnamed-skill")
        .to_string();

    if let Ok((yaml, _body)) = split_frontmatter(raw, skill_md_path) {
        let fm: SkillFrontmatter = serde_yaml::from_str(yaml)?;
        let scenes = fm
            .scenes
            .or_else(|| fm.metadata.and_then(|m| m.scenes))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| vec!["core".to_string()]);
        Ok(SkillMeta {
            name: fm
                .name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback_name),
            description: fm.description.unwrap_or_default(),
            scenes,
            dir: dir.to_path_buf(),
            skill_md_path: skill_md_path.to_path_buf(),
        })
    } else {
        Ok(SkillMeta {
            name: fallback_name,
            description: String::new(),
            scenes: vec!["core".to_string()],
            dir: dir.to_path_buf(),
            skill_md_path: skill_md_path.to_path_buf(),
        })
    }
}
