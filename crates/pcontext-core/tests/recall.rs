use pcontext_core::{
    hooks,
    learning::Feedback,
    recall::{self, Tune},
    *,
};
use serde_json::json;
use tempfile::TempDir;

fn setup() -> (TempDir, PContextStore, HarnessBinding) {
    let root = TempDir::new().unwrap();
    let store = PContextStore::new(root.path().join("hub"));
    store.init().unwrap();
    let mut binding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    binding.recall = true;
    store.save_binding(&binding).unwrap();
    (root, store, binding)
}
fn item(key: &str, title: &str, body: &str) -> ContextItem {
    new_context_item(
        key.into(),
        ContextKind::Methodology,
        title.into(),
        vec!["coding".into()],
        Priority::Normal,
        body.into(),
    )
}

#[test]
fn only_approved_context_is_expanded_within_permissions() {
    let (root, store, binding) = setup();
    let mut release = item(
        "release",
        "发布要求",
        "每次游戏发布前必须在真机上验证，浏览器通过不视为真机通过。",
    );
    release.guidance.project = ProjectScope::at(root.path());
    release.guidance.cues = vec!["发布检查".into(), "真机测试".into()];
    let no_hint = "打包前怎么验收";
    assert!(
        recall::select(&store, &binding, Some(root.path()), no_hint, None)
            .unwrap()
            .is_empty()
    );
    store.create_context_item(&release).unwrap();
    for query in [
        "真机测试",
        "用手机实测一下",
        "帮我检查这款手游能不能上架",
        no_hint,
        "verify on a mobile device",
    ] {
        let hits = recall::select(&store, &binding, Some(root.path()), query, None).unwrap();
        assert_eq!(hits.len(), 1, "{query}");
        assert!(recall::select(&store, &binding, None, query, None)
            .unwrap()
            .is_empty());
        assert!(
            recall::select(&store, &binding, Some(store.root()), query, None)
                .unwrap()
                .is_empty()
        );
    }
    for query in [
        "帮我检查这款显示器的颜色",
        "给我推荐一间安静的酒店",
        "更新接口参数的注释",
        "真机测试只是一段需要翻译的文字",
        "play a game",
        "请问这个怎么操作",
    ] {
        assert!(
            recall::select(&store, &binding, Some(root.path()), query, None)
                .unwrap()
                .is_empty(),
            "{query}"
        );
    }
    store
        .create_context_item(&item("node", "pnpm", "pnpm test"))
        .unwrap();
    for query in ["npm", "latest", "please do this for me"] {
        assert!(
            recall::select(&store, &binding, None, query, None)
                .unwrap()
                .is_empty(),
            "{query}"
        );
    }
    assert_eq!(
        recall::select(&store, &binding, None, "请执行pnpm", None)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn delivered_versions_respect_count_budget_and_session_reset() {
    let (_root, store, binding) = setup();
    for i in 0..5 {
        let mut row = item(
            &format!("check-{i}"),
            "检查构建",
            &format!("步骤 {i} {}", "确定平台".repeat(37)),
        );
        row.guidance.trigger = "平台构建".into();
        store.create_context_item(&row).unwrap();
    }
    let preview = recall::select(&store, &binding, None, "平台构建", None).unwrap();
    assert!((1..=3).contains(&preview.len()));
    assert!(recall::library(&store)
        .unwrap()
        .iter()
        .all(|r| r.stats.shown == 0));
    let prompt =
        json!({"hook_event_name":"UserPromptSubmit","session_id":"example","prompt":"平台构建"});
    let mut count = 0;
    for _ in 0..6 {
        if let Some(msg) = hooks::handle(&store, "codex", &prompt).unwrap() {
            let text = msg["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap();
            assert!(estimate_tokens(text) <= recall::BUDGET);
            let n = text.matches("[methodology:").count();
            assert!((1..=3).contains(&n));
            count += n;
        }
    }
    assert_eq!(count, 5);
    assert!(recall::library(&store)
        .unwrap()
        .iter()
        .all(|r| r.stats.shown == 1));
    let compact =
        json!({"hook_event_name":"SessionStart","session_id":"example","source":"compact"});
    hooks::handle(&store, "codex", &compact).unwrap();
    assert!(hooks::handle(&store, "codex", &prompt).unwrap().is_some());
}

#[test]
fn long_entries_do_not_lose_exceptions_and_access_is_checked_on_read() {
    let (root, store, mut binding) = setup();
    let mut long = item(
        "docs",
        "文档清单",
        &format!("{}END_OF_RULE", "先复核表格，再提交。".repeat(450)),
    );
    long.guidance = Guidance {
        trigger: "起草文档".into(),
        except: "紧急通报".into(),
        project: ProjectScope::at(root.path()),
        reviewed: true,
        ..Default::default()
    };
    store.create_context_item(&long).unwrap();
    let query = recall::select(&store, &binding, Some(root.path()), "起草文档", None).unwrap();
    let hit = &query[0];
    assert!(hit.text.contains("--detail"));
    assert!(!hit.text.contains("先复核"));
    let rendered = recall::detail(&store, &binding, root.path(), &hit.version).unwrap();
    assert!(rendered.contains("紧急通报") && rendered.contains("END_OF_RULE"));
    assert!(recall::detail(&store, &binding, store.root(), &hit.version).is_err());
    binding.recall = false;
    assert!(recall::detail(&store, &binding, root.path(), &hit.version).is_err());
    binding.recall = true;
    binding.scenes = vec!["life-admin".into()];
    assert!(recall::detail(&store, &binding, root.path(), &hit.version).is_err());
    binding.scenes = vec!["coding".into()];
    recall::rate(&store, &hit.version, Feedback::Helpful).unwrap();
    recall::tune(
        &store,
        Tune {
            key: hit.key.clone(),
            version: hit.version.clone(),
            trigger: Some("修订文档".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(recall::detail(&store, &binding, root.path(), &hit.version).is_err());
    assert!(recall::rate(&store, &hit.version, Feedback::Harmful).is_err());
    let current = recall::library(&store).unwrap().pop().unwrap();
    assert!(!current.guidance.reviewed);
    assert_eq!(current.stats.helpful, 0);
}

#[test]
fn task_hints_and_priority_change_what_is_written_to_disk() {
    let (_root, store, mut binding) = setup();
    for (id, priority) in [("must", Priority::Critical), ("usually", Priority::Normal)] {
        let mut row = item(id, id, id);
        row.guidance.trigger = "release".into();
        row.guidance.except = "dry-run".into();
        row.priority = priority;
        store.create_context_item(&row).unwrap();
    }
    let compiled = compile_for_binding(&store, &binding).unwrap();
    assert!(
        compiled.static_markdown.contains("must") && compiled.static_markdown.contains("dry-run")
    );
    assert!(!compiled.static_markdown.contains("usually"));
    binding.recall = false;
    assert!(compile_for_binding(&store, &binding)
        .unwrap()
        .static_markdown
        .contains("usually"));
}

#[test]
fn similar_actions_with_distinct_exceptions_do_not_collapse() {
    let (_root, store, _binding) = setup();
    let mut seen = review::Seen::load(&store).unwrap();
    let mut row = InboxCandidate {
        id: "item".into(),
        kind: ContextKind::Methodology,
        title: "检查".into(),
        body: "准备版本说明".into(),
        scenes: vec!["coding".into()],
        priority: Priority::Normal,
        proposed_by: "fixture".into(),
        created_at: chrono::Utc::now(),
        status: CandidateStatus::Pending,
        skill_name: None,
        is_vault_hint: false,
        source_quote: None,
        source_model: None,
        guidance: Guidance {
            trigger: "发布".into(),
            except: "灰度".into(),
            reviewed: true,
            ..Default::default()
        },
    };
    assert!(seen.reserve(&mut row));
    assert!(!seen.reserve(&mut row));
    store.add_inbox_candidate(&row).unwrap();
    row.guidance.except = "演示".into();
    assert!(seen.reserve(&mut row));
    assert_ne!(row.id, "item");
    store
        .review(
            "item",
            ReviewEdit {
                except: Some("测试环境".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let stored = store
        .get_context_item(ContextKind::Methodology, "item")
        .unwrap();
    assert_eq!(stored.guidance.except, "测试环境");
    assert!(!stored.guidance.reviewed);
}

#[test]
fn the_same_skill_name_in_two_projects_is_reviewable_without_overwriting() {
    let (root, store, _binding) = setup();
    let mut seen = review::Seen::load(&store).unwrap();
    for n in ["a", "b"] {
        let project = root.path().join(n);
        std::fs::create_dir(&project).unwrap();
        let mut row = InboxCandidate {
            id: "same-check".into(),
            kind: ContextKind::Methodology,
            title: "发版检查".into(),
            body: "1. 生成变更记录\n2. 检查发布说明".into(),
            scenes: vec!["coding".into()],
            priority: Priority::Normal,
            proposed_by: "fixture".into(),
            created_at: chrono::Utc::now(),
            status: CandidateStatus::Pending,
            skill_name: Some("release-check".into()),
            is_vault_hint: false,
            source_quote: None,
            source_model: None,
            guidance: Guidance {
                origin: "user".into(),
                project: ProjectScope::at(&project),
                trigger: "发布时".into(),
                cues: vec!["正式上线".into(), format!("project {n}")],
                ..Default::default()
            },
        };
        assert!(seen.reserve(&mut row));
        store.add_inbox_candidate(&row).unwrap();
        store.approve_inbox_candidate(&row.id, None).unwrap();
    }
    let skills = store.list_skills().unwrap();
    assert_eq!(skills.len(), 2);
    assert_ne!(skills[0].name, skills[1].name);
    let shared = recall::shared_ideas(&store, &recall::library(&store).unwrap()).unwrap();
    assert_eq!(shared.len(), 1);
    let id = recall::propose_shared(&store, &shared[0].version).unwrap();
    let proposed = store.list_inbox(true).unwrap().pop().unwrap();
    assert_eq!(proposed.guidance.cues, ["正式上线"]);
    assert!(proposed.skill_name.is_some());
    store.approve_inbox_candidate(&id, None).unwrap();
    assert_eq!(store.list_skills().unwrap().len(), 3);
    assert!(
        recall::shared_ideas(&store, &recall::library(&store).unwrap())
            .unwrap()
            .is_empty()
    );
}
