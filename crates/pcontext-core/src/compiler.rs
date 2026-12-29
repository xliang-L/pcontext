use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::model::{ContextItem, ContextKind, HarnessBinding, ItemStatus, Scene, SkillMeta};
use crate::store::PContextStore;
use crate::{VaultAccess, WritePolicy};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledContext {
    pub harness: String,
    pub resolved_scenes: Vec<String>,
    #[serde(default)]
    pub vault_scope: crate::VaultScope,
    #[serde(default)]
    pub private_assets: crate::AssetDirectory,
    pub static_markdown: String,
    pub skills: Vec<SkillMeta>,
    pub estimated_tokens: usize,
    pub included_items: usize,
    /// Complete rules already present in the destination's hand-written section.
    #[serde(default)]
    pub existing_items: usize,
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

fn fingerprint_projection(scenes: &[String], md: &str, skills: &[SkillMeta]) -> Result<String> {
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
    for skill in skills {
        feed(skill.name.as_bytes());
        feed(b"\0");
        feed(&std::fs::read(&skill.skill_md_path)?);
        feed(b"\0");
    }
    Ok(format!("{hash:016x}"))
}

/// Keep the list in sync with the binding's MCP permissions.
fn mcp_instructions(
    binding: &HarnessBinding,
    access: VaultAccess,
    directory: &crate::AssetDirectory,
) -> String {
    if !binding.projection.mcp {
        return String::new();
    }
    let mut text = String::from("\n## On demand (MCP)\nUse `pcontext_search` for context and `pcontext_skill_list` / `pcontext_skill_load` for workflows.");
    if binding.write_policy == WritePolicy::Propose {
        text.push_str(" Suggest lessons for review with `pcontext_memory_propose`.");
    }
    text.push_str(&directory.instructions(binding, access));
    text.push('\n');
    text
}

/// Resolve scene inheritance DAG into a deterministic, deduplicated list (parents before children).
pub fn resolve_scenes(store: &PContextStore, requested: &[String]) -> Result<Vec<String>> {
    let all_scenes: HashMap<String, Scene> = store
        .list_scenes()?
        .into_iter()
        .map(|s| (s.id.clone(), s))
        .collect();

    resolve_graph(&all_scenes, requested)
}

pub(crate) fn resolve_graph(
    all_scenes: &HashMap<String, Scene>,
    requested: &[String],
) -> Result<Vec<String>> {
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
        visit(id, all_scenes, &mut visiting, &mut visited, &mut order)?;
    }

    Ok(order)
}

/// Read the library once per dashboard refresh, even for many bindings and projects.
/// The snapshot is deliberately scoped to the caller. A later request reads fresh files.
pub struct CompilationSnapshot {
    catalog: crate::catalog::Catalog,
    scenes: HashMap<String, Scene>,
    items: Vec<ContextItem>,
    skills: Vec<SkillMeta>,
}

impl CompilationSnapshot {
    pub fn load(store: &PContextStore) -> Result<Self> {
        Ok(Self {
            catalog: crate::catalog::Catalog::load(store),
            scenes: store
                .list_scenes()?
                .into_iter()
                .map(|s| (s.id.clone(), s))
                .collect(),
            items: store.list_context_items(None)?,
            skills: store.list_skills()?,
        })
    }

    pub fn scene_count(&self) -> usize {
        self.scenes.len()
    }
    pub fn skill_count(&self) -> usize {
        self.skills.len()
    }
    pub fn item_count(&self, kind: ContextKind, include_archived: bool) -> usize {
        self.items
            .iter()
            .filter(|item| {
                item.kind == kind && (include_archived || item.status == ItemStatus::Active)
            })
            .count()
    }

    pub fn compile(&self, binding: &HarnessBinding) -> Result<CompiledContext> {
        self.compile_with_handwritten(binding, "")
    }

    pub fn compile_with_handwritten(
        &self,
        binding: &HarnessBinding,
        handwritten: &str,
    ) -> Result<CompiledContext> {
        compile_snapshot(self, binding, handwritten)
    }
}

/// Compile a token-budgeted static projection and scene-filtered skill list for a HarnessBinding.
pub fn compile_for_binding(
    store: &PContextStore,
    binding: &HarnessBinding,
) -> Result<CompiledContext> {
    CompilationSnapshot::load(store)?.compile(binding)
}

fn compile_snapshot(
    snapshot: &CompilationSnapshot,
    binding: &HarnessBinding,
    handwritten: &str,
) -> Result<CompiledContext> {
    let resolved_scenes = resolve_graph(&snapshot.scenes, &binding.scenes)?;
    let vault_scope = crate::VaultScope::from_catalog(&snapshot.scenes, binding)?;
    let scene_set: HashSet<_> = resolved_scenes.iter().map(String::as_str).collect();
    let mut scene_budget: HashMap<_, _> = resolved_scenes
        .iter()
        .map(|id| (id.as_str(), snapshot.scenes[id].token_budget))
        .collect();
    // One copy per item. If it belongs to multiple mounted scenes, charge one eligible
    // budget in the declared order. Parent scenes never consume their child's allowance.
    let mut charge = |scenes: &[String], cost: usize| {
        for scene in scenes {
            if let Some(left) = scene_budget.get_mut(scene.as_str()) {
                if *left >= cost {
                    *left -= cost;
                    return true;
                }
            }
        }
        false
    };
    let mut methodologies = Vec::new();
    let mut memories = Vec::new();
    let mut existing_items = 0;
    // Match complete lines only. A substring like "deploy" in "never deploy"
    // must not suppress a rule. Keep case, indentation and exception clauses.
    let original = format!("\n{}\n", handwritten.replace("\r\n", "\n"));

    for item in &snapshot.items {
        // A project-scoped lesson must never appear in a global file, nor in a
        // different project's tracked instructions. It is delivered only at runtime.
        if item.guidance.paused
            || item.guidance.project.is_some()
            || (binding.recall
                && !item.guidance.trigger.is_empty()
                && item.priority > crate::Priority::High)
            || item.status != ItemStatus::Active
        {
            continue;
        }
        if !item.scenes.iter().any(|s| scene_set.contains(s.as_str())) {
            continue;
        }
        if !handwritten.is_empty()
            && item.guidance.trigger.is_empty()
            && item.guidance.except.is_empty()
        {
            let body = item.body.trim().replace("\r\n", "\n");
            if original.contains(&format!("\n{body}\n"))
                || (!body.contains('\n')
                    && ["- ", "* "]
                        .iter()
                        .any(|prefix| original.contains(&format!("\n{prefix}{body}\n"))))
            {
                existing_items += 1;
                continue;
            }
        }
        match item.kind {
            ContextKind::Methodology => methodologies.push(item),
            ContextKind::Memory => memories.push(item),
        }
    }

    let skills: Vec<SkillMeta> = snapshot
        .skills
        .iter()
        .filter(|s| {
            !s.guidance.paused
                && s.guidance.project.is_none()
                && (binding.projection.skills || binding.projection.mcp)
                && s.scenes.iter().any(|sc| scene_set.contains(sc.as_str()))
        })
        .cloned()
        .collect();

    let max_tokens = binding.projection.max_static_tokens;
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
        vault_scope.maximum()
    ));

    let private_assets = snapshot.catalog.directory(&vault_scope);
    let mut footer = mcp_instructions(binding, vault_scope.maximum(), &private_assets);
    if estimate_tokens(&md) + estimate_tokens(&footer) > max_tokens {
        md = format!("# PContext · {}\n\n", binding.harness);
    }
    if binding.projection.mcp
        && vault_scope.maximum() != VaultAccess::Deny
        && estimate_tokens(&md) + estimate_tokens(&footer) > max_tokens
    {
        footer = private_assets.compact(vault_scope.maximum());
        let hint = "\nUse `pcontext_search` for work preferences and rules.\n";
        if estimate_tokens(&md) + estimate_tokens(&footer) + estimate_tokens(hint) <= max_tokens {
            footer.push_str(hint);
        }
    }
    if estimate_tokens(&md) + estimate_tokens(&footer) > max_tokens {
        footer.clear();
        if binding.projection.mcp && max_tokens >= 24 {
            footer.push_str(if vault_scope.maximum() != VaultAccess::Deny {
                "\nCheck `pcontext_scenes` for private asset counts and access.\n"
            } else {
                "\nUse `pcontext_search` for more context.\n"
            });
        }
        if estimate_tokens(&md) + estimate_tokens(&footer) > max_tokens {
            md.clear();
        }
    }
    let header_and_footer_tokens = estimate_tokens(&md) + estimate_tokens(&footer);
    let budget_for_body_tokens = max_tokens.saturating_sub(header_and_footer_tokens);

    let mut body_buf = String::new();
    let mut body_tokens = 0usize;
    let mut included_items = 0usize;
    let mut omitted_items = 0usize;

    if !methodologies.is_empty() {
        let sec_hdr = "## Personal Methodologies & Rules\n\n";
        let mut sec_buf = String::new();
        let mut sec_tokens = estimate_tokens(sec_hdr) + 1;
        let mut sec_added = 0usize;
        for item in &methodologies {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                format_rule(item)
            );
            let etok = estimate_tokens(&entry);
            if body_tokens + sec_tokens + etok <= budget_for_body_tokens
                && charge(&item.scenes, etok)
            {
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
        let mut sec_tokens = estimate_tokens(sec_hdr) + 1;
        let mut sec_added = 0usize;
        for item in &memories {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                format_rule(item)
            );
            let etok = estimate_tokens(&entry);
            if body_tokens + sec_tokens + etok <= budget_for_body_tokens
                && charge(&item.scenes, etok)
            {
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
        let header = "## Mounted Skills Catalog\n\n";
        let mut entries = String::new();
        let mut cost = estimate_tokens(header);
        for s in &skills {
            let desc = if s.description.is_empty() {
                "No description".into()
            } else {
                condense_line(&s.description, 140)
            };
            let row = format!("- `{}` ({}): {}\n", s.name, s.scenes.join(", "), desc);
            let tokens = estimate_tokens(&row);
            if body_tokens + cost + tokens <= budget_for_body_tokens && charge(&s.scenes, tokens) {
                entries.push_str(&row);
                cost += tokens;
            }
        }
        if !entries.is_empty() {
            body_buf.push_str(header);
            body_buf.push_str(&entries);
        }
    }

    if omitted_items > 0 && binding.projection.mcp {
        let note =
            format!("\n_({omitted_items} additional items available via `pcontext_search`.)_\n");
        if header_and_footer_tokens + estimate_tokens(&body_buf) + estimate_tokens(&note)
            <= max_tokens
        {
            body_buf.push_str(&note);
        }
    }

    md.push_str(&body_buf);
    md.push_str(&footer);
    let estimated_tokens = estimate_tokens(&md);
    let content_fingerprint = fingerprint_projection(&resolved_scenes, &md, &skills)?;
    Ok(CompiledContext {
        harness: binding.harness.clone(),
        resolved_scenes,
        vault_scope,
        private_assets,
        static_markdown: md,
        skills,
        estimated_tokens,
        included_items,
        existing_items,
        omitted_items,
        content_fingerprint,
    })
}

fn format_rule(item: &ContextItem) -> String {
    let mut line = String::new();
    if !item.guidance.trigger.is_empty() {
        line.push_str(&format!("[{}] ", item.guidance.trigger));
    }
    if !item.guidance.except.is_empty() {
        line.push_str(&format!("(except: {}) ", item.guidance.except));
    }
    // Preserve complete paragraphs and code. The token budget admits or defers
    // the whole rule, so a trailing qualification can never be cut off.
    let body = item.body.trim().replace("\r\n", "\n");
    if body.contains('\n') {
        line.push_str("\n  ");
    }
    line.push_str(&body.replace('\n', "\n  "));
    line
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
