//! Durable rule metadata. No absolute project paths, tool transcripts, or raw session IDs.
use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectScope {
    pub id: String,
    pub name: String,
}

pub const UNASSIGNED: &str = "Unassigned / 待指定";

pub fn fingerprint(value: &[u8]) -> String {
    let digest = Sha256::digest(value);
    digest[..16].iter().map(|x| format!("{x:02x}")).collect()
}

// Do not execute Git or load repository configuration on the prompt path.
// A linked worktree must have a reciprocal link from the common repository.
fn worktree_common(file: &Path) -> Option<PathBuf> {
    let read = |path: &Path| {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > 8192 {
            return None;
        }
        std::fs::read_to_string(path).ok()
    };
    let dir = file
        .parent()?
        .join(read(file)?.trim().strip_prefix("gitdir: ")?)
        .canonicalize()
        .ok()?;
    if dir
        .join(read(&dir.join("gitdir"))?.trim())
        .canonicalize()
        .ok()?
        != file
    {
        return None;
    }
    let common = dir
        .join(read(&dir.join("commondir"))?.trim())
        .canonicalize()
        .ok()?;
    if !common.ends_with(".git") || dir.parent()? != common.join("worktrees") {
        return None;
    }
    common.parent().map(Path::to_owned)
}

impl ProjectScope {
    pub fn at(cwd: &Path) -> Option<Self> {
        if !cwd.is_absolute() {
            return None;
        }
        let here = cwd.canonicalize().ok()?;
        if !here.is_dir() {
            return None;
        }
        let mut root = here.clone();
        for path in here.ancestors() {
            let marker = path.join(".git");
            if let Ok(meta) = marker.symlink_metadata() {
                root = if meta.is_file() {
                    worktree_common(&marker).unwrap_or_else(|| path.to_owned())
                } else {
                    path.to_owned()
                };
                break;
            }
        }
        let name = root.file_name()?.to_string_lossy();
        let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
        Some(Self {
            id: fingerprint(root.as_os_str().as_encoded_bytes()),
            name: if name.is_empty() || crate::scrubber::validate_plaintext(&[&name]).is_err() {
                "project".into()
            } else {
                name
            },
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guidance {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub trigger: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rationale: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub except: String,
    /// Alternative task phrasings from the distiller. Used only to rank, not as instructions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectScope>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// Only local inbox references. Original quotes stay out of instructions and skills.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub review_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub replaces: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reviewed: bool,
}

impl Guidance {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn scope(&self) -> &str {
        self.project.as_ref().map_or("", |p| p.id.as_str())
    }
    pub fn applies(&self, project: Option<&ProjectScope>) -> bool {
        self.project
            .as_ref()
            .is_none_or(|p| project.is_some_and(|x| x.id == p.id))
    }
    pub fn validate(&self) -> Result<()> {
        let mut fields = vec![
            self.trigger.as_str(),
            &self.rationale,
            &self.except,
            &self.session,
            &self.origin,
        ];
        for id in [&self.review_id, &self.replaces] {
            if !id.is_empty() {
                crate::validate_id(id)?;
            }
        }
        if let Some(p) = &self.project {
            if p.id.len() != 32
                || !p.id.bytes().all(|b| b.is_ascii_hexdigit())
                || p.name.chars().count() > 80
                || p.name.trim().is_empty()
            {
                return Err(CoreError::Conflict("Invalid project identity".into()));
            }
            fields.push(&p.name);
        }
        fields.extend(self.cues.iter().map(String::as_str));
        if self.cues.len() > 6
            || self.cues.iter().any(|s| s.chars().count() > 100)
            || fields.iter().any(|s| {
                s.chars().count() > 400
                    || s.chars().any(char::is_control)
                    || s.contains("<REDACTED:")
                    || s.contains("<!-- pcontext:")
            })
        {
            return Err(CoreError::Conflict(
                "Invalid learning metadata / 经验说明无效或过长".into(),
            ));
        }
        crate::scrubber::validate_plaintext(&fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_follow_real_worktrees_and_separate_namesakes() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("a/web");
        let twin = root.path().join("b/web");
        let wt = root.path().join("feature");
        let meta = repo.join(".git/worktrees/feature");
        for p in [&meta, &twin.join(".git"), &wt, &repo.join("src")] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", meta.display())).unwrap();
        std::fs::write(meta.join("gitdir"), wt.join(".git").display().to_string()).unwrap();
        std::fs::write(meta.join("commondir"), "../..").unwrap();
        assert_ne!(ProjectScope::at(&repo), ProjectScope::at(&twin));
        assert_eq!(ProjectScope::at(&repo.join("src")), ProjectScope::at(&wt));
        std::fs::remove_file(meta.join("gitdir")).unwrap();
        assert_ne!(ProjectScope::at(&repo), ProjectScope::at(&wt));
    }
}
