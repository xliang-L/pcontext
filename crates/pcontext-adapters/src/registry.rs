use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use pcontext_core::{CompiledContext, HarnessBinding, PContextStore};

use crate::builtins::builtin_specs;
use crate::error::{AdapterError, Result};
use crate::surgical::{
    apply_skill_symlinks, backup_file, expand_home, inspect_skill_sync,
    remove_all_managed_skill_links, remove_json_mcp, remove_managed_fence, remove_toml_mcp,
    remove_yaml_mcp, render_managed_skill_bundle, upsert_json_mcp, upsert_managed_fence,
    upsert_toml_mcp, upsert_yaml_mcp,
};
use crate::types::{
    AdapterSource, AdapterSpec, AttachPlan, AttachReport, ConfigFormat, DetachReport,
    HarnessDetection, InstructionMode, PlannedAction,
};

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
        fs::create_dir_all(store.adapters_dir())?;
        let path = store.adapters_dir().join(format!("{}.toml", spec.id));
        let rendered = toml::to_string_pretty(spec)
            .map_err(|e| AdapterError::InvalidConfig(spec.id.clone(), e.to_string()))?;
        fs::write(&path, rendered)?;
        Ok(path)
    }

    pub fn delete_custom_adapter(store: &PContextStore, id: &str) -> Result<bool> {
        pcontext_core::validate_id(id)?;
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
        vec![
            "--home".to_string(),
            store.root().display().to_string(),
            "mcp".to_string(),
            "--binding".to_string(),
            binding.harness.clone(),
        ]
    }

    pub fn plan_attach(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<AttachPlan> {
        let spec = self.get(&binding.harness)?;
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

        Ok(AttachPlan {
            harness: spec.id.clone(),
            display_name: spec.display_name.clone(),
            resolved_scenes: compiled.resolved_scenes.clone(),
            estimated_tokens: compiled.estimated_tokens,
            actions,
        })
    }

    pub fn attach(
        &self,
        store: &PContextStore,
        binding: &HarnessBinding,
        compiled: &CompiledContext,
    ) -> Result<AttachReport> {
        let spec = self.get(&binding.harness)?;
        let backups_root = store.backups_dir();
        let mut backups_created = Vec::new();
        let mut instructions_path = None;
        let mut skills_linked = Vec::new();
        let mut skills_skipped_conflicts = Vec::new();
        let mut stale_skills_removed = Vec::new();
        let mut mcp_config_path = None;

        // 1. Static instructions projection
        if binding.projection.static_instructions {
            if let Some(ref instr) = spec.instructions {
                let path = expand_home(&instr.path, &self.home_dir);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                if let Some(bak) = backup_file(&path, &backups_root, &spec.id)? {
                    backups_created.push(bak);
                }
                let updated = match instr.mode {
                    InstructionMode::ManagedFence => {
                        let existing = fs::read_to_string(&path).unwrap_or_default();
                        upsert_managed_fence(
                            &existing,
                            &binding.harness,
                            &compiled.resolved_scenes,
                            &compiled.static_markdown,
                        )
                    }
                    InstructionMode::SkillBundle => render_managed_skill_bundle(
                        &binding.harness,
                        &compiled.resolved_scenes,
                        &compiled.static_markdown,
                    ),
                };
                fs::write(&path, updated)?;
                instructions_path = Some(path);
            }
        }

        // 2. Collision-safe skills symlink projection
        if binding.projection.skills {
            if let Some(ref skills_spec) = spec.skills {
                let skills_dir = expand_home(&skills_spec.dir, &self.home_dir);
                let outcome =
                    apply_skill_symlinks(&skills_dir, &compiled.skills, &store.skills_dir())?;
                skills_linked = outcome.linked;
                skills_skipped_conflicts = outcome.skipped_conflicts;
                stale_skills_removed = outcome.stale_removed;
            }
        }

        // 3. Surgical MCP registration
        if binding.projection.mcp {
            if let Some(ref mcp) = spec.mcp {
                let path = expand_home(&mcp.path, &self.home_dir);
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                if let Some(bak) = backup_file(&path, &backups_root, &spec.id)? {
                    backups_created.push(bak);
                }
                let existing = fs::read_to_string(&path).ok();
                let segs = mcp.key_segments();
                let args = Self::mcp_args(store, binding);
                let rendered = match mcp.format {
                    ConfigFormat::Json => upsert_json_mcp(
                        existing.as_deref(),
                        &segs,
                        &self.pcontext_bin,
                        &args,
                        mcp.include_transport_field,
                    )?,
                    ConfigFormat::Toml => {
                        upsert_toml_mcp(existing.as_deref(), &segs, &self.pcontext_bin, &args)?
                    }
                    ConfigFormat::Yaml => upsert_yaml_mcp(
                        existing.as_deref(),
                        &segs,
                        &self.pcontext_bin,
                        &args,
                        mcp.include_transport_field,
                    )?,
                };
                fs::write(&path, rendered)?;
                mcp_config_path = Some(path);
            }
        }

        Ok(AttachReport {
            harness: spec.id.clone(),
            resolved_scenes: compiled.resolved_scenes.clone(),
            backups_created,
            instructions_path,
            skills_linked,
            skills_skipped_conflicts,
            stale_skills_removed,
            mcp_config_path,
        })
    }

    pub fn detach(&self, store: &PContextStore, harness_id: &str) -> Result<DetachReport> {
        let spec = self.get(harness_id)?;
        let backups_root = store.backups_dir();
        let mut backups_created = Vec::new();
        let mut instructions_cleaned = false;
        let mut skills_removed = Vec::new();
        let mut mcp_removed = false;

        // 1. Clean managed instructions
        if let Some(ref instr) = spec.instructions {
            let path = expand_home(&instr.path, &self.home_dir);
            if path.is_file() {
                match instr.mode {
                    InstructionMode::ManagedFence => {
                        let existing = fs::read_to_string(&path)?;
                        let (cleaned, changed) = remove_managed_fence(&existing);
                        if changed {
                            if let Some(bak) = backup_file(&path, &backups_root, &spec.id)? {
                                backups_created.push(bak);
                            }
                            if cleaned.trim().is_empty() {
                                fs::remove_file(&path)?;
                            } else {
                                fs::write(&path, cleaned)?;
                            }
                            instructions_cleaned = true;
                        }
                    }
                    InstructionMode::SkillBundle => {
                        let existing = fs::read_to_string(&path)?;
                        if existing.contains("managed_by: pcontext") {
                            if let Some(bak) = backup_file(&path, &backups_root, &spec.id)? {
                                backups_created.push(bak);
                            }
                            fs::remove_file(&path)?;
                            if let Some(parent) = path.parent() {
                                let _ = remove_if_empty(parent);
                            }
                            instructions_cleaned = true;
                        }
                    }
                }
            }
        }

        // 2. Remove managed skill symlinks only
        if let Some(ref skills_spec) = spec.skills {
            let skills_dir = expand_home(&skills_spec.dir, &self.home_dir);
            skills_removed = remove_all_managed_skill_links(&skills_dir, &store.skills_dir())?;
        }

        // 3. Remove surgical MCP entry
        if let Some(ref mcp) = spec.mcp {
            let path = expand_home(&mcp.path, &self.home_dir);
            if path.is_file() {
                let existing = fs::read_to_string(&path)?;
                let segs = mcp.key_segments();
                let (cleaned, changed) = match mcp.format {
                    ConfigFormat::Json => remove_json_mcp(&existing, &segs)?,
                    ConfigFormat::Toml => remove_toml_mcp(&existing, &segs)?,
                    ConfigFormat::Yaml => remove_yaml_mcp(&existing, &segs)?,
                };
                if changed {
                    if let Some(bak) = backup_file(&path, &backups_root, &spec.id)? {
                        backups_created.push(bak);
                    }
                    fs::write(&path, cleaned)?;
                    mcp_removed = true;
                }
            }
        }

        Ok(DetachReport {
            harness: spec.id.clone(),
            backups_created,
            instructions_cleaned,
            skills_removed,
            mcp_removed,
        })
    }
}

fn remove_if_empty(dir: &Path) -> std::io::Result<()> {
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}
