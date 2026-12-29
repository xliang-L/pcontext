use chrono::Utc;
use pcontext_core::{
    review::{suggestions, Seen},
    *,
};
use tempfile::TempDir;

fn proposal(id: &str, text: &str) -> InboxCandidate {
    InboxCandidate {
        guidance: Default::default(),
        id: id.into(),
        title: "数据库变更".into(),
        body: text.into(),
        kind: ContextKind::Methodology,
        scenes: vec!["coding".into()],
        proposed_by: "fixture".into(),
        priority: Priority::High,
        status: CandidateStatus::Pending,
        created_at: Utc::now(),
        skill_name: None,
        is_vault_hint: false,
        source_quote: None,
        source_model: None,
    }
}

#[test]
fn review_receipts_exclude_private_values_and_do_not_change_review_semantics() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().into());
    store.init().unwrap();
    let cand = proposal("private-id", "private body");
    store.add_inbox_candidate(&cand).unwrap();
    store.dismiss_inbox_candidate(&cand.id).unwrap();
    assert!(store.dismiss_inbox_candidate(&cand.id).is_err());
    let rows = operations::recent(&store).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].action, "dismiss");
    assert_eq!(rows[0].outcome, "failed");
    assert_eq!(rows[1].outcome, "ok");
    let log = store.runtime_dir().join("operations.jsonl");
    let raw = std::fs::read_to_string(&log).unwrap();
    for private in [&cand.id, &cand.body, &cand.title] {
        assert!(!raw.contains(private));
    }
    std::fs::write(&log, raw.repeat(100)).unwrap();
    operations::Operation::start(&store, "sync").finish(true, &[("skipped", 3)]);
    let rows = operations::recent(&store).unwrap();
    assert_eq!(rows[0].outcome, "partial");
    assert_eq!(rows[0].counts["skipped"], 3);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 200);
    std::fs::write(&log, "invalid log").unwrap();
    store
        .add_inbox_candidate(&proposal("second", "text"))
        .unwrap();
    store.dismiss_inbox_candidate("second").unwrap();
    assert!(store.list_inbox(true).unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "invalid log");
}

#[test]
fn can_update_or_supersede_without_duplicates_or_unreviewed_changes() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().into());
    store.init().unwrap();
    let old = new_context_item(
        "original".into(),
        ContextKind::Methodology,
        "数据库变更".into(),
        vec!["coding".into()],
        Priority::Normal,
        "迁移数据库时先留存备份".into(),
    );
    store.create_context_item(&old).unwrap();
    let edit = proposal("next", "迁移数据库时先留存备份并演练回滚");
    let mut seen = Seen::load(&store).unwrap();
    assert!(!seen.reserve(&mut proposal("copy", "迁移数据库时先留存备份。")));
    assert!(seen.reserve(&mut proposal("original", &edit.body)));
    store.add_inbox_candidate(&edit).unwrap();
    let active = store.list_context_items(None).unwrap();
    let related = suggestions(&store.list_inbox(true).unwrap(), &active);
    assert_eq!(related["next"].id, old.id);
    let change = |expected| ReviewEdit {
        action: ReviewAction::Update,
        target_id: Some(old.id.clone()),
        expected_updated_at: expected,
        ..Default::default()
    };
    assert!(store.review("next", change(Some(Utc::now()))).is_err());
    assert_eq!(store.list_inbox(true).unwrap().len(), 1);
    store.review("next", change(Some(old.updated_at))).unwrap();
    assert!(store.dismiss_inbox_candidate("next").is_err());
    assert_eq!(
        store.get_context_item(old.kind, "original").unwrap().body,
        edit.body
    );
    assert_eq!(
        std::fs::read_dir(store.backups_dir().join("context/methodology"))
            .unwrap()
            .count(),
        1
    );
    store
        .add_inbox_candidate(&proposal("final", "每次先演练恢复和回滚"))
        .unwrap();
    store
        .review(
            "final",
            ReviewEdit {
                action: ReviewAction::Supersede,
                target_id: Some(old.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        store.get_context_item(old.kind, "original").unwrap().status,
        ItemStatus::Archived
    );
    assert_eq!(
        store.get_context_item(old.kind, "final").unwrap().status,
        ItemStatus::Active
    );
    assert!(store.review("final", Default::default()).is_err());
}

#[test]
fn reminders_and_raw_secrets_cannot_be_approved_to_plaintext() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().into());
    store.init().unwrap();
    let mut hint = proposal("private", "敏感资料已脱敏");
    hint.is_vault_hint = true;
    store.add_inbox_candidate(&hint).unwrap();
    assert!(store.review("private", Default::default()).is_err());
    assert_eq!(store.list_inbox(true).unwrap().len(), 1);
    assert!(store
        .add_inbox_candidate(&proposal("secret", "不要保留密钥：DEMOSECRET123456"))
        .is_err());
    assert!(store
        .add_inbox_candidate(&proposal(
            "secret",
            "中文前缀sk-EXAMPLEKEY1234567890123456789中文后缀"
        ))
        .is_err());
    assert!(store.list_context_items(None).unwrap().is_empty());
}

#[test]
fn dashboard_reads_preserve_scene_scope_and_a_new_refresh_observes_edits() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().into());
    store.init().unwrap();
    let coding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let life = HarnessBinding::new("dsh", vec!["life-admin".into()], VaultAccess::Deny);
    let initial = CompilationSnapshot::load(&store).unwrap();
    let note = new_context_item(
        "life".into(),
        ContextKind::Memory,
        "Train".into(),
        vec!["life-admin".into()],
        Priority::Normal,
        "Fixture schedule".into(),
    );
    store.create_context_item(&note).unwrap();
    let fresh = CompilationSnapshot::load(&store).unwrap();
    assert_eq!(initial.item_count(ContextKind::Memory, false), 0);
    assert_eq!(fresh.item_count(ContextKind::Memory, false), 1);
    assert_eq!(initial.compile(&life).unwrap().included_items, 0);
    assert_eq!(fresh.compile(&coding).unwrap().included_items, 0);
    assert_eq!(fresh.compile(&life).unwrap().included_items, 1);
    assert_eq!(
        fresh.compile(&coding).unwrap().content_fingerprint,
        compile_for_binding(&store, &coding)
            .unwrap()
            .content_fingerprint
    );
}
