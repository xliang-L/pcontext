use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use pcontext_core::{CompiledContext, HarnessBinding, PContextStore};

use crate::builtins::builtin_specs;
use crate::discovery::backup_bucket_key;
use crate::error::{AdapterError, Result};
use crate::surgical::{
    backup_file, expand_home, inspect_skill_sync, remove_json_mcp, remove_managed_fence,
    render_managed_skill_bundle, sync_skill_links, upsert_managed_fence,
};
use crate::surgical::{check_fence, managed_bundle_scenes, read_optional};
use crate::types::{
    AdapterSource, AdapterSpec, AttachPlan, AttachReport, ConfigFormat, DetachReport,
    HarnessDetection, InstructionMode, PlannedAction,
};
use pcontext_core::files::write_atomic;

#[derive(Debug, Clone)]
struct RegisteredAdapter {
    spec: AdapterSpec,
    source: AdapterSource,
}

#[derive(Debug, Clone)]
pub struct AdapterRegistry {
    home_dir: PathBuf,
    pcontext_bin: String,
    adapters: BTreeMap<String, RegisteredAdapter>,
}

impl AdapterRegistry {
    /// Saved adapters take precedence over new defaults, including previously saved presets.
    pub fn load(store: &PContextStore, home_dir: PathBuf, pcontext_bin: String) -> Result<Self> {
        let mut adapters = BTreeMap::new();
        for spec in builtin_specs() {
            adapters.insert(
                spec.id.clone(),
                RegisteredAdapter {
                    spec,
                    source: AdapterSource::BuiltIn,
                },
            );
        }

        for mut spec in crate::builtins::harness_templates_for_home(&home_dir) {
            // Pin only known alternatives. Never accept arbitrary paths from a binding.
            if !crate::builtins::mcp_candidates(&spec.id).is_empty() {
                if let Ok(binding) = store.get_binding(&spec.id) {
                    if let (Some(path), Some(mcp)) =
                        (binding.last_projected_mcp_path, spec.mcp.as_mut())
                    {
                        if crate::builtins::mcp_candidates(&spec.id).contains(&path.as_str()) {
                            mcp.path = path;
                        }
                    }
                }
            }
            adapters.insert(
                spec.id.clone(),
                RegisteredAdapter {
                    spec,
                    source: AdapterSource::Preset,
                },
            );
        }

        let custom_dir = store.adapters_dir();
        if custom_dir.is_dir() {
            for entry in fs::read_dir(&custom_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                    let raw = fs::read_to_string(&path)?;
                    let spec: AdapterSpec = toml::from_str(&raw)?;
                    pcontext_core::validate_id(&spec.id)?;
                    adapters.insert(
                        spec.id.clone(),
                        RegisteredAdapter {
                            spec,
                            source: AdapterSource::Declarative,
                        },
                    );
                }
            }
        }

        Ok(Self {
            home_dir,
            pcontext_bin,
            adapters,
        })
    }

    pub fn load_default(store: &PContextStore) -> Result<Self> {
        let home = dirs::home_dir().ok_or_else(|| {
            AdapterError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "could not resolve user home directory",
            ))
        })?;
        let bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(String::from))
            .unwrap_or_else(|| "pcontext".to_string());
        Self::load(store, home, bin)
    }

    pub(crate) fn home_dir(&self) -> &std::path::Path {
        &self.home_dir
    }

    pub fn get(&self, id: &str) -> Result<&AdapterSpec> {
        self.adapters
            .get(id)
            .map(|r| &r.spec)
            .ok_or_else(|| AdapterError::UnknownAdapter(id.to_string()))
    }

    pub fn is_preset(&self, id: &str) -> bool {
        self.adapters
            .get(id)
            .is_some_and(|r| r.source == AdapterSource::Preset)
    }

    /// Do not expand the scope of existing scheduled syncs to unbound presets.
    pub fn default_harvest_ids(&self, store: &PContextStore) -> Result<Vec<String>> {
        let bindings = store.list_bindings()?;
        Ok(self
            .detect_all()
            .into_iter()
            .filter(|d| {
                d.installed
                    && d.capabilities.iter().any(|c| c == "sessions")
                    && (d.source != AdapterSource::Preset
                        || bindings.iter().any(|b| b.harness == d.id))
            })
            .map(|d| d.id)
            .collect())
    }

    /// Align the compiled footer and persisted permissions with the host's actual capabilities.
    pub fn constrain_binding(&self, binding: &mut HarnessBinding) -> Result<()> {
        let spec = self.get(&binding.harness)?;
        if !binding.recall {
            binding.learn_workflows = false;
        }
        binding.projection.static_instructions &= spec.instructions.is_some();
        binding.projection.skills &= spec.skills.is_some();
        binding.projection.mcp &= spec.mcp.is_some();
        if !binding.projection.mcp && binding.vault.policy != pcontext_core::VaultAccess::Deny {
            return Err(AdapterError::InvalidConfig(
                spec.id.clone(),
                "Vault access requires MCP / 保险库授权需要 MCP".into(),
            ));
        }
        Ok(())
    }

    pub fn list_specs(&self) -> Vec<(AdapterSpec, AdapterSource)> {
        self.adapters
            .values()
            .map(|r| (r.spec.clone(), r.source))
            .collect()
    }

    /// Persist a declarative `~/.pcontext/adapters/<id>.toml` spec for onboarding any brand-new harness.
    pub fn save_custom_adapter(store: &PContextStore, spec: &AdapterSpec) -> Result<PathBuf> {
        pcontext_core::validate_id(&spec.id)?;
        if spec.display_name.trim().is_empty()
            || (spec.instructions.is_none()
                && spec.mcp.is_none()
                && spec.skills.is_none()
                && spec.harvest.is_none())
        {
            return Err(AdapterError::InvalidConfig(
                spec.id.clone(),
                "Provide a name and at least one usable path".into(),
            ));
        }
        for path in [
            spec.instructions.as_ref().map(|i| &i.path),
            spec.skills.as_ref().map(|i| &i.dir),
            spec.mcp.as_ref().map(|i| &i.path),
        ]
        .into_iter()
        .flatten()
        {
            let p = std::path::Path::new(path);
            if !(p.is_absolute() || path.starts_with("~/"))
                || p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(AdapterError::InvalidConfig(
                    spec.id.clone(),
                    "Use an absolute path or ~/… without parent traversal".into(),
                ));
            }
        }
        if spec
            .mcp
            .as_ref()
            .is_some_and(|m| m.key_segments().is_empty())
        {
            return Err(AdapterError::InvalidConfig(
                spec.id.clone(),
                "MCP key cannot be empty".into(),
            ));
        }
        fs::create_dir_all(store.adapters_dir())?;
        let path = store.adapters_dir().join(format!("{}.toml", spec.id));
        let rendered = toml::to_string_pretty(spec)
            .map_err(|e| AdapterError::InvalidConfig(spec.id.clone(), e.to_string()))?;
        write_atomic(&path, rendered)?;
        Ok(path)
    }

    pub fn delete_custom_adapter(store: &PContextStore, id: &str) -> Result<bool> {
        pcontext_core::validate_id(id)?;
        if store.get_binding(id).is_ok() {
            return Err(AdapterError::InvalidConfig(
                id.into(),
                "Detach this tool before removing it / 请先断开工具".into(),
            ));
        }
        let path = store.adapters_dir().join(format!("{id}.toml"));
        if path.is_file() {
            fs::remove_file(path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn detect_all(&self) -> Vec<HarnessDetection> {
        self.adapters
            .values()
            .map(|reg| {
                let detected_paths: Vec<PathBuf> = reg
                    .spec
                    .detect_paths
                    .iter()
                    .map(|p| expand_home(p, &self.home_dir))
                    .filter(|p| p.exists())
                    .collect();
                HarnessDetection {
                    id: reg.spec.id.clone(),
                    display_name: reg.spec.display_name.clone(),
                    installed: !detected_paths.is_empty(),
                    detected_paths,
                    source: reg.source,
                    capabilities: [
                        (
                            reg.spec
                                .instructions
                                .as_ref()
                                .is_some_and(|i| i.mode == InstructionMode::ManagedFence),
                            "instructions",
                        ),
                        (
                            reg.spec
                                .instructions
                                .as_ref()
                                .is_some_and(|i| i.mode == InstructionMode::SkillBundle),
                            "bundle",
                        ),
                        (reg.spec.skills.is_some(), "skills"),
                        (reg.spec.mcp.is_some(), "mcp"),
                        (
                            reg.spec
                                .harvest
                                .as_ref()
                                .is_some_and(|h| !h.globs.is_empty()),
                            "sessions",
                        ),
                    ]
                    .into_iter()
                    .filter(|(enabled, _)| *enabled)
                    .map(|(_, name)| name.to_owned())
                    .collect(),
                }
            })
            .collect()
    }

    fn mcp_args(store: &PContextStore, binding: &HarnessBinding) -> Vec<String> {
        Self::mcp_args_for_id(store, &binding.harness)
    }

    fn mcp_args_for_id(store: &PContextStore, harness: &str) -> Vec<String> {
        vec![
            "--home".to_string(),
            store.root().display().to_string(),
            "mcp".to_string(),
            "--binding".to_string(),
            harness.to_string(),
        ]
    }

    /// Use the destination's hand-written rules in both previews and actual
    /// projection. Never count an earlier managed block as hand-written.
    pub fn compile(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
    ) -> Result<CompiledContext> {
        self.compile_snapshot(&pcontext_core::CompilationSnapshot::load(store)?, binding)
    }

    pub fn compile_snapshot(
        &self,
        snapshot: &pcontext_core::CompilationSnapshot,
        binding: &HarnessBinding,
    ) -> Result<CompiledContext> {
        let spec = self.get(&binding.harness)?;
        let mut handwritten = String::new();
        if let Some(instr) = spec.instructions.as_ref().filter(|i| {
            binding.projection.static_instructions && i.mode == InstructionMode::ManagedFence
        }) {
            let path = expand_home(&instr.path, &self.home_dir);
            if let Some(raw) = read_optional(&path)? {
                handwritten = remove_managed_fence(&raw).0;
            }
        }
        Ok(snapshot.compile_with_handwritten(binding, &handwritten)?)
    }

    pub fn plan_attach(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<AttachPlan> {
        let spec = self.get(&binding.harness)?;
        // A preview must surface the same conflicts and parse errors as a real attach.
        let changes = self.changes(store, spec, Some((binding, compiled)))?;
        let mut actions = Vec::new();
        for change in changes
            .iter()
            .filter(|c| c.bucket.starts_with("event-hooks-"))
        {
            actions.push(PlannedAction::UpdateHooks {
                path: change.path.clone(),
                recall: binding.recall,
                learn_workflows: binding.learn_workflows,
            });
        }

        if binding.projection.static_instructions {
            if let Some(ref instr) = spec.instructions {
                actions.push(PlannedAction::UpdateInstructions {
                    path: expand_home(&instr.path, &self.home_dir),
                    mode: instr.mode,
                    estimated_tokens: compiled.estimated_tokens,
                });
            }
        }

        if !binding.projection.static_instructions {
            for change in changes.iter().filter(|c| c.instructions) {
                actions.push(PlannedAction::RemoveLegacyInstructions {
                    path: change.path.clone(),
                });
            }
        }

        if binding.projection.skills {
            if let Some(ref skills_spec) = spec.skills {
                let skills_dir = expand_home(&skills_spec.dir, &self.home_dir);
                let sync_plan =
                    inspect_skill_sync(&skills_dir, &compiled.skills, &store.skills_dir());
                for (name, link_path, target) in sync_plan.to_link {
                    actions.push(PlannedAction::LinkSkill {
                        name,
                        link_path,
                        target,
                    });
                }
                for (name, path) in sync_plan.reused {
                    actions.push(PlannedAction::ReuseSkill { name, path });
                }
                for (name, path) in sync_plan.conflicts {
                    actions.push(PlannedAction::SkipSkillConflict { name, path });
                }
                for (name, link_path) in sync_plan.stale {
                    actions.push(PlannedAction::RemoveStaleSkillLink { name, link_path });
                }
            }
        }

        if binding.projection.mcp {
            if let Some(ref mcp) = spec.mcp {
                actions.push(PlannedAction::UpsertMcpConfig {
                    path: expand_home(&mcp.path, &self.home_dir),
                    format: mcp.format,
                    key_path: mcp.key_path.clone(),
                    command: self.pcontext_bin.clone(),
                    args: Self::mcp_args(store, binding),
                });
            }
        }

        if spec.id == "antigravity" {
            let old_rules = self.home_dir.join(".gemini/GEMINI.md");
            if binding.projection.static_instructions && changes.iter().any(|c| c.path == old_rules)
            {
                actions.push(PlannedAction::RemoveLegacyInstructions { path: old_rules });
            }
            let legacy = self.home_dir.join(".gemini/antigravity/mcp_config.json");
            if changes.iter().any(|c| c.path == legacy)
                && spec
                    .mcp
                    .as_ref()
                    .is_some_and(|m| m.path == "~/.gemini/config/mcp_config.json")
            {
                actions.push(PlannedAction::RemoveLegacyMcp { path: legacy });
            }
        }
        Ok(AttachPlan {
            harness: spec.id.clone(),
            display_name: spec.display_name.clone(),
            resolved_scenes: compiled.resolved_scenes.clone(),
            estimated_tokens: compiled.estimated_tokens,
            actions,
        })
    }

    // Render both files before changing anything. In particular, invalid MCP syntax must
    // leave instructions, skills and the saved binding untouched.
    fn changes(
        &self,
        store: &PContextStore,
        spec: &AdapterSpec,
        projection: Option<(&HarnessBinding, &CompiledContext)>,
    ) -> Result<Vec<FileChange>> {
        let mut changes = Vec::new();
        let incoming = projection.map(|(b, _)| b);
        let previous = match store.get_binding(&spec.id) {
            Ok(b) => Some(b),
            Err(pcontext_core::CoreError::BindingNotFound(_)) => None,
            Err(e) => return Err(e.into()),
        };
        if incoming.is_some_and(|b| {
            b.learn_workflows
                && (!b.recall
                    || b.write_policy != pcontext_core::WritePolicy::Propose
                    || !b.harvest.enabled
                    || !pcontext_core::hooks::resolve_coding(store, b))
        }) {
            return Err(AdapterError::InvalidConfig(spec.id.clone(),"Workflow learning needs a coding scene, recall and proposal permission / 流程学习需要开发场景、动态调用和建议权限".into()));
        }
        if previous.as_ref().is_some_and(|b| b.recall) || incoming.is_some_and(|b| b.recall) {
            let path = crate::hooks::path(&self.home_dir, &spec.id).ok_or_else(|| {
                AdapterError::InvalidConfig(
                    spec.id.clone(),
                    "Dynamic recall supports Codex and Claude Code / 仅支持 Codex 和 Claude Code"
                        .into(),
                )
            })?;
            let before = read_optional(&path)?;
            let after = crate::hooks::render(
                before.as_deref(),
                store,
                &self.pcontext_bin,
                &spec.id,
                previous.as_ref(),
                incoming,
            )?;
            if before != after {
                changes.push(FileChange {
                    path,
                    before,
                    after,
                    bucket: format!("event-hooks-{}", spec.id),
                    instructions: false,
                });
            }
        }
        // A client may already use a symlinked or shared rules file. A new
        // MCP-only attachment must not touch it, even when detaching later.
        let manage_rules = projection.is_some_and(|(b, _)| b.projection.static_instructions)
            || store
                .get_binding(&spec.id)
                .map_or(projection.is_none(), |b| b.projection.static_instructions);
        if let Some(instr) = spec.instructions.as_ref().filter(|_| manage_rules) {
            let path = expand_home(&instr.path, &self.home_dir);
            let before = read_optional(&path)?;
            let raw = before.as_deref().unwrap_or("");
            check_fence(raw)?;
            // Older releases used GEMINI.md for Antigravity. Never let a
            // second harness replace or remove a different binding's fence.
            let other_owner = fence_owner(raw).filter(|owner| *owner != spec.id);
            if let Some(owner) = other_owner
                .filter(|_| projection.is_some_and(|(b, _)| b.projection.static_instructions))
            {
                return Err(AdapterError::InvalidConfig(spec.id.clone(), format!(
                    "{} contains rules for {owner}. Reapply or detach {owner} first. / 请先重新同步或断开 {owner}。", path.display()
                )));
            }
            let after = match (projection, instr.mode) {
                (Some((binding, comp)), InstructionMode::ManagedFence)
                    if binding.projection.static_instructions =>
                {
                    let text = upsert_managed_fence(
                        raw,
                        &binding.harness,
                        &comp.resolved_scenes,
                        &comp.static_markdown,
                    );
                    check_fence(&text)?;
                    Some(text)
                }
                (Some((binding, comp)), InstructionMode::SkillBundle)
                    if binding.projection.static_instructions =>
                {
                    if !raw.trim().is_empty() && managed_bundle_scenes(raw).is_none() {
                        return Err(AdapterError::InvalidConfig(
                            spec.id.clone(),
                            format!(
                                "User-owned skill at {}. Move it before attaching.",
                                path.display()
                            ),
                        ));
                    }
                    Some(render_managed_skill_bundle(
                        &binding.harness,
                        &comp.resolved_scenes,
                        &comp.static_markdown,
                    ))
                }
                (_, InstructionMode::ManagedFence) if other_owner.is_some() => before.clone(),
                (_, InstructionMode::ManagedFence) => {
                    let (clean, changed) = remove_managed_fence(raw);
                    if !changed {
                        before.clone()
                    } else if clean.is_empty() {
                        None
                    } else {
                        Some(clean)
                    }
                }
                (_, InstructionMode::SkillBundle) => {
                    if managed_bundle_scenes(raw).is_some() {
                        None
                    } else {
                        before.clone()
                    }
                }
            };
            if matches!(spec.id.as_str(), "mcode" | "trae" | "trae-cn")
                && after.as_ref().is_some_and(|text| text.len() > 32 * 1024)
                && projection.is_some_and(|(b, _)| b.projection.static_instructions)
            {
                return Err(AdapterError::InvalidConfig(
                    spec.id.clone(),
                    "Instructions exceed 32 KiB".into(),
                ));
            }
            if after != before {
                if changes.iter().any(|c| c.path == path) {
                    return Err(AdapterError::InvalidConfig(
                        spec.id.clone(),
                        "Overlapping settings paths".into(),
                    ));
                }
                changes.push(FileChange {
                    bucket: backup_bucket_key(&path),
                    path,
                    before,
                    after,
                    instructions: true,
                });
            }
        }
        if let Some(mcp) = &spec.mcp {
            let path = expand_home(&mcp.path, &self.home_dir);
            let before = read_optional(&path)?;
            let existing = crate::mcp_config::entry(before.as_deref().unwrap_or(""), mcp)?;
            let args = Self::mcp_args_for_id(store, &spec.id);
            let enabled = projection.is_some_and(|(b, _)| b.projection.mcp);
            let recorded = match store.get_binding(&spec.id) {
                Ok(b) => b.last_projected_command,
                Err(pcontext_core::CoreError::BindingNotFound(_)) => None,
                Err(error) => return Err(error.into()),
            };
            if existing.as_ref().is_some_and(|server| {
                !crate::mcp_config::owned(server, &args, &self.pcontext_bin, recorded.as_deref())
            }) {
                // Another PContext home may also own the site's instruction fence.
                if projection.is_none() {
                    // Hook ownership is independent of MCP and includes our exact home.
                    changes.retain(|c| c.bucket.starts_with("event-hooks-"));
                    return Ok(changes);
                }
                if !enabled {
                    return Ok(changes);
                }
                return Err(AdapterError::InvalidConfig(spec.id.clone(), format!(
                    "{} in {} already belongs to another command or profile. Rename that entry or use the original profile. / 同名 MCP 配置属于其他程序或数据目录，已保留原文件。",
                    mcp.key_path, path.display()
                )));
            }
            let dsh = mcp.format == ConfigFormat::Yaml && mcp.key_path == crate::dsh::KEY;
            let after = if dsh || enabled || existing.is_some() {
                crate::mcp_config::render(
                    before.as_deref(),
                    mcp,
                    &spec.id,
                    enabled.then_some((self.pcontext_bin.as_str(), args.as_slice())),
                )?
            } else {
                before.clone()
            };
            if spec.id == "antigravity"
                && spec
                    .instructions
                    .as_ref()
                    .is_some_and(|i| i.path == "~/.gemini/config/AGENTS.md")
                && existing.is_some()
                && store.get_binding("antigravity").is_ok()
            {
                // The matching server argv above proves this store owns the old projection.
                let old = self.home_dir.join(".gemini/GEMINI.md");
                if let Ok(Some(raw)) = read_optional(&old) {
                    if fence_owner(&raw) == Some("antigravity") {
                        check_fence(&raw)?;
                        let (clean, changed) = remove_managed_fence(&raw);
                        if changed {
                            changes.push(FileChange {
                                bucket: backup_bucket_key(&old),
                                path: old,
                                before: Some(raw),
                                after: (!clean.is_empty()).then_some(clean),
                                instructions: true,
                            });
                        }
                    }
                }
            }
            let unchanged = !dsh
                && enabled
                && existing.is_some()
                && crate::mcp_config::entry(after.as_deref().unwrap_or(""), mcp)? == existing;
            if !unchanged && after != before {
                if changes.iter().any(|c| c.path == path) {
                    return Err(AdapterError::InvalidConfig(
                        spec.id.clone(),
                        "Instructions and MCP must use distinct files".into(),
                    ));
                }
                changes.push(FileChange {
                    bucket: spec.id.clone(),
                    path,
                    before,
                    after,
                    instructions: false,
                });
            }
        }
        // The previous built-in targeted the legacy state directory. Only remove
        // an identified launcher for this profile, leaving other servers intact.
        if let Some(mcp) = spec.mcp.as_ref().filter(|m| {
            spec.id == "antigravity"
                && m.path == "~/.gemini/config/mcp_config.json"
                && m.format == ConfigFormat::Json
                && m.key_path == "mcpServers.pcontext"
        }) {
            let legacy = self.home_dir.join(".gemini/antigravity/mcp_config.json");
            if let (Ok(binding), Ok(Some(raw))) =
                (store.get_binding(&spec.id), read_optional(&legacy))
            {
                let expected = Self::mcp_args_for_id(store, &spec.id);
                if let Ok(Some(server)) = crate::mcp_config::entry(&raw, mcp) {
                    if crate::mcp_config::owned(
                        &server,
                        &expected,
                        &self.pcontext_bin,
                        binding.last_projected_command.as_deref(),
                    ) {
                        let (next, removed) = remove_json_mcp(&raw, &mcp.key_segments())?;
                        if removed {
                            changes.push(FileChange {
                                path: legacy,
                                before: Some(raw),
                                after: Some(next),
                                bucket: spec.id.clone(),
                                instructions: false,
                            });
                        }
                    }
                }
            }
        }
        Ok(changes)
    }

    pub fn projection_issues(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<Vec<String>> {
        let spec = self.get(&binding.harness)?;
        let mut expected = self.clone();
        if let Some(command) = &binding.last_projected_command {
            expected.pcontext_bin.clone_from(command);
        }
        let mut issues: Vec<_> = expected
            .changes(store, spec, Some((binding, compiled)))?
            .into_iter()
            .map(|change| format!("File changed: {}", change.path.display()))
            .collect();
        if binding.projection.mcp
            && spec.mcp.is_some()
            && expected.pcontext_bin != self.pcontext_bin
            && std::path::Path::new(&expected.pcontext_bin).is_absolute()
            && !std::path::Path::new(&expected.pcontext_bin).is_file()
        {
            issues.push(format!(
                "Missing MCP executable: {}. Reapply from the installed app.",
                expected.pcontext_bin
            ));
        }
        if let Some(skills) = &spec.skills {
            let desired = if binding.projection.skills {
                compiled.skills.as_slice()
            } else {
                &[]
            };
            let sync = inspect_skill_sync(
                &expand_home(&skills.dir, &self.home_dir),
                desired,
                &store.skills_dir(),
            );
            for (name, _) in sync.conflicts {
                issues.push(format!("Skill conflict: {name}"));
            }
            for (name, _) in sync.stale {
                issues.push(format!("Stale link: {name}"));
            }
            for (name, path, expected) in sync.to_link {
                if !path.is_symlink() || path.canonicalize().ok() != Some(expected.canonicalize()?)
                {
                    issues.push(format!("Missing link: {name}"));
                }
            }
        }
        Ok(issues)
    }

    pub fn attach(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<AttachReport> {
        let _guard = store.lock("projection")?;
        let _skills = store.lock("skills")?;
        self.apply(store, binding, compiled, |_| Ok(()))
    }

    pub fn attach_and_save(
        &self,
        store: &PContextStore,
        binding: &mut HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<AttachReport> {
        let mut op = pcontext_core::operations::Operation::start(store, "project");
        let _guard = store.lock("projection")?;
        let _skills = store.lock("skills")?;
        let prior = store.get_binding(&binding.harness).ok();
        let mut next = binding.clone();
        next.hooks_created = binding.recall
            && (prior.as_ref().is_some_and(|b| b.hooks_created)
                || crate::hooks::path(&self.home_dir, &binding.harness)
                    .is_some_and(|p| !p.exists()));
        next.hooks_empty = if !binding.recall {
            Vec::new()
        } else if let Some(old) = prior.as_ref().filter(|b| b.recall) {
            old.hooks_empty.clone()
        } else if let Some(path) = crate::hooks::path(&self.home_dir, &binding.harness) {
            crate::hooks::empty_containers(read_optional(&path)?.as_deref())
        } else {
            Vec::new()
        };
        let mcp_enabled = binding.projection.mcp && self.get(&binding.harness)?.mcp.is_some();
        let report = self.apply(store, binding, compiled, |outcome| {
            next.last_projected_fingerprint = outcome
                .skipped_conflicts
                .is_empty()
                .then(|| compiled.content_fingerprint.clone());
            next.last_projected_at = Some(chrono::Utc::now());
            next.last_projected_command =
                (mcp_enabled || binding.recall).then(|| self.pcontext_bin.clone());
            next.last_projected_mcp_path = self
                .get(&binding.harness)?
                .mcp
                .as_ref()
                .filter(|_| {
                    mcp_enabled
                        && self.is_preset(&binding.harness)
                        && !crate::builtins::mcp_candidates(&binding.harness).is_empty()
                })
                .map(|m| m.path.clone());
            if !next.learn_workflows && prior.as_ref().is_some_and(|b| b.learn_workflows) {
                pcontext_core::learning::Journal::open(store)?.discard_workflows(&next.harness)?;
            }
            store.save_binding(&next)?;
            Ok(())
        })?;
        *binding = next;
        op.finish(
            !report.skills_skipped_conflicts.is_empty(),
            &[
                ("linked", report.skills_linked.len()),
                ("reused", report.skills_reused.len()),
                ("conflicts", report.skills_skipped_conflicts.len()),
                ("existing", compiled.existing_items),
                ("inline", compiled.included_items),
                ("deferred", compiled.omitted_items),
            ],
        );
        Ok(report)
    }

    fn apply(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
        commit: impl FnOnce(&crate::surgical::SkillSyncOutcome) -> Result<()>,
    ) -> Result<AttachReport> {
        let spec = self.get(&binding.harness)?;
        if binding.scenes.is_empty() || !binding.enabled {
            return Err(AdapterError::InvalidConfig(
                spec.id.clone(),
                "Choose at least one scene for an enabled binding".into(),
            ));
        }
        let changes = self.changes(store, spec, Some((binding, compiled)))?;
        let skills_dir = spec
            .skills
            .as_ref()
            .map(|s| expand_home(&s.dir, &self.home_dir));
        let desired = if binding.projection.skills {
            compiled.skills.as_slice()
        } else {
            &[]
        };
        let (backups_created, outcome) = apply_changes(store, &changes, || {
            sync_skill_links(skills_dir.as_deref(), desired, &store.skills_dir(), commit)
        })?;
        Ok(AttachReport {
            harness: spec.id.clone(),
            resolved_scenes: compiled.resolved_scenes.clone(),
            backups_created,
            instructions_path: spec
                .instructions
                .as_ref()
                .filter(|_| binding.projection.static_instructions)
                .map(|i| expand_home(&i.path, &self.home_dir)),
            skills_linked: outcome.linked,
            skills_reused: outcome.reused,
            skills_skipped_conflicts: outcome.skipped_conflicts,
            stale_skills_removed: outcome.stale_removed,
            mcp_config_path: spec
                .mcp
                .as_ref()
                .filter(|_| binding.projection.mcp)
                .map(|m| expand_home(&m.path, &self.home_dir)),
        })
    }

    pub fn detach(&self, store: &PContextStore, harness_id: &str) -> Result<DetachReport> {
        self.detach_inner(store, harness_id, false)
    }

    pub fn detach_and_forget(
        &self,
        store: &PContextStore,
        harness_id: &str,
    ) -> Result<DetachReport> {
        self.detach_inner(store, harness_id, true)
    }

    fn detach_inner(
        &self,
        store: &PContextStore,
        harness_id: &str,
        forget: bool,
    ) -> Result<DetachReport> {
        let _guard = store.lock("projection")?;
        let _skills = store.lock("skills")?;
        let spec = self.get(harness_id)?;
        let changes = self.changes(store, spec, None)?;
        let skills_dir = spec
            .skills
            .as_ref()
            .map(|s| expand_home(&s.dir, &self.home_dir));
        let (backups_created, skills_removed) = apply_changes(store, &changes, || {
            let changes =
                sync_skill_links(skills_dir.as_deref(), &[], &store.skills_dir(), |_| {
                    if store
                        .get_binding(harness_id)
                        .is_ok_and(|b| b.learn_workflows)
                    {
                        pcontext_core::learning::Journal::open(store)?
                            .discard_workflows(harness_id)?;
                    }
                    if forget {
                        store.delete_binding(harness_id)?;
                    }
                    Ok(())
                })?;
            Ok(changes.stale_removed)
        })?;
        if let Some(instr) = &spec.instructions {
            if instr.mode == InstructionMode::SkillBundle && changes.iter().any(|c| c.instructions)
            {
                if let Some(parent) = expand_home(&instr.path, &self.home_dir).parent() {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
        Ok(DetachReport {
            harness: harness_id.into(),
            backups_created,
            instructions_cleaned: changes.iter().any(|c| c.instructions),
            skills_removed,
            mcp_removed: changes
                .iter()
                .any(|c| !c.instructions && !c.bucket.starts_with("event-hooks-")),
        })
    }
}

fn fence_owner(raw: &str) -> Option<&str> {
    let (_, marker) = raw.split_once("<!-- pcontext:start")?;
    let (header, _) = marker.split_once("-->")?;
    let (_, binding) = header.split_once("binding=\"")?;
    Some(binding.split_once('"')?.0)
}

struct FileChange {
    path: PathBuf,
    before: Option<String>,
    after: Option<String>,
    bucket: String,
    instructions: bool,
}

fn apply_changes<T>(
    store: &PContextStore,
    changes: &[FileChange],
    finish: impl FnOnce() -> Result<T>,
) -> Result<(Vec<PathBuf>, T)> {
    let mut backups = vec![];
    for c in changes {
        if let Some(dir) = c.path.parent() {
            fs::create_dir_all(dir)?;
        }
        if let Some(bak) = backup_file(&c.path, &store.backups_dir(), &c.bucket)? {
            backups.push(bak);
        }
    }
    let mut completed = 0;
    let result = (|| {
        for c in changes {
            if read_optional(&c.path)? != c.before {
                return Err(AdapterError::InvalidConfig(
                    "projection".into(),
                    format!("File changed while applying: {}", c.path.display()),
                ));
            }
            match &c.after {
                Some(data) => write_atomic(&c.path, data)?,
                None => fs::remove_file(&c.path)?,
            }
            completed += 1;
        }
        finish()
    })();
    if result.is_err() {
        for c in changes[..completed].iter().rev() {
            if read_optional(&c.path)? == c.after {
                match &c.before {
                    Some(data) => write_atomic(&c.path, data)?,
                    None => fs::remove_file(&c.path)?,
                }
            }
        }
    }
    Ok((backups, result?))
}
