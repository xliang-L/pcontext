pub mod compiler;
pub mod error;
pub mod index;
pub mod markdown;
pub mod model;
pub mod store;

pub use compiler::{compile_for_binding, estimate_tokens, resolve_scenes, CompiledContext};
pub use error::{CoreError, Result};
pub use index::{SearchHit, SearchIndex};
pub use model::{
    slugify, validate_id, CandidateStatus, ContextItem, ContextKind, DistillSettings,
    HarnessBinding, HarvestConfig, HubConfig, InboxCandidate, ItemSource, ItemStatus, Priority,
    ProjectionConfig, Scene, SceneDefaults, SkillMeta, VaultAccess, VaultBindingPolicy,
    WritePolicy,
};
pub use store::{new_context_item, ApprovedOutcome, PContextStore};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use tempfile::TempDir;

    #[test]
    fn init_and_scene_inheritance_work() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        assert!(store.init().unwrap());
        assert!(!store.init().unwrap()); // idempotent

        let resolved = resolve_scenes(&store, &["coding".to_string()]).unwrap();
        assert_eq!(resolved, vec!["core", "coding"]);
    }

    #[test]
    fn cycle_detection_catches_bad_scene_graph() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        store
            .save_scene(&Scene {
                id: "a".into(),
                name: "A".into(),
                description: String::new(),
                inherits: vec!["b".into()],
                token_budget: 500,
                defaults: SceneDefaults::default(),
            })
            .unwrap();
        store
            .save_scene(&Scene {
                id: "b".into(),
                name: "B".into(),
                description: String::new(),
                inherits: vec!["a".into()],
                token_budget: 500,
                defaults: SceneDefaults::default(),
            })
            .unwrap();

        let err = resolve_scenes(&store, &["a".into()]).unwrap_err();
        assert!(matches!(err, CoreError::CycleDetected(_)));
    }

    #[test]
    fn fts5_search_enforces_scene_isolation() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        store
            .save_context_item(&new_context_item(
                "rust-errors".into(),
                ContextKind::Methodology,
                "Use thiserror in Rust crates".into(),
                vec!["coding".into()],
                Priority::High,
                "Prefer typed errors with thiserror in library crates.".into(),
            ))
            .unwrap();

        store
            .save_context_item(&new_context_item(
                "passport-note".into(),
                ContextKind::Memory,
                "Passport renewal schedule".into(),
                vec!["life-admin".into()],
                Priority::Normal,
                "Renew passport before Rust conference travel.".into(),
            ))
            .unwrap();

        let mut idx = SearchIndex::open_for_store(&store).unwrap();
        assert_eq!(idx.rebuild(&store).unwrap(), 2);

        // Coding-only search MUST NOT leak life-admin memory even though both mention "Rust"
        let coding_hits = idx
            .search("Rust", &["core".into(), "coding".into()], None, 10)
            .unwrap();
        assert_eq!(coding_hits.len(), 1);
        assert_eq!(coding_hits[0].id, "rust-errors");

        // Life-admin search returns passport-note
        let life_hits = idx
            .search("Rust", &["life-admin".into()], None, 10)
            .unwrap();
        assert_eq!(life_hits.len(), 1);
        assert_eq!(life_hits[0].id, "passport-note");
    }

    #[test]
    fn unicode_slugify_is_deterministic_and_collision_free() {
        let a = slugify("永远不要把明文身份证号提交到仓库");
        let b = slugify("以后统一使用 Rust 构建本地守护进程");
        let a2 = slugify("永远不要把明文身份证号提交到仓库");
        assert_eq!(a, a2);
        assert_ne!(a, b);
        validate_id(&a).unwrap();
        validate_id(&b).unwrap();
    }

    #[test]
    fn compiler_and_inbox_approval_roundtrip() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        store
            .create_skill(
                "rust-release",
                "Check clippy, tests, and changelog before tagging",
                &["coding".into()],
                "# Rust Release\nRun cargo test.",
            )
            .unwrap();

        store
            .add_inbox_candidate(&InboxCandidate {
                id: "prefer-surgical-diffs".into(),
                kind: ContextKind::Methodology,
                title: "Keep diffs surgical".into(),
                body: "Touch only files required for the user's request.".into(),
                scenes: vec!["coding".into()],
                priority: Priority::Critical,
                proposed_by: "claude-code".into(),
                created_at: Utc::now(),
                status: CandidateStatus::Pending,
                skill_name: None,
                is_vault_hint: false,
            })
            .unwrap();

        assert_eq!(store.list_inbox(true).unwrap().len(), 1);
        let item = store
            .approve_inbox_candidate("prefer-surgical-diffs", None)
            .unwrap();
        assert_eq!(item.id, "prefer-surgical-diffs");
        assert_eq!(store.list_inbox(true).unwrap().len(), 0);

        let binding = HarnessBinding::new("claude-code", vec!["coding".into()], VaultAccess::Deny);
        let compiled = compile_for_binding(&store, &binding).unwrap();
        assert_eq!(compiled.resolved_scenes, vec!["core", "coding"]);
        assert!(compiled.static_markdown.contains("Keep diffs surgical"));
        assert!(compiled.static_markdown.contains("rust-release"));
        assert_eq!(compiled.skills.len(), 1);
        assert!(!compiled.content_fingerprint.is_empty());
    }

    #[test]
    fn cjk_token_estimation_and_scene_reference_guard_and_item_edit() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        // CJK tokens should be significantly higher than chars / 4
        let zh = "以后永远不要在库代码里使用无类型错误，统一使用中文注释说明架构意图";
        let est = estimate_tokens(zh);
        assert!(est >= zh.chars().count());

        // Edit & archive context item
        store
            .save_context_item(&new_context_item(
                "edit-me".into(),
                ContextKind::Methodology,
                "Old title".into(),
                vec!["coding".into()],
                Priority::Normal,
                "Old body".into(),
            ))
            .unwrap();
        let updated = store
            .update_context_item(
                ContextKind::Methodology,
                "edit-me",
                Some("New title".into()),
                Some("New body".into()),
                Some(vec!["coding".into()]),
                Some(Priority::Critical),
                Some(ItemStatus::Archived),
            )
            .unwrap();
        assert_eq!(updated.title, "New title");
        assert_eq!(updated.priority, Priority::Critical);
        assert_eq!(updated.status, ItemStatus::Archived);

        // Scene delete guard blocks deleting scene referenced by binding
        let binding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
        store.save_binding(&binding).unwrap();
        let err = store.delete_scene("coding").unwrap_err();
        assert!(matches!(err, CoreError::SceneInUse { .. }));

        // Dirty-aware index sync skips redundant rebuild
        let mut idx = SearchIndex::open_for_store(&store).unwrap();
        assert!(idx.sync_if_stale(&store).unwrap());
        assert!(!idx.sync_if_stale(&store).unwrap());
    }
}
