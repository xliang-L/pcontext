use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::markdown::{parse_context_item, parse_skill_md, render_context_item};
use crate::model::{
    validate_id, CandidateStatus, ContextItem, ContextKind, HarnessBinding, HubConfig,
    InboxCandidate, ItemSource, ItemStatus, Priority, Scene, SceneDefaults, SkillMeta, VaultAccess,
};

#[derive(Debug, Clone)]
pub enum ApprovedOutcome {
    Context(ContextItem),
    Skill(SkillMeta),
}

#[derive(Debug, Clone)]
pub struct PContextStore {
    root: PathBuf,
}

impl PContextStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Resolve PContext home directory: `$PCONTEXT_HOME` or `~/.pcontext`.
    pub fn default_root() -> Result<PathBuf> {
        if let Ok(env_root) = std::env::var("PCONTEXT_HOME") {
            if !env_root.trim().is_empty() {
                return Ok(PathBuf::from(env_root));
            }
        }
        let home = dirs::home_dir().ok_or_else(|| {
            CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "could not resolve user home directory",
            ))
        })?;
        Ok(home.join(".pcontext"))
    }

    pub fn open_default() -> Result<Self> {
        Ok(Self::new(Self::default_root()?))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("pcontext.toml")
    }

    pub fn scenes_dir(&self) -> PathBuf {
        self.root.join("scenes")
    }

    pub fn bindings_dir(&self) -> PathBuf {
        self.root.join("bindings")
    }

    pub fn adapters_dir(&self) -> PathBuf {
        self.root.join("adapters")
    }

    pub fn memories_dir(&self) -> PathBuf {
        self.root.join("memories")
    }

    pub fn methodologies_dir(&self) -> PathBuf {
        self.root.join("methodologies")
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.root.join("skills")
    }

    pub fn inbox_dir(&self) -> PathBuf {
        self.root.join("inbox")
    }

    pub fn vault_dir(&self) -> PathBuf {
        self.root.join("vault")
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime")
    }

    pub fn index_db_path(&self) -> PathBuf {
        self.runtime_dir().join("index.sqlite")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.runtime_dir().join("backups")
    }

    pub fn is_initialized(&self) -> bool {
        self.config_path().is_file()
    }

    pub fn ensure_initialized(&self) -> Result<()> {
        if !self.is_initialized() {
            return Err(CoreError::NotInitialized(self.root.display().to_string()));
        }
        Ok(())
    }

    /// Idempotently initialize `~/.pcontext` directory tree, starter scenes, and `.gitignore`.
    pub fn init(&self) -> Result<bool> {
        let already_initialized = self.is_initialized();

        for dir in [
            self.root.clone(),
            self.scenes_dir(),
            self.bindings_dir(),
            self.adapters_dir(),
            self.memories_dir(),
            self.methodologies_dir(),
            self.skills_dir(),
            self.inbox_dir(),
            self.vault_dir().join("blobs"),
            self.runtime_dir().join("ephemeral"),
            self.backups_dir(),
        ] {
            fs::create_dir_all(dir)?;
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(self.vault_dir(), fs::Permissions::from_mode(0o700));
            let _ = fs::set_permissions(
                self.runtime_dir().join("ephemeral"),
                fs::Permissions::from_mode(0o700),
            );
        }

        let gitignore_path = self.root.join(".gitignore");
        if !gitignore_path.exists() {
            fs::write(
                gitignore_path,
                "# Never commit encrypted vault or local runtime state\nvault/\nruntime/\n.DS_Store\n",
            )?;
        }

        if !self.config_path().exists() {
            let cfg = HubConfig::default();
            fs::write(self.config_path(), toml::to_string_pretty(&cfg)?)?;
        }

        // Seed starter scenes only if missing
        for scene in starter_scenes() {
            let path = self.scenes_dir().join(format!("{}.toml", scene.id));
            if !path.exists() {
                fs::write(path, toml::to_string_pretty(&scene)?)?;
            }
        }

        Ok(!already_initialized)
    }

    pub fn load_config(&self) -> Result<HubConfig> {
        self.ensure_initialized()?;
        let raw = fs::read_to_string(self.config_path())?;
        Ok(toml::from_str(&raw)?)
    }

    pub fn save_config(&self, cfg: &HubConfig) -> Result<()> {
        self.ensure_initialized()?;
        fs::write(self.config_path(), toml::to_string_pretty(cfg)?)?;
        Ok(())
    }

    // ---- Scenes ----

    pub fn list_scenes(&self) -> Result<Vec<Scene>> {
        self.ensure_initialized()?;
        let mut scenes = BTreeMap::new();
        for entry in fs::read_dir(self.scenes_dir())? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                let raw = fs::read_to_string(&path)?;
                let scene: Scene = toml::from_str(&raw)?;
                scenes.insert(scene.id.clone(), scene);
            }
        }
        Ok(scenes.into_values().collect())
    }

    pub fn get_scene(&self, id: &str) -> Result<Scene> {
        self.ensure_initialized()?;
        validate_id(id)?;
        let path = self.scenes_dir().join(format!("{id}.toml"));
        if !path.exists() {
            return Err(CoreError::SceneNotFound(id.to_string()));
        }
        let raw = fs::read_to_string(path)?;
        Ok(toml::from_str(&raw)?)
    }

    pub fn save_scene(&self, scene: &Scene) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(&scene.id)?;
        let path = self.scenes_dir().join(format!("{}.toml", scene.id));
        fs::write(&path, toml::to_string_pretty(scene)?)?;
        Ok(path)
    }

    pub fn find_scene_references(&self, id: &str) -> Result<Vec<String>> {
        let mut refs = Vec::new();
        for s in self.list_scenes()? {
            if s.id != id && s.inherits.iter().any(|p| p == id) {
                refs.push(format!("scene:{}", s.id));
            }
        }
        for b in self.list_bindings()? {
            if b.scenes.iter().any(|sc| sc == id)
                || b.vault.allowed_scenes.iter().any(|sc| sc == id)
            {
                refs.push(format!("binding:{}", b.harness));
            }
        }
        for item in self.list_context_items(None)? {
            if item.status == ItemStatus::Active && item.scenes.iter().any(|sc| sc == id) {
                refs.push(format!("{}:{}", item.kind, item.id));
            }
        }
        for sk in self.list_skills()? {
            if sk.scenes.iter().any(|sc| sc == id) {
                refs.push(format!("skill:{}", sk.name));
            }
        }
        Ok(refs)
    }

    pub fn delete_scene(&self, id: &str) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(id)?;
        if id == "core" {
            return Err(CoreError::InvalidId(
                "cannot delete built-in 'core' scene".into(),
            ));
        }
        let refs = self.find_scene_references(id)?;
        if !refs.is_empty() {
            return Err(CoreError::SceneInUse {
                id: id.to_string(),
                references: refs,
            });
        }
        let path = self.scenes_dir().join(format!("{id}.toml"));
        if path.is_file() {
            fs::remove_file(path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    // ---- Memories & Methodologies (L1 & L2) ----

    fn item_dir(&self, kind: ContextKind) -> PathBuf {
        match kind {
            ContextKind::Memory => self.memories_dir(),
            ContextKind::Methodology => self.methodologies_dir(),
        }
    }

    pub fn save_context_item(&self, item: &ContextItem) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(&item.id)?;
        for scene in &item.scenes {
            validate_id(scene)?;
        }
        let dir = self.item_dir(item.kind);
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.md", item.id));
        let rendered = render_context_item(item)?;
        fs::write(&path, rendered)?;
        Ok(path)
    }

    pub fn get_context_item(&self, kind: ContextKind, id: &str) -> Result<ContextItem> {
        self.ensure_initialized()?;
        validate_id(id)?;
        let path = self.item_dir(kind).join(format!("{id}.md"));
        if !path.is_file() {
            return Err(CoreError::ItemNotFound {
                kind: kind.to_string(),
                id: id.to_string(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        parse_context_item(&raw, &path)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_context_item(
        &self,
        kind: ContextKind,
        id: &str,
        title: Option<String>,
        body: Option<String>,
        scenes: Option<Vec<String>>,
        priority: Option<Priority>,
        status: Option<ItemStatus>,
    ) -> Result<ContextItem> {
        let mut item = self.get_context_item(kind, id)?;
        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
            item.title = t;
        }
        if let Some(b) = body {
            item.body = b;
        }
        if let Some(scs) = scenes.filter(|v| !v.is_empty()) {
            for sc in &scs {
                validate_id(sc)?;
            }
            item.scenes = scs;
        }
        if let Some(p) = priority {
            item.priority = p;
        }
        if let Some(st) = status {
            item.status = st;
        }
        item.updated_at = Utc::now();
        self.save_context_item(&item)?;
        Ok(item)
    }

    pub fn delete_context_item(&self, kind: ContextKind, id: &str) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(id)?;
        let path = self.item_dir(kind).join(format!("{id}.md"));
        if path.is_file() {
            fs::remove_file(path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn list_context_items(&self, kind_filter: Option<ContextKind>) -> Result<Vec<ContextItem>> {
        self.ensure_initialized()?;
        let mut items = Vec::new();
        let kinds: Vec<ContextKind> = match kind_filter {
            Some(k) => vec![k],
            None => vec![ContextKind::Methodology, ContextKind::Memory],
        };

        for kind in kinds {
            let dir = self.item_dir(kind);
            if !dir.exists() {
                continue;
            }
            for entry in WalkDir::new(dir).min_depth(1).max_depth(2) {
                let entry = match entry {
                    Ok(e) => e,
                    Err(_) => continue,
                };
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("md") {
                    let raw = fs::read_to_string(path)?;
                    let item = parse_context_item(&raw, path)?;
                    items.push(item);
                }
            }
        }

        items.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    // ---- Skills (L3) ----

    pub fn list_skills(&self) -> Result<Vec<SkillMeta>> {
        self.ensure_initialized()?;
        let mut skills = BTreeMap::new();
        let dir = self.skills_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                let skill_md = path.join("SKILL.md");
                if skill_md.is_file() {
                    let raw = fs::read_to_string(&skill_md)?;
                    let meta = parse_skill_md(&raw, &path, &skill_md)?;
                    skills.insert(meta.name.clone(), meta);
                }
            }
        }
        Ok(skills.into_values().collect())
    }

    pub fn load_skill_body(&self, name: &str) -> Result<(SkillMeta, String)> {
        let skills = self.list_skills()?;
        let meta = skills
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| CoreError::SkillNotFound(name.to_string()))?;
        let raw = fs::read_to_string(&meta.skill_md_path)?;
        Ok((meta, raw))
    }

    pub fn create_skill(
        &self,
        name: &str,
        description: &str,
        scenes: &[String],
        body: &str,
    ) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(name)?;
        let skill_dir = self.skills_dir().join(name);
        fs::create_dir_all(&skill_dir)?;
        let skill_md = skill_dir.join("SKILL.md");
        let scenes_yaml = scenes
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let content = format!(
            "---\nname: {name}\ndescription: {}\nscenes: [{scenes_yaml}]\n---\n\n{}\n",
            serde_yaml::to_string(description)?.trim(),
            body.trim()
        );
        fs::write(&skill_md, content)?;
        Ok(skill_md)
    }

    pub fn update_skill(
        &self,
        name: &str,
        description: Option<String>,
        scenes: Option<Vec<String>>,
        body: Option<String>,
    ) -> Result<SkillMeta> {
        self.ensure_initialized()?;
        validate_id(name)?;
        let (meta, raw) = self.load_skill_body(name)?;
        let existing_body = crate::markdown::split_frontmatter(&raw, &meta.skill_md_path)
            .map(|(_, b)| b.to_string())
            .unwrap_or(raw);
        let new_desc = description.unwrap_or(meta.description);
        let new_scenes = scenes.filter(|v| !v.is_empty()).unwrap_or(meta.scenes);
        for sc in &new_scenes {
            validate_id(sc)?;
        }
        let new_body = body.unwrap_or(existing_body);
        self.create_skill(name, &new_desc, &new_scenes, &new_body)?;
        let (updated_meta, _) = self.load_skill_body(name)?;
        Ok(updated_meta)
    }

    pub fn delete_skill(&self, name: &str) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(name)?;
        let skill_dir = self.skills_dir().join(name);
        if skill_dir.is_dir() {
            fs::remove_dir_all(skill_dir)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    // ---- Bindings ----

    pub fn save_binding(&self, binding: &HarnessBinding) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(&binding.harness)?;
        let path = self
            .bindings_dir()
            .join(format!("{}.toml", binding.harness));
        fs::write(&path, toml::to_string_pretty(binding)?)?;
        Ok(path)
    }

    pub fn get_binding(&self, harness: &str) -> Result<HarnessBinding> {
        self.ensure_initialized()?;
        validate_id(harness)?;
        let path = self.bindings_dir().join(format!("{harness}.toml"));
        if !path.exists() {
            return Err(CoreError::BindingNotFound(harness.to_string()));
        }
        let raw = fs::read_to_string(path)?;
        Ok(toml::from_str(&raw)?)
    }

    pub fn delete_binding(&self, harness: &str) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(harness)?;
        let path = self.bindings_dir().join(format!("{harness}.toml"));
        if path.exists() {
            fs::remove_file(path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn list_bindings(&self) -> Result<Vec<HarnessBinding>> {
        self.ensure_initialized()?;
        let mut bindings = BTreeMap::new();
        for entry in fs::read_dir(self.bindings_dir())? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                let raw = fs::read_to_string(&path)?;
                let binding: HarnessBinding = toml::from_str(&raw)?;
                bindings.insert(binding.harness.clone(), binding);
            }
        }
        Ok(bindings.into_values().collect())
    }

    // ---- Review Inbox ----

    pub fn add_inbox_candidate(&self, candidate: &InboxCandidate) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(&candidate.id)?;
        let path = self.inbox_dir().join(format!("{}.toml", candidate.id));
        fs::write(&path, toml::to_string_pretty(candidate)?)?;
        Ok(path)
    }

    pub fn list_inbox(&self, pending_only: bool) -> Result<Vec<InboxCandidate>> {
        self.ensure_initialized()?;
        let mut out = Vec::new();
        for entry in fs::read_dir(self.inbox_dir())? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                let raw = fs::read_to_string(&path)?;
                let cand: InboxCandidate = toml::from_str(&raw)?;
                if !pending_only || cand.status == CandidateStatus::Pending {
                    out.push(cand);
                }
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(out)
    }

    pub fn approve_inbox_candidate(
        &self,
        candidate_id: &str,
        override_scenes: Option<Vec<String>>,
    ) -> Result<ContextItem> {
        self.approve_inbox_with_edits(candidate_id, None, None, override_scenes, None)
            .map(|res| match res {
                ApprovedOutcome::Context(item) => item,
                ApprovedOutcome::Skill(meta) => ContextItem {
                    id: meta.name.clone(),
                    kind: ContextKind::Methodology,
                    title: meta.name,
                    scenes: meta.scenes,
                    priority: Priority::High,
                    confidence: 1.0,
                    status: ItemStatus::Active,
                    source: None,
                    updated_at: Utc::now(),
                    body: meta.description,
                },
            })
    }

    /// Approve a Review Inbox candidate with optional inline edits or promotion into an L3 Skill bundle.
    #[allow(clippy::too_many_arguments)]
    pub fn approve_inbox_with_edits(
        &self,
        candidate_id: &str,
        override_title: Option<String>,
        override_body: Option<String>,
        override_scenes: Option<Vec<String>>,
        promote_as_skill: Option<String>,
    ) -> Result<ApprovedOutcome> {
        self.approve_inbox_full(
            candidate_id,
            override_title,
            override_body,
            override_scenes,
            None,
            None,
            promote_as_skill,
        )
    }

    /// Approve a Review Inbox candidate with full inline edits (kind, priority, title, body, scenes, or skill promotion).
    #[allow(clippy::too_many_arguments)]
    pub fn approve_inbox_full(
        &self,
        candidate_id: &str,
        override_title: Option<String>,
        override_body: Option<String>,
        override_scenes: Option<Vec<String>>,
        override_kind: Option<ContextKind>,
        override_priority: Option<Priority>,
        promote_as_skill: Option<String>,
    ) -> Result<ApprovedOutcome> {
        self.ensure_initialized()?;
        validate_id(candidate_id)?;
        let path = self.inbox_dir().join(format!("{candidate_id}.toml"));
        if !path.exists() {
            return Err(CoreError::CandidateNotFound(candidate_id.to_string()));
        }
        let raw = fs::read_to_string(&path)?;
        let mut cand: InboxCandidate = toml::from_str(&raw)?;

        let title = override_title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| cand.title.clone());
        let body = override_body
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| cand.body.clone());
        let scenes = override_scenes
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| cand.scenes.clone());
        let kind = override_kind.unwrap_or(cand.kind);
        let priority = override_priority.unwrap_or(cand.priority);

        let target_skill = promote_as_skill
            .filter(|s| !s.trim().is_empty())
            .or_else(|| cand.skill_name.clone());

        let outcome = if let Some(skill_slug) = target_skill {
            let safe_name = crate::model::slugify(&skill_slug);
            let skill_md_path = self.create_skill(&safe_name, &title, &scenes, &body)?;
            let dir = skill_md_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.skills_dir().join(&safe_name));
            ApprovedOutcome::Skill(SkillMeta {
                name: safe_name,
                description: title,
                scenes,
                dir,
                skill_md_path,
            })
        } else {
            let item = ContextItem {
                id: cand.id.clone(),
                kind,
                title,
                scenes,
                priority,
                confidence: 1.0,
                status: ItemStatus::Active,
                source: Some(ItemSource {
                    harness: cand.proposed_by.clone(),
                    session_id: None,
                    extracted_at: Some(cand.created_at),
                }),
                updated_at: Utc::now(),
                body,
            };
            self.save_context_item(&item)?;
            ApprovedOutcome::Context(item)
        };

        cand.status = CandidateStatus::Approved;
        fs::write(&path, toml::to_string_pretty(&cand)?)?;
        Ok(outcome)
    }

    pub fn dismiss_inbox_candidate(&self, candidate_id: &str) -> Result<()> {
        self.ensure_initialized()?;
        validate_id(candidate_id)?;
        let path = self.inbox_dir().join(format!("{candidate_id}.toml"));
        if !path.exists() {
            return Err(CoreError::CandidateNotFound(candidate_id.to_string()));
        }
        let raw = fs::read_to_string(&path)?;
        let mut cand: InboxCandidate = toml::from_str(&raw)?;
        cand.status = CandidateStatus::Dismissed;
        fs::write(&path, toml::to_string_pretty(&cand)?)?;
        Ok(())
    }
}

fn starter_scenes() -> Vec<Scene> {
    vec![
        Scene {
            id: "core".to_string(),
            name: "Core Identity & Preferences".to_string(),
            description: "Minimal always-on communication style, OS basics, and universal personal preferences."
                .to_string(),
            inherits: Vec::new(),
            token_budget: 800,
            defaults: SceneDefaults {
                vault_access: VaultAccess::Deny,
            },
        },
        Scene {
            id: "coding".to_string(),
            name: "Software Engineering".to_string(),
            description: "Coding conventions, architecture taste, debugging methodologies, and dev skills."
                .to_string(),
            inherits: vec!["core".to_string()],
            token_budget: 1800,
            defaults: SceneDefaults {
                vault_access: VaultAccess::Deny,
            },
        },
        Scene {
            id: "life-admin".to_string(),
            name: "Personal Admin & Identity".to_string(),
            description: "Personal forms, registrations, travel, and strictly gated L0 identity vault access."
                .to_string(),
            inherits: vec!["core".to_string()],
            token_budget: 1200,
            defaults: SceneDefaults {
                vault_access: VaultAccess::AskEachTime,
            },
        },
    ]
}

/// Convenience helper for creating a new active `ContextItem`.
pub fn new_context_item(
    id: String,
    kind: ContextKind,
    title: String,
    scenes: Vec<String>,
    priority: Priority,
    body: String,
) -> ContextItem {
    ContextItem {
        id,
        kind,
        title,
        scenes,
        priority,
        confidence: 1.0,
        status: ItemStatus::Active,
        source: None,
        updated_at: Utc::now(),
        body,
    }
}
