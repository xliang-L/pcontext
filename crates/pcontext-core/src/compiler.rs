use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::model::{ContextKind, HarnessBinding, ItemStatus, Scene, SkillMeta};
use crate::store::PContextStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledContext {
    pub harness: String,
    pub resolved_scenes: Vec<String>,
    pub static_markdown: String,
    pub skills: Vec<SkillMeta>,
    pub estimated_tokens: usize,
    pub included_items: usize,
    pub omitted_items: usize,
    /// Deterministic fingerprint over resolved scenes, compiled markdown, and mounted skills.
    pub content_fingerprint: String,
}

/// Multilingual token estimator:
/// - CJK ideographs / fullwidth punctuation: ~1.5 tokens per character
/// - Other non-ASCII Unicode characters: ~1.0 token per character
/// - ASCII characters: ~0.25 tokens per character
pub fn estimate_tokens(text: &str) -> usize {
    let mut quarter_tokens: usize = 0;
    for ch in text.chars() {
        if ch.is_ascii() {
            quarter_tokens += 1;
        } else if is_cjk_char(ch) {
            quarter_tokens += 6;
        } else {
            quarter_tokens += 4;
        }
    }
    quarter_tokens.div_ceil(4)
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303F // CJK symbols & punctuation
            | 0x3040..=0x30FF // Hiragana / Katakana
            | 0x3400..=0x4DBF // CJK Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF00..=0xFFEF // Halfwidth and Fullwidth Forms
    )
}

fn fingerprint_projection(scenes: &[String], md: &str, skills: &[SkillMeta]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    for sc in scenes {
        feed(sc.as_bytes());
        feed(b",");
    }
    feed(b"\0");
    feed(md.as_bytes());
    feed(b"\0");
    let mut skill_names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
    skill_names.sort_unstable();
    for name in skill_names {
        feed(name.as_bytes());
        feed(b";");
    }
    format!("{hash:016x}")
}

/// Resolve scene inheritance DAG into a deterministic, deduplicated list (parents before children).
pub fn resolve_scenes(store: &PContextStore, requested: &[String]) -> Result<Vec<String>> {
    let all_scenes: HashMap<String, Scene> = store
        .list_scenes()?
        .into_iter()
        .map(|s| (s.id.clone(), s))
        .collect();

    let mut visited = HashSet::new();
    let mut visiting = HashSet::new();
    let mut order = Vec::new();

    fn visit(
        id: &str,
        all: &HashMap<String, Scene>,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_string()) {
            return Err(CoreError::CycleDetected(id.to_string()));
        }
        let scene = all
            .get(id)
            .ok_or_else(|| CoreError::SceneNotFound(id.to_string()))?;
        for parent in &scene.inherits {
            visit(parent, all, visiting, visited, order)?;
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        order.push(id.to_string());
        Ok(())
    }

    for id in requested {
        visit(id, &all_scenes, &mut visiting, &mut visited, &mut order)?;
    }

    Ok(order)
}

/// Compile a token-budgeted static projection and scene-filtered skill list for a HarnessBinding.
pub fn compile_for_binding(
    store: &PContextStore,
    binding: &HarnessBinding,
) -> Result<CompiledContext> {
    let resolved_scenes = resolve_scenes(store, &binding.scenes)?;
    let scene_set: HashSet<&str> = resolved_scenes.iter().map(|s| s.as_str()).collect();

    let all_items = store.list_context_items(None)?;
    let mut methodologies = Vec::new();
    let mut memories = Vec::new();

    for item in all_items {
        if item.status != ItemStatus::Active {
            continue;
        }
        if !item.scenes.iter().any(|s| scene_set.contains(s.as_str())) {
            continue;
        }
        match item.kind {
            ContextKind::Methodology => methodologies.push(item),
            ContextKind::Memory => memories.push(item),
        }
    }

    let skills: Vec<SkillMeta> = store
        .list_skills()?
        .into_iter()
        .filter(|s| s.scenes.iter().any(|sc| scene_set.contains(sc.as_str())))
        .collect();

    let max_tokens = binding.projection.max_static_tokens.max(120);
    let mut md = String::new();
    md.push_str("# Personal Context (Managed by PContext)\n\n");
    md.push_str(&format!(
        "- **Harness**: `{}`\n- **Mounted Scenes**: {}\n- **Vault Policy**: `{}`\n\n",
        binding.harness,
        resolved_scenes
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(", "),
        binding.vault.policy
    ));

    let footer = "\n## Progressive Disclosure (MCP)\nUse the `pcontext` MCP tools (`pcontext_search`, `pcontext_skill_list`, `pcontext_skill_load`, `pcontext_memory_propose`) to search deeper memories, load full skill bodies, or propose new reusable lessons for human review.\n";
    let header_and_footer_tokens = estimate_tokens(&md) + estimate_tokens(footer);
    let budget_for_body_tokens = max_tokens.saturating_sub(header_and_footer_tokens);

    let mut body_buf = String::new();
    let mut body_tokens = 0usize;
    let mut included_items = 0usize;
    let mut omitted_items = 0usize;

    if !methodologies.is_empty() {
        let sec_hdr = "## Personal Methodologies & Rules\n\n";
        let mut sec_buf = String::new();
        let mut sec_tokens = estimate_tokens(sec_hdr);
        let mut sec_added = 0usize;
        for item in &methodologies {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                condense_line(&item.body, 280)
            );
            let etok = estimate_tokens(&entry);
            if body_tokens + sec_tokens + etok <= budget_for_body_tokens {
                sec_buf.push_str(&entry);
                sec_tokens += etok;
                sec_added += 1;
                included_items += 1;
            } else {
                omitted_items += 1;
            }
        }
        if sec_added > 0 {
            body_buf.push_str(sec_hdr);
            body_buf.push_str(&sec_buf);
            body_buf.push('\n');
            body_tokens += sec_tokens;
        }
    }

    if !memories.is_empty() {
        let sec_hdr = "## Long-Term Context & Profile\n\n";
        let mut sec_buf = String::new();
        let mut sec_tokens = estimate_tokens(sec_hdr);
        let mut sec_added = 0usize;
        for item in &memories {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                condense_line(&item.body, 220)
            );
            let etok = estimate_tokens(&entry);
            if body_tokens + sec_tokens + etok <= budget_for_body_tokens {
                sec_buf.push_str(&entry);
                sec_tokens += etok;
                sec_added += 1;
                included_items += 1;
            } else {
                omitted_items += 1;
            }
        }
        if sec_added > 0 {
            body_buf.push_str(sec_hdr);
            body_buf.push_str(&sec_buf);
            body_buf.push('\n');
            body_tokens += sec_tokens;
        }
    }

    if !skills.is_empty() {
        let mut skill_sec = String::from("## Mounted Skills Catalog\n\n");
        for s in &skills {
            let desc = if s.description.is_empty() {
                "No description".to_string()
            } else {
                condense_line(&s.description, 140)
            };
            skill_sec.push_str(&format!(
                "- `{}` ({}): {}\n",
                s.name,
                s.scenes.join(", "),
                desc
            ));
        }
        let skill_tokens = estimate_tokens(&skill_sec);
        if body_tokens + skill_tokens <= budget_for_body_tokens {
            body_buf.push_str(&skill_sec);
        }
    }

    if omitted_items > 0 {
        body_buf.push_str(&format!(
            "\n_({omitted_items} additional items deferred to on-demand `pcontext_search` to respect the static token budget.)_\n"
        ));
    }

    md.push_str(&body_buf);
    md.push_str(footer);

    let estimated_tokens = estimate_tokens(&md);
    let content_fingerprint = fingerprint_projection(&resolved_scenes, &md, &skills);
    Ok(CompiledContext {
        harness: binding.harness.clone(),
        resolved_scenes,
        static_markdown: md,
        skills,
        estimated_tokens,
        included_items,
        omitted_items,
        content_fingerprint,
    })
}

fn condense_line(s: &str, max_chars: usize) -> String {
    let single: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}
