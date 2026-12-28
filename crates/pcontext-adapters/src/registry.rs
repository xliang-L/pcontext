use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use pcontext_core::{CompiledContext, HarnessBinding, PContextStore};

use crate::builtins::builtin_specs;
use crate::discovery::backup_bucket_key;
use crate::error::{AdapterError, Result};
use crate::surgical::{
    backup_file, expand_home, inspect_skill_sync, remove_json_mcp, remove_managed_fence,
    remove_toml_mcp, remove_yaml_mcp, render_managed_skill_bundle, sync_skill_links,
    upsert_json_mcp, upsert_managed_fence, upsert_toml_mcp, upsert_yaml_mcp,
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
    /// Load built-in Tier-1 adapters plus any declarative `~/.pcontext/adapters/*.toml` specs.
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

        if binding.projection.static_instructions {
            if let Some(ref instr) = spec.instructions {
                actions.push(PlannedAction::UpdateInstructions {
                    path: expand_home(&instr.path, &self.home_dir),
                    mode: instr.mode,
                    estimated_tokens: compiled.estimated_tokens,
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
        if let Some(instr) = &spec.instructions {
            let path = expand_home(&instr.path, &self.home_dir);
            let before = read_optional(&path)?;
            let raw = before.as_deref().unwrap_or("");
            check_fence(raw)?;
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
            if after != before {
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
            let segs = mcp.key_segments();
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
                    return Ok(vec![]);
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
            let after = if dsh {
                crate::dsh::render(
                    before.as_deref(),
                    enabled.then_some((&self.pcontext_bin, &args)),
                )?
            } else if enabled {
                let raw = before.as_deref();
                Some(match mcp.format {
                    ConfigFormat::Json if spec.id == "opencode" => {
                        crate::surgical::upsert_opencode_mcp(raw, &segs, &self.pcontext_bin, &args)?
                    }
                    ConfigFormat::Json if spec.id == "copilot" => {
                        crate::surgical::upsert_copilot_mcp(raw, &segs, &self.pcontext_bin, &args)?
                    }
                    ConfigFormat::Json => upsert_json_mcp(
                        raw,
                        &segs,
                        &self.pcontext_bin,
                        &args,
                        mcp.include_transport_field,
                    )?,
                    ConfigFormat::Toml => upsert_toml_mcp(raw, &segs, &self.pcontext_bin, &args)?,
                    ConfigFormat::Yaml => upsert_yaml_mcp(
                        raw,
                        &segs,
                        &self.pcontext_bin,
                        &args,
                        mcp.include_transport_field,
                    )?,
                })
            } else if let Some(raw) = before.as_deref() {
                let (clean, _) = match mcp.format {
                    ConfigFormat::Json => remove_json_mcp(raw, &segs)?,
                    ConfigFormat::Toml => remove_toml_mcp(raw, &segs)?,
                    ConfigFormat::Yaml => remove_yaml_mcp(raw, &segs)?,
                };
                Some(clean)
            } else {
                None
            };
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
        let _guard = store.lock("projection")?;
        let _skills = store.lock("skills")?;
        let mut next = binding.clone();
        let mcp_enabled = binding.projection.mcp && self.get(&binding.harness)?.mcp.is_some();
        let report = self.apply(store, binding, compiled, |outcome| {
            next.last_projected_fingerprint = outcome
                .skipped_conflicts
                .is_empty()
                .then(|| compiled.content_fingerprint.clone());
            next.last_projected_at = Some(chrono::Utc::now());
            next.last_projected_command = mcp_enabled.then(|| self.pcontext_bin.clone());
            store.save_binding(&next)?;
            Ok(())
        })?;
        *binding = next;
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
            mcp_removed: changes.iter().any(|c| !c.instructions),
        })
    }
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
