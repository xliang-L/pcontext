//! Local duplicate detection and explicit, reversible review decisions.
use crate::{CandidateStatus, ContextItem, ContextKind, InboxCandidate, ItemStatus, Priority};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewAction {
    #[default]
    Create,
    Update,
    Supersede,
}

#[derive(Default, Debug, Deserialize)]
pub struct ReviewEdit {
    pub trigger: Option<String>,
    pub rationale: Option<String>,
    pub except: Option<String>,
    #[serde(default)]
    pub share_across_projects: bool,
    pub project_dir: Option<std::path::PathBuf>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub scenes: Option<Vec<String>>,
    pub kind: Option<ContextKind>,
    pub priority: Option<Priority>,
    pub promote_as_skill: Option<String>,
    #[serde(default)]
    pub action: ReviewAction,
    pub target_id: Option<String>,
    pub expected_updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct Suggestion<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub kind: ContextKind,
    pub scenes: &'a [String],
    pub updated_at: DateTime<Utc>,
    pub similarity: usize,
}

pub fn content_key(kind: ContextKind, body: &str, scenes: &[String]) -> String {
    let mut sc = scenes.to_vec();
    sc.sort();
    sc.dedup();
    format!(
        "{kind}|{}|{}",
        sc.join(","),
        body.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(['。', '.'])
    )
}

fn bigrams(text: &str) -> HashSet<(char, char)> {
    let chars: Vec<_> = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .take(1000)
        .collect();
    chars.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Similarity is only a suggestion. Nothing can replace a prior item without a human decision.
pub fn suggestions<'a>(
    pending: &[InboxCandidate],
    existing: &'a [ContextItem],
) -> BTreeMap<String, Suggestion<'a>> {
    let active: Vec<_> = existing
        .iter()
        .filter(|e| e.status == ItemStatus::Active)
        .map(|e| (e, bigrams(&e.body)))
        .collect();
    let mut matches = BTreeMap::new();
    for cand in pending.iter().filter(|c| {
        c.status == CandidateStatus::Pending && !c.is_vault_hint && c.skill_name.is_none()
    }) {
        let parts = bigrams(&cand.body);
        let best = active
            .iter()
            .filter(|(e, _)| {
                e.guidance.scope() == cand.guidance.scope()
                    && e.kind == cand.kind
                    && e.scenes.iter().any(|s| cand.scenes.contains(s))
            })
            .filter_map(|(e, other)| {
                let overlap = parts.intersection(other).count();
                let score = 200 * overlap / (parts.len() + other.len()).max(1);
                let same_title = cand.title.trim().eq_ignore_ascii_case(e.title.trim());
                if !same_title && (overlap < 4 || score < 56) {
                    return None;
                }
                Some((same_title, score, *e))
            })
            .max_by_key(|(title, score, _)| (*title, *score));
        if let Some((_, similarity, old)) = best {
            matches.insert(
                cand.id.clone(),
                Suggestion {
                    id: &old.id,
                    title: &old.title,
                    body: &old.body,
                    kind: old.kind,
                    scenes: &old.scenes,
                    updated_at: old.updated_at,
                    similarity,
                },
            );
        }
    }
    matches
}

/// Leave room for the source prefix without throwing away the distinguishing hash
/// at the end of a long or mixed-language title.
pub fn candidate_id(prefix: &str, title: &str) -> String {
    let full = format!("{prefix}-{}", crate::slugify(title));
    if full.len() > 64 {
        disambiguate_id(&full, title)
    } else {
        full
    }
}

/// Preserve both suggestions when two different bodies would otherwise map to one slug.
pub fn disambiguate_id(original: &str, body: &str) -> String {
    let hash = body.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!(
        "{}-{hash:016x}",
        original.chars().take(46).collect::<String>()
    )
}

/// Exact duplicate suppression is scoped to kind, scene set and normalized content. A
/// paraphrase or a changed instruction stays available for review, even under the same title.
pub struct Seen {
    ids: HashSet<String>,
    skills: HashSet<String>,
    contents: HashSet<String>,
}
impl Seen {
    pub fn load(store: &crate::PContextStore) -> crate::Result<Self> {
        let mut seen = Self {
            ids: HashSet::new(),
            skills: store.list_skills()?.into_iter().map(|s| s.name).collect(),
            contents: HashSet::new(),
        };
        for item in store.list_context_items(None)? {
            seen.ids.insert(item.id);
            seen.contents.insert(Self::scoped_key(
                &item.guidance,
                content_key(item.kind, &item.body, &item.scenes),
            ));
        }
        for candidate in store.list_inbox(false)? {
            seen.contents.insert(Self::key(&candidate));
            if candidate.status == CandidateStatus::Pending {
                if let Some(slug) = candidate.skill_name {
                    seen.skills.insert(slug);
                }
            }
            seen.ids.insert(candidate.id);
        }
        Ok(seen)
    }
    fn scoped_key(g: &crate::Guidance, key: String) -> String {
        // Identical actions can have different exceptions or apply to different tasks.
        format!(
            "{}\0{}\0{}\0{}",
            g.scope(),
            g.trigger.trim(),
            g.except.trim(),
            key
        )
    }
    fn key(candidate: &InboxCandidate) -> String {
        if candidate.is_vault_hint {
            return format!("hint:{}", candidate.id);
        }
        let key = Self::scoped_key(
            &candidate.guidance,
            content_key(candidate.kind, &candidate.body, &candidate.scenes),
        );
        if candidate.skill_name.is_some() {
            format!("skill:{key}")
        } else {
            key
        }
    }
    pub fn reserve(&mut self, candidate: &mut InboxCandidate) -> bool {
        let key = Self::key(candidate);
        if !self.contents.insert(key.clone()) {
            return false;
        }
        if self.ids.contains(&candidate.id) {
            candidate.id = disambiguate_id(&candidate.id, &key);
        }
        if let Some(slug) = &mut candidate.skill_name {
            if self.skills.contains(slug) {
                *slug = disambiguate_id(slug, &key);
            }
            if !self.skills.insert(slug.clone()) {
                return false;
            }
        }
        self.ids.insert(candidate.id.clone())
    }
}
