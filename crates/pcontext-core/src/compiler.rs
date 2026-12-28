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

    let max_chars = binding
        .projection
        .max_static_tokens
        .saturating_mul(4)
        .max(400);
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
    let budget_for_body = max_chars.saturating_sub(md.len() + footer.len());

    let mut body_buf = String::new();
    let mut included_items = 0usize;
    let mut omitted_items = 0usize;

    if !methodologies.is_empty() {
        body_buf.push_str("## Personal Methodologies & Rules\n\n");
        for item in &methodologies {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                condense_line(&item.body, 280)
            );
            if body_buf.len() + entry.len() <= budget_for_body {
                body_buf.push_str(&entry);
                included_items += 1;
            } else {
                omitted_items += 1;
            }
        }
        body_buf.push('\n');
    }

    if !memories.is_empty() {
        body_buf.push_str("## Long-Term Context & Profile\n\n");
        for item in &memories {
            let entry = format!(
                "- **{}** _{}_: {}\n",
                item.title,
                item.scenes.join(", "),
                condense_line(&item.body, 220)
            );
            if body_buf.len() + entry.len() <= budget_for_body {
                body_buf.push_str(&entry);
                included_items += 1;
            } else {
                omitted_items += 1;
            }
        }
        body_buf.push('\n');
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
        if body_buf.len() + skill_sec.len() <= budget_for_body {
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

    let estimated_tokens = md.chars().count().div_ceil(4);
    Ok(CompiledContext {
        harness: binding.harness.clone(),
        resolved_scenes,
        static_markdown: md,
        skills,
        estimated_tokens,
        included_items,
        omitted_items,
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
