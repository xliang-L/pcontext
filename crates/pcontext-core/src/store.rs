use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::files::{create_new, write_atomic};
use crate::markdown::{parse_context_item, parse_skill_md, render_context_item};
use crate::model::{
    validate_id, CandidateStatus, ContextItem, ContextKind, HarnessBinding, HubConfig,
    InboxCandidate, ItemSource, ItemStatus, Priority, Scene, SceneDefaults, SkillMeta, VaultAccess,
};
use crate::{ReviewAction, ReviewEdit};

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
        let root = std::path::absolute(&root).unwrap_or(root);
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

    /// Configuration, bindings, runtime locks and the local index stay at the same
    /// paths. A first-run import publishes the whole content tree in one rename.
    pub fn library_root(&self) -> PathBuf {
        let imported = self.root.join("library");
        if imported.join(".pcontext-received").is_file() && !imported.is_symlink() {
            imported
        } else {
            self.root.clone()
        }
    }

    /// Only an untouched set of starter scenes and empty library folders qualify.
    /// Treat unrecognized files as user data, including an incomplete vault.
    pub fn can_activate_transfer(&self) -> Result<bool> {
        self.ensure_initialized()?;
        let destination = self.root.join("library");
        if destination.try_exists()?
            || destination.is_symlink()
            || !self.load_config()?.projects.is_empty()
        {
            return Ok(false);
        }
        for dir in [
            self.memories_dir(),
            self.methodologies_dir(),
            self.skills_dir(),
            self.inbox_dir(),
            self.bindings_dir(),
        ] {
            if dir.is_symlink() || fs::read_dir(dir)?.next().is_some() {
                return Ok(false);
            }
        }
        if self.vault_dir().is_symlink() || self.scenes_dir().is_symlink() {
            return Ok(false);
        }
        for entry in fs::read_dir(self.vault_dir())? {
            let entry = entry?;
            if entry.file_name() != "blobs"
                || !entry.file_type()?.is_dir()
                || fs::read_dir(entry.path())?.next().is_some()
            {
                return Ok(false);
            }
        }
        let defaults = starter_scenes();
        if fs::read_dir(self.scenes_dir())?.count() != defaults.len() {
            return Ok(false);
        }
        for scene in defaults {
            let path = self.scenes_dir().join(format!("{}.toml", scene.id));
            if path.is_symlink()
                || !path.is_file()
                || fs::read_to_string(path)? != toml::to_string_pretty(&scene)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn scenes_dir(&self) -> PathBuf {
        self.library_root().join("scenes")
    }

    pub fn bindings_dir(&self) -> PathBuf {
        self.root.join("bindings")
    }

    pub fn adapters_dir(&self) -> PathBuf {
        self.root.join("adapters")
    }

    pub fn memories_dir(&self) -> PathBuf {
        self.library_root().join("memories")
    }

    pub fn methodologies_dir(&self) -> PathBuf {
        self.library_root().join("methodologies")
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.library_root().join("skills")
    }

    pub fn inbox_dir(&self) -> PathBuf {
        self.library_root().join("inbox")
    }

    pub fn vault_dir(&self) -> PathBuf {
        self.library_root().join("vault")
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
            for dir in [self.runtime_dir(), self.vault_dir(), self.backups_dir()] {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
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
            write_atomic(&self.config_path(), toml::to_string_pretty(&cfg)?)?;
        }

        // Optional presets are first-run examples. An existing library may
        // intentionally contain only core, including after an import.
        for scene in starter_scenes() {
            if already_initialized && scene.id != "core" {
                continue;
            }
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
        write_atomic(&self.config_path(), toml::to_string_pretty(cfg)?)?;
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

    pub fn create_scene(&self, scene: &Scene) -> Result<PathBuf> {
        self.write_scene(scene, true, None)
    }

    pub fn save_scene(&self, scene: &Scene) -> Result<PathBuf> {
        self.write_scene(scene, false, None)
    }

    /// Editors must not resurrect a deleted scene or overwrite a newer permission change.
    pub fn update_scene(&self, scene: &Scene, expected: &Scene) -> Result<PathBuf> {
        self.write_scene(scene, false, Some(expected))
    }

    fn write_scene(
        &self,
        scene: &Scene,
        exclusive: bool,
        expected: Option<&Scene>,
    ) -> Result<PathBuf> {
        validate_id(&scene.id)?;
        let _guard = self.lock("scenes")?;
        if let Some(previous) = expected {
            if self.get_scene(&scene.id)? != *previous {
                return Err(CoreError::Conflict(
                    "场景已变更，请重新打开后编辑 / Scene changed. Reopen it before editing."
                        .into(),
                ));
            }
        }
        if scene.name.trim().is_empty() || (scene.id == "core" && !scene.inherits.is_empty()) {
            return Err(CoreError::Conflict(
                "Scene needs a name and core must have no parents".into(),
            ));
        }
        let mut graph: std::collections::HashMap<_, _> = self
            .list_scenes()?
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        graph.insert(scene.id.clone(), scene.clone());
        crate::compiler::resolve_graph(&graph, std::slice::from_ref(&scene.id))?;
        let path = self.scenes_dir().join(format!("{}.toml", scene.id));
        let rendered = toml::to_string_pretty(scene)?;
        if exclusive {
            create_new(&path, rendered)?;
        } else {
            write_atomic(&path, rendered)?;
        }
        Ok(path)
    }

    pub fn validate_scenes(&self, scenes: &[String]) -> Result<()> {
        if scenes.is_empty() {
            return Err(CoreError::Conflict("Select at least one scene".into()));
        }
        for scene in scenes {
            validate_id(scene)?;
        }
        crate::resolve_scenes(self, scenes)?;
        Ok(())
    }

    pub fn find_scene_references(&self, id: &str) -> Result<Vec<String>> {
        self.scene_references(id, false)
    }

    /// Show identifiable, non-private entries in the owner's deletion preview.
    /// CLI diagnostics and conflicts continue to use stable IDs.
    pub fn scene_reference_labels(&self, id: &str) -> Result<Vec<String>> {
        self.scene_references(id, true)
    }

    fn scene_references(&self, id: &str, show_titles: bool) -> Result<Vec<String>> {
        validate_id(id)?;
        let mut refs = Vec::new();
        for s in self.list_scenes()? {
            if s.id != id && s.inherits.iter().any(|p| p == id) {
                refs.push(format!("scene:{}", s.id));
            }
        }
        let cfg = self.load_config()?;
        if cfg.default_scene == id {
            refs.push("default:default_scene".into());
        }
        for project in cfg.projects {
            if project.scenes.iter().any(|s| s == id) {
                refs.push(format!("project:{}", project.path.display()));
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
            if item.scenes.iter().any(|sc| sc == id) {
                let label = if show_titles { item.title } else { item.id };
                refs.push(format!("{}:{label}", item.kind));
            }
        }
        for candidate in self.list_inbox(true)? {
            if candidate.scenes.iter().any(|sc| sc == id) {
                let label = if show_titles && !candidate.is_vault_hint {
                    candidate.title
                } else {
                    candidate.id
                };
                refs.push(format!("inbox:{label}"));
            }
        }
        for sk in self.list_skills()? {
            if sk.scenes.iter().any(|sc| sc == id) {
                refs.push(format!("skill:{}", sk.name));
            }
        }
        crate::catalog::private_references(self, id, &mut refs)?;
        Ok(refs)
    }

    pub fn delete_scene(&self, id: &str) -> Result<bool> {
        self.delete_scene_checked(id, None)
    }

    pub fn delete_scene_checked(&self, id: &str, expected: Option<&Scene>) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(id)?;
        if id == "core" {
            return Err(CoreError::Conflict(
                "基础场景可改名，不能删除 / The core scene can be renamed but cannot be deleted."
                    .into(),
            ));
        }
        // Follow migration's lock order. Recheck all references at commit time,
        // including concurrent project, approval and private record writes.
        let _settings = self.lock("settings")?;
        let _review = self.lock("review")?;
        let _skills = self.lock("skills")?;
        let _vault = self.lock("vault-write")?;
        let _scenes = self.lock("scenes")?;
        let _bindings = self.lock("bindings")?;
        let _content = self.lock("content-write")?;
        if let Some(previous) = expected {
            if self.get_scene(id)? != *previous {
                return Err(CoreError::Conflict(
                    "Scene changed. Review it again.".into(),
                ));
            }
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

    pub(crate) fn item_dir(&self, kind: ContextKind) -> PathBuf {
        match kind {
            ContextKind::Memory => self.memories_dir(),
            ContextKind::Methodology => self.methodologies_dir(),
        }
    }

    pub fn create_context_item(&self, item: &ContextItem) -> Result<PathBuf> {
        self.write_context_item(item, true)
    }

    pub fn save_context_item(&self, item: &ContextItem) -> Result<PathBuf> {
        self.write_context_item(item, false)
    }

    fn write_context_item(&self, item: &ContextItem, exclusive: bool) -> Result<PathBuf> {
        self.ensure_initialized()?;
        let _guard = self.lock("content-write")?;
        validate_id(&item.id)?;
        self.validate_scenes(&item.scenes)?;
        item.guidance.validate()?;
        crate::scrubber::validate_plaintext(&[&item.title, &item.body])?;
        if item.title.trim().is_empty() || item.body.trim().is_empty() {
            return Err(CoreError::Conflict("Title and body cannot be blank".into()));
        }
        let dir = self.item_dir(item.kind);
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.md", item.id));
        let rendered = render_context_item(item)?;
        if exclusive {
            create_new(&path, rendered)?;
        } else {
            write_atomic(&path, rendered)?;
        }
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
        let original = item.clone();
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
        if item.title != original.title
            || item.body != original.body
            || item.scenes != original.scenes
            || item.priority != original.priority
        {
            item.guidance.reviewed = false;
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
            if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.')
            {
                let skill_md = path.join("SKILL.md");
                if skill_md.is_file() {
                    let raw = fs::read_to_string(&skill_md)?;
                    let meta = parse_skill_md(&raw, &path, &skill_md)?;
                    validate_id(&meta.name)?;
                    if skills.insert(meta.name.clone(), meta).is_some() {
                        return Err(CoreError::Conflict(format!(
                            "Duplicate skill name in {}",
                            path.display()
                        )));
                    }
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
        self.create_guided_skill(name, description, scenes, body, &crate::Guidance::default())
    }

    fn create_guided_skill(
        &self,
        name: &str,
        description: &str,
        scenes: &[String],
        body: &str,
        guidance: &crate::Guidance,
    ) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(name)?;
        guidance.validate()?;
        let _guard = self.lock("skills")?;
        self.validate_scenes(scenes)?;
        let skill_dir = self.skills_dir().join(name);
        if skill_dir.is_symlink() || self.list_skills()?.iter().any(|s| s.name == name) {
            return Err(CoreError::Conflict(format!(
                "Skill '{name}' already exists. Use skill edit."
            )));
        }
        fs::create_dir_all(&skill_dir)?;
        let skill_md = skill_dir.join("SKILL.md");
        let extra = if guidance.is_empty() {
            None
        } else {
            Some(format!(
                "---\n{}---\n",
                serde_yaml::to_string(&serde_json::json!({"pcontext":guidance}))?
            ))
        };
        let content =
            crate::markdown::render_skill_md(extra.as_deref(), name, description, scenes, body)?;
        create_new(&skill_md, content)?;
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
        let _guard = self.lock("skills")?;
        let (meta, raw) = self.load_skill_body(name)?;
        let existing_body = crate::markdown::split_frontmatter(&raw, &meta.skill_md_path)
            .map(|(_, b)| b.to_string())
            .unwrap_or_else(|_| raw.clone());
        let modified = description.as_ref().is_some_and(|d| d != &meta.description)
            || scenes
                .as_ref()
                .is_some_and(|s| !s.is_empty() && s != &meta.scenes)
            || body
                .as_ref()
                .is_some_and(|b| b.trim() != existing_body.trim());
        let new_desc = description.unwrap_or(meta.description);
        let new_scenes = scenes.filter(|v| !v.is_empty()).unwrap_or(meta.scenes);
        self.validate_scenes(&new_scenes)?;
        let new_body = body.unwrap_or(existing_body);
        let mut content =
            crate::markdown::render_skill_md(Some(&raw), name, &new_desc, &new_scenes, &new_body)?;
        if modified && meta.guidance.reviewed {
            let mut guidance = meta.guidance;
            guidance.reviewed = false;
            content = crate::markdown::with_guidance(&content, &meta.skill_md_path, &guidance)?;
        }
        let updated_meta = parse_skill_md(&content, &meta.dir, &meta.skill_md_path)?;
        write_atomic(&meta.skill_md_path, content)?;
        Ok(updated_meta)
    }

    pub fn delete_skill(&self, name: &str) -> Result<bool> {
        self.ensure_initialized()?;
        validate_id(name)?;
        let _guard = self.lock("skills")?;
        if let Some(skill) = self.list_skills()?.into_iter().find(|s| s.name == name) {
            let dir = self.backups_dir().join("skills");
            fs::create_dir_all(&dir)?;
            fs::rename(
                skill.dir,
                dir.join(format!(
                    "{}-{}",
                    name,
                    Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                )),
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    // ---- Bindings ----

    pub fn save_binding(&self, binding: &HarnessBinding) -> Result<PathBuf> {
        self.ensure_initialized()?;
        validate_id(&binding.harness)?;
        let _guard = self.lock("bindings")?;
        self.validate_scenes(&binding.scenes)?;
        if !binding.vault.allowed_scenes.is_empty() {
            self.validate_scenes(&binding.vault.allowed_scenes)?;
        }
        let path = self
            .bindings_dir()
            .join(format!("{}.toml", binding.harness));
        write_atomic(&path, toml::to_string_pretty(binding)?)?;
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
        let binding: HarnessBinding = toml::from_str(&raw)?;
        if binding.harness != harness {
            return Err(CoreError::Conflict(format!(
                "Binding ID does not match {harness}.toml"
            )));
        }
        Ok(binding)
    }

    pub fn delete_binding(&self, harness: &str) -> Result<bool> {
        self.ensure_initialized()?;
        let _guard = self.lock("bindings")?;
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
                if path.file_stem().and_then(|v| v.to_str()) != Some(binding.harness.as_str()) {
                    return Err(CoreError::Conflict(format!(
                        "Binding ID does not match {}",
                        path.display()
                    )));
                }
                bindings.insert(binding.harness.clone(), binding);
            }
        }
        Ok(bindings.into_values().collect())
    }

    // ---- Review Inbox ----

    pub fn add_inbox_candidate(&self, candidate: &InboxCandidate) -> Result<PathBuf> {
        self.ensure_initialized()?;
        let _guard = self.lock("content-write")?;
        validate_id(&candidate.id)?;
        self.validate_scenes(&candidate.scenes)?;
        candidate.guidance.validate()?;
        crate::scrubber::validate_plaintext(&[
            &candidate.title,
            &candidate.body,
            candidate.source_quote.as_deref().unwrap_or(""),
            candidate.source_model.as_deref().unwrap_or(""),
        ])?;
        let path = self.inbox_dir().join(format!("{}.toml", candidate.id));
        create_new(&path, toml::to_string_pretty(candidate)?)?;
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
    ) -> Result<ApprovedOutcome> {
        self.approve_inbox_with_edits(candidate_id, None, None, override_scenes, None)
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
        self.review(
            candidate_id,
            ReviewEdit {
                title: override_title,
                body: override_body,
                scenes: override_scenes,
                kind: override_kind,
                priority: override_priority,
                promote_as_skill,
                ..Default::default()
            },
        )
    }

    pub fn review(&self, candidate_id: &str, edit: ReviewEdit) -> Result<ApprovedOutcome> {
        let mut op = crate::operations::Operation::start(self, "approve");
        let _guard = self.lock("review")?;
        validate_id(candidate_id)?;
        let path = self.inbox_dir().join(format!("{candidate_id}.toml"));
        if !path.exists() {
            return Err(CoreError::CandidateNotFound(candidate_id.to_string()));
        }
        let raw = fs::read_to_string(&path)?;
        let mut cand: InboxCandidate = toml::from_str(&raw)?;

        if cand.status != CandidateStatus::Pending {
            return Err(CoreError::Conflict("Candidate already reviewed".into()));
        }
        if cand.is_vault_hint {
            return Err(CoreError::Conflict(
                "Save the credential in the vault or dismiss this reminder".into(),
            ));
        }
        let title = edit.title.unwrap_or_else(|| cand.title.clone());
        let body = edit.body.unwrap_or_else(|| cand.body.clone());
        let scenes = edit.scenes.unwrap_or_else(|| cand.scenes.clone());
        let priority = edit.priority.unwrap_or(cand.priority);
        let kind = edit.kind.unwrap_or(cand.kind);
        self.validate_scenes(&scenes)?;
        if title.trim().is_empty() || body.trim().is_empty() {
            return Err(CoreError::Conflict("Title and body cannot be empty".into()));
        }
        crate::scrubber::validate_plaintext(&[&title, &body])?;
        let target_skill = edit
            .promote_as_skill
            .or_else(|| cand.skill_name.clone())
            .filter(|s| !s.trim().is_empty());
        if target_skill.is_some() && edit.action != ReviewAction::Create {
            return Err(CoreError::Conflict(
                "An existing context entry cannot be replaced by a skill".into(),
            ));
        }
        let checked_guidance = cand.guidance.clone();
        if let Some(trigger) = edit.trigger {
            cand.guidance.trigger = trigger.trim().to_owned();
        }
        if let Some(rationale) = edit.rationale {
            cand.guidance.rationale = rationale.trim().to_owned();
        }
        if let Some(except) = edit.except {
            cand.guidance.except = except.trim().to_owned();
        }
        if let Some(path) = edit.project_dir {
            if edit.share_across_projects {
                return Err(CoreError::Conflict("Choose a project or share".into()));
            }
            cand.guidance.project = Some(crate::ProjectScope::at(&path).ok_or_else(|| {
                CoreError::Conflict(
                    "Use an existing absolute project path / 请选择有效的项目绝对路径".into(),
                )
            })?);
        }
        if edit.share_across_projects {
            cand.guidance.project = None;
        }
        cand.guidance.validate()?;
        if cand.guidance.trigger.is_empty() && !cand.guidance.except.is_empty() {
            return Err(CoreError::Conflict(
                "A conditional rule needs a trigger / 有例外时请填写适用条件".into(),
            ));
        }
        // An independent verdict applies only to the exact proposal that was checked.
        cand.guidance.reviewed &= checked_guidance == cand.guidance
            && title == cand.title
            && body == cand.body
            && kind == cand.kind
            && scenes == cand.scenes
            && target_skill == cand.skill_name
            && priority == cand.priority;
        cand.guidance.review_id = cand.id.clone();
        cand.guidance.replaces = edit.target_id.clone().unwrap_or_default();
        cand.title = title.clone();
        cand.body = body.clone();
        cand.kind = kind;
        cand.priority = priority;
        cand.scenes = scenes.clone();
        cand.skill_name = target_skill.clone();
        let outcome = if let Some(skill_slug) = target_skill {
            let safe_name = crate::model::slugify(&skill_slug);
            let skill_md_path =
                self.create_guided_skill(&safe_name, &title, &scenes, &body, &cand.guidance)?;
            let dir = skill_md_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.skills_dir().join(&safe_name));
            ApprovedOutcome::Skill(SkillMeta {
                guidance: cand.guidance.clone(),
                name: safe_name,
                description: title,
                scenes,
                dir,
                skill_md_path,
            })
        } else {
            let mut item = ContextItem {
                guidance: cand.guidance.clone(),
                id: cand.id.clone(),
                kind,
                title,
                scenes,
                priority,
                confidence: 1.0,
                status: ItemStatus::Active,
                source: Some(ItemSource {
                    harness: cand.proposed_by.clone(),
                    session_id: (!cand.guidance.session.is_empty())
                        .then(|| cand.guidance.session.clone()),
                    extracted_at: Some(cand.created_at),
                }),
                updated_at: Utc::now(),
                body,
            };
            match edit.action {
                ReviewAction::Create => {
                    if edit.target_id.is_some() {
                        return Err(CoreError::Conflict(
                            "Select update or supersede to change another entry".into(),
                        ));
                    }
                    self.create_context_item(&item)?;
                }
                ReviewAction::Update | ReviewAction::Supersede => {
                    let target = edit.target_id.as_deref().ok_or_else(|| {
                        CoreError::Conflict("Choose the existing entry to update".into())
                    })?;
                    let mut old = self.get_context_item(kind, target)?;
                    if old.guidance.scope() != item.guidance.scope() {
                        return Err(CoreError::Conflict("Project scopes differ. Create a separate entry. / 项目范围不同，请单独创建。".into()));
                    }
                    if old.status != ItemStatus::Active
                        || edit
                            .expected_updated_at
                            .is_some_and(|t| t != old.updated_at)
                    {
                        return Err(CoreError::Conflict(
                            "Entry changed. Reload its current version before approving.".into(),
                        ));
                    }
                    let backups = self.backups_dir().join("context").join(kind.to_string());
                    fs::create_dir_all(&backups)?;
                    let backup = backups.join(format!(
                        "{}-{}.md",
                        target,
                        Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                    ));
                    create_new(&backup, render_context_item(&old)?)?;
                    if edit.action == ReviewAction::Update {
                        item.id = old.id;
                        self.save_context_item(&item)?;
                    } else {
                        self.create_context_item(&item)?;
                        old.status = ItemStatus::Archived;
                        old.updated_at = Utc::now();
                        if let Err(err) = self.save_context_item(&old) {
                            self.delete_context_item(kind, &item.id)?;
                            return Err(err);
                        }
                    }
                }
            }
            ApprovedOutcome::Context(item)
        };

        cand.status = CandidateStatus::Approved;
        write_atomic(&path, toml::to_string_pretty(&cand)?)?;
        op.finish(false, &[]);
        Ok(outcome)
    }

    pub fn dismiss_inbox_candidate(&self, candidate_id: &str) -> Result<()> {
        let mut op = crate::operations::Operation::start(self, "dismiss");
        let _guard = self.lock("review")?;
        validate_id(candidate_id)?;
        let path = self.inbox_dir().join(format!("{candidate_id}.toml"));
        if !path.exists() {
            return Err(CoreError::CandidateNotFound(candidate_id.to_string()));
        }
        let raw = fs::read_to_string(&path)?;
        let mut cand: InboxCandidate = toml::from_str(&raw)?;
        if cand.status != CandidateStatus::Pending {
            return Err(CoreError::Conflict("Candidate already reviewed".into()));
        }
        cand.status = CandidateStatus::Dismissed;
        write_atomic(&path, toml::to_string_pretty(&cand)?)?;
        op.finish(false, &[]);
        Ok(())
    }
}

/// A changed label or description changes model routing even when the ID,
/// limits and mounts stay the same.
pub fn uses_starter_descriptions(scenes: &[Scene]) -> bool {
    let defaults = starter_scenes();
    scenes.len() == defaults.len()
        && defaults.iter().all(|default| {
            scenes.iter().any(|scene| {
                scene.id == default.id
                    && scene.name == default.name
                    && scene.description == default.description
            })
        })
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
        guidance: Default::default(),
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
