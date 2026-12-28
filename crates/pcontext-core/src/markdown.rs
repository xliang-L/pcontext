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
    pcontext: crate::Guidance,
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
        fm.pcontext.validate()?;
        Ok(SkillMeta {
            guidance: fm.pcontext,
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
            guidance: Default::default(),
            name: fallback_name,
            description: String::new(),
            scenes: vec!["core".to_string()],
            dir: dir.to_path_buf(),
            skill_md_path: skill_md_path.to_path_buf(),
        })
    }
}

/// Retain extension fields (e.g. allowed-tools, metadata, license) when editing a skill.
pub fn render_skill_md(
    old: Option<&str>,
    name: &str,
    description: &str,
    scenes: &[String],
    body: &str,
) -> Result<String> {
    let mut fields = match old.and_then(|raw| split_frontmatter(raw, Path::new("SKILL.md")).ok()) {
        Some((yaml, _)) => serde_yaml::from_str::<serde_yaml::Mapping>(yaml)?,
        None => serde_yaml::Mapping::new(),
    };
    fields.insert("name".into(), name.into());
    fields.insert("description".into(), description.into());
    fields.insert("scenes".into(), serde_yaml::to_value(scenes)?);
    let yaml = serde_yaml::to_string(&fields)?;
    Ok(format!("---\n{}---\n\n{}\n", yaml, body.trim()))
}

pub(crate) fn with_guidance(raw: &str, path: &Path, guidance: &crate::Guidance) -> Result<String> {
    let (mut fields, body) = match split_frontmatter(raw, path) {
        Ok((header, body)) => (serde_yaml::from_str::<serde_yaml::Mapping>(header)?, body),
        Err(_) => (serde_yaml::Mapping::new(), raw),
    };
    fields.insert("pcontext".into(), serde_yaml::to_value(guidance)?);
    Ok(format!(
        "---\n{}---\n\n{}\n",
        serde_yaml::to_string(&fields)?,
        body.trim()
    ))
}
