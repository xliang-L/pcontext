mod catalog;
pub use catalog::{AssetCount, AssetDirectory};
pub mod compiler;
pub mod endpoint;
pub mod error;
pub mod files;
pub mod guidance;
pub mod hooks;
pub mod index;
pub mod learning;
pub mod recall;
mod recall_terms;
pub use guidance::{Guidance, ProjectScope};
pub use model::ModelSource;
pub mod markdown;
pub mod model;
pub mod operations;
pub mod review;
pub use review::{ReviewAction, ReviewEdit};
pub mod scrubber;
pub mod store;
mod vault_scope;
pub use vault_scope::VaultScope;

pub use compiler::{
    compile_for_binding, estimate_tokens, resolve_scenes, CompilationSnapshot, CompiledContext,
};
pub use error::{CoreError, Result};
pub use index::{SearchHit, SearchIndex};
pub use model::{
    slugify, validate_id, CandidateStatus, ContextItem, ContextKind, DistillSettings,
    HarnessBinding, HarvestConfig, HubConfig, InboxCandidate, ItemSource, ItemStatus, Priority,
    ProjectBinding, ProjectionConfig, Scene, SceneDefaults, SkillMeta, VaultAccess,
    VaultBindingPolicy, WritePolicy,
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

        let mut parent = store.get_scene("coding").unwrap();
        let mut child = parent.clone();
        child.id = "child".into();
        child.inherits = vec![parent.id.clone()];
        store.save_scene(&child).unwrap();
        let original = std::fs::read(store.scenes_dir().join("coding.toml")).unwrap();
        for target in ["child", "absent", "coding"] {
            parent.inherits = vec![target.into()];
            assert!(store.save_scene(&parent).is_err());
            assert_eq!(
                std::fs::read(store.scenes_dir().join("coding.toml")).unwrap(),
                original
            );
        }
        assert_eq!(
            resolve_scenes(&store, &["child".into()]).unwrap(),
            ["core", "coding", "child"]
        );
    }

    #[test]
    fn cjk_recall_and_kind_filter_before_limit() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().into());
        store.init().unwrap();
        for i in 0..12 {
            store
                .create_context_item(&new_context_item(
                    format!("item-{i}"),
                    if i == 0 {
                        ContextKind::Memory
                    } else {
                        ContextKind::Methodology
                    },
                    "数据库变更前必须备份".into(),
                    vec![if i == 0 {
                        "coding".into()
                    } else {
                        "life-admin".into()
                    }],
                    Priority::High,
                    format!(
                        "{}任何生产环境迁移前，先测试全栈开发的Rust服务。",
                        "一".repeat(300)
                    ),
                ))
                .unwrap();
        }
        let mut idx = SearchIndex::open_for_store(&store).unwrap();
        idx.sync_if_stale(&store).unwrap();
        for q in [
            "备份",
            "生产环境",
            "全栈开发",
            "栈",
            "RUS",
            "全栈开发的rust",
            "备份 Rust",
            "",
        ] {
            let hits = idx
                .search(q, &["coding".into()], Some(ContextKind::Memory), 1)
                .unwrap();
            assert_eq!(hits.len(), 1, "query: {q}");
            assert_eq!(hits[0].id, "item-0");
            if q == "全栈开发" {
                assert!(hits[0].snippet.contains(q));
            }
        }
        assert!(idx
            .search("全栈开发", &["core".into()], None, 5)
            .unwrap()
            .is_empty());
        store
            .delete_context_item(ContextKind::Memory, "item-0")
            .unwrap();
        idx.sync_if_stale(&store).unwrap();
        assert!(idx
            .search("全栈开发", &["coding".into()], None, 5)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn skill_edits_preserve_metadata_and_update_projection() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().into());
        store.init().unwrap();
        let path = store
            .create_skill("test", "Hello", &["coding".into()], "old")
            .unwrap();
        std::fs::write(
            &path,
            "---\nname: test\nmetadata:\n  version: '7'\nscenes:\n  - coding\n---\nold",
        )
        .unwrap();
        let mut b = HarnessBinding::new("dsh", vec!["coding".into()], VaultAccess::AskEachTime);
        assert!(!compile_for_binding(&store, &b)
            .unwrap()
            .static_markdown
            .contains("pcontext_vault_list"));
        let mut scene = store.get_scene("coding").unwrap();
        scene.defaults.vault_access = VaultAccess::AskEachTime;
        store.save_scene(&scene).unwrap();
        b.write_policy = WritePolicy::ReadOnly;
        let before = compile_for_binding(&store, &b).unwrap();
        assert!(before.static_markdown.contains("pcontext_vault_request"));
        assert!(!before.static_markdown.contains("pcontext_memory_propose"));
        store
            .update_skill("test", None, None, Some("new".into()))
            .unwrap();
        assert!(std::fs::read_to_string(path).unwrap().contains("version:"));
        assert_ne!(
            before.content_fingerprint,
            compile_for_binding(&store, &b).unwrap().content_fingerprint
        );
        assert!(store
            .create_skill("test", "test", &["coding".into()], "overwrite")
            .is_err());
        b.vault.policy = VaultAccess::MetadataOnly;
        let md = compile_for_binding(&store, &b).unwrap().static_markdown;
        assert!(md.contains("pcontext_vault_list") && !md.contains("pcontext_vault_request"));
        for budget in [0, 30, 120, 150, 400] {
            b.projection.max_static_tokens = budget;
            assert!(compile_for_binding(&store, &b).unwrap().estimated_tokens <= budget);
        }
        b.projection.mcp = false;
        assert!(!compile_for_binding(&store, &b)
            .unwrap()
            .static_markdown
            .contains("pcontext_search"));
    }

    #[test]
    fn per_scene_budget_is_enforced_and_items_remain_searchable() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().into());
        store.init().unwrap();
        let mut coding = store.get_scene("coding").unwrap();
        coding.token_budget = 0;
        store.save_scene(&coding).unwrap();
        for sc in ["core", "coding"] {
            store
                .create_context_item(&new_context_item(
                    sc.into(),
                    ContextKind::Methodology,
                    format!("{sc} rule"),
                    vec![sc.into()],
                    Priority::High,
                    "数据库备份".into(),
                ))
                .unwrap();
        }
        let c = compile_for_binding(
            &store,
            &HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny),
        )
        .unwrap();
        assert!(c.static_markdown.contains("core rule"));
        assert!(!c.static_markdown.contains("coding rule"));
        assert_eq!((c.included_items, c.omitted_items), (1, 1));
        let mut index = SearchIndex::open_for_store(&store).unwrap();
        index.rebuild(&store).unwrap();
        assert_eq!(
            index
                .search("备份", &c.resolved_scenes, None, 20)
                .unwrap()
                .len(),
            2
        );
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
        assert_ne!(slugify("Rust 错误规范"), slugify("Rust 代码风格"));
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
                guidance: Default::default(),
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
                source_quote: None,
                source_model: None,
            })
            .unwrap();

        assert_eq!(store.list_inbox(true).unwrap().len(), 1);
        let item = store
            .approve_inbox_candidate("prefer-surgical-diffs", None)
            .unwrap();
        assert!(matches!(item, ApprovedOutcome::Context(item) if item.id=="prefer-surgical-diffs"));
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
