use pcontext_adapters::{self as adapters, AdapterRegistry};
use pcontext_core::{compile_for_binding, HarnessBinding, PContextStore, VaultAccess};
use std::fs;
use tempfile::TempDir;

fn sandbox() -> (TempDir, PContextStore, AdapterRegistry) {
    let tmp = TempDir::new().unwrap();
    let store = PContextStore::new(tmp.path().join(".pcontext"));
    store.init().unwrap();
    let registry =
        AdapterRegistry::load(&store, tmp.path().into(), "/bin/pcontext".into()).unwrap();
    (tmp, store, registry)
}

#[test]
#[cfg(unix)]
fn global_link_previews_only_named_instructions_and_never_becomes_a_write_target() {
    let (home, store, registry) = sandbox();
    let dir = home.path().join("work");
    let alias = home.path().join(".claude/CLAUDE.md");
    let target = dir.join("AGENTS.md");
    fs::create_dir_all(alias.parent().unwrap()).unwrap();
    fs::create_dir_all(&dir).unwrap();
    fs::write(&target, "Original text").unwrap();
    std::os::unix::fs::symlink(&target, &alias).unwrap();
    let preview = |path: &std::path::Path| {
        adapters::discovery::preview_agent_file(
            path,
            &registry,
            home.path(),
            &[],
            &store.backups_dir(),
        )
    };
    let file = preview(&alias).unwrap();
    assert_eq!(file.user_content, "Original text");
    assert!(file.read_only && file.backups.is_empty());
    assert!(file.link_target.unwrap().ends_with("/work/AGENTS.md"));
    assert!(adapters::validate_agent_file_path(&alias, &registry, home.path(), &[]).is_err());
    assert!(adapters::validate_agent_file_path(&target, &registry, home.path(), &[]).is_err());
    assert!(
        adapters::save_agent_file_safely(&alias, "overwrite", true, &store.backups_dir()).is_err()
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "Original text");
    let other = tempfile::tempdir().unwrap();
    for forbidden in [
        dir.join("secrets"),
        home.path().join(".ssh/AGENTS.md"),
        other.path().join("AGENTS.md"),
    ] {
        fs::create_dir_all(forbidden.parent().unwrap()).unwrap();
        fs::write(&forbidden, "not a preview").unwrap();
        fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&forbidden, &alias).unwrap();
        assert!(preview(&alias).is_err());
        let row = adapters::scan_agent_files(&registry, home.path(), &[])
            .into_iter()
            .find(|f| f.path == alias)
            .unwrap();
        assert!(row.is_link && row.byte_size == 0);
    }
}

#[test]
#[cfg(unix)]
fn matching_external_link_stays_owned_by_provider_and_drift_is_reported() {
    let (home, store, registry) = sandbox();
    let original = home.path().join("provider/review");
    let link = home.path().join(".codex/skills/review");
    fs::create_dir_all(&original).unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&original, &link).unwrap();
    let doc =
        "---\nname: review\ndescription: 'check'\nallowed-tools: Read\n---\n\nCheck changes.\n\n";
    fs::write(original.join("SKILL.md"), doc).unwrap();
    fs::write(original.join("helper.sh"), "echo hello").unwrap();
    adapters::adopt_external_skills(
        &store,
        &registry,
        home.path(),
        &[(link.clone(), vec!["coding".into()])],
    )
    .unwrap();
    let mut b = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let c = compile_for_binding(&store, &b).unwrap();
    let plan = registry.plan_attach(&store, &b, &c).unwrap();
    assert!(plan
        .actions
        .iter()
        .any(|a| matches!(a, adapters::PlannedAction::ReuseSkill { .. })));
    let report = registry.attach_and_save(&store, &mut b, &c).unwrap();
    assert_eq!(report.skills_reused, ["review"]);
    assert!(report.skills_linked.is_empty() && report.skills_skipped_conflicts.is_empty());
    assert!(b.last_projected_fingerprint.is_some());
    assert!(registry
        .projection_issues(&store, &b, &c)
        .unwrap()
        .is_empty());
    let conflict = || {
        assert_eq!(
            registry.projection_issues(&store, &b, &c).unwrap(),
            ["Skill conflict: review"]
        )
    };
    fs::write(original.join("SKILL.md"), doc.replace("Read", "Write")).unwrap();
    conflict();
    fs::write(original.join("SKILL.md"), doc).unwrap();
    fs::write(original.join("helper.sh"), "echo world").unwrap();
    conflict();
    fs::write(original.join("helper.sh"), "echo hello").unwrap();
    use std::os::unix::fs::PermissionsExt;
    let helper = original.join("helper.sh");
    let old = fs::metadata(&helper).unwrap().permissions();
    fs::set_permissions(&helper, fs::Permissions::from_mode(old.mode() ^ 0o100)).unwrap();
    conflict();
    fs::set_permissions(&helper, old).unwrap();
    assert!(registry
        .projection_issues(&store, &b, &c)
        .unwrap()
        .is_empty());
    fs::write(original.join("extra"), "").unwrap();
    conflict();
    registry.detach_and_forget(&store, "codex").unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), original);
}

#[test]
#[cfg(unix)]
fn mixed_takeover_skips_external_links_and_aliases_before_staging() {
    let (home, store, registry) = sandbox();
    let base = home.path().join(".codex/skills");
    let external = home.path().join("provider/linked");
    for (dir, name) in [
        (external.clone(), "linked"),
        (base.join("real"), "real"),
        (base.join("alias"), "other"),
    ] {
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\n---\nOriginal"),
        )
        .unwrap();
    }
    std::os::unix::fs::symlink(&external, base.join("linked")).unwrap();
    let found = adapters::scan_external_skills(&store, &registry, home.path());
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|s| s.can_take_over == (s.name == "real")));
    let selections = found
        .into_iter()
        .map(|s| (s.source_dir, vec!["coding".into()]))
        .collect::<Vec<_>>();
    let report =
        adapters::adopt_skills(&store, &registry, home.path(), &selections, false, true).unwrap();
    assert_eq!(report.skipped, ["linked", "other"]);
    assert_eq!(report.linked, [base.join("real")]);
    assert_eq!(fs::read_link(base.join("linked")).unwrap(), external);
    assert!(!base.join("alias").is_symlink());
    assert_eq!(store.list_skills().unwrap().len(), 1);
}

#[test]
fn import_stages_entire_bundle_protects_managed_links_and_restores_original() {
    let (home, store, registry) = sandbox();
    let src = home.path().join(".claude/skills/review");
    fs::create_dir_all(src.join("scripts/a/b/c/d/e/f")).unwrap();
    let original = "---\nname: review\nmetadata:\n  owner: test\nscenes:\n  - coding\n---\nv1";
    fs::write(src.join("SKILL.md"), original).unwrap();
    let script = "scripts/a/b/c/d/e/f/run.sh";
    fs::write(src.join(script), "important").unwrap();
    let selected = vec![(src.clone(), vec!["coding".to_string()])];
    let report =
        adapters::adopt_skills(&store, &registry, home.path(), &selected, false, true).unwrap();
    assert!(src.is_symlink() && report.backups[0].join(script).exists());
    store
        .update_skill("review", None, None, Some("v2".into()))
        .unwrap();
    let canonical = store.skills_dir().join("review");
    let mut binding = HarnessBinding::new("claude-code", vec!["coding".into()], VaultAccess::Deny);
    let compiled = compile_for_binding(&store, &binding).unwrap();
    registry
        .attach_and_save(&store, &mut binding, &compiled)
        .unwrap();
    let second = registry
        .attach_and_save(&store, &mut binding, &compiled)
        .unwrap();
    assert!(second.backups_created.is_empty());
    assert!(adapters::scan_external_skills(&store, &registry, home.path()).is_empty());
    assert!(
        adapters::adopt_skills(&store, &registry, home.path(), &selected, true, false).is_err()
    );
    assert_eq!(fs::read_to_string(src.join(script)).unwrap(), "important");
    assert!(fs::read_to_string(src.join("SKILL.md"))
        .unwrap()
        .contains("v2"));
    registry.detach(&store, "claude-code").unwrap();
    assert!(!src.is_symlink());
    assert_eq!(fs::read_to_string(src.join("SKILL.md")).unwrap(), original);
    assert_eq!(
        fs::read_to_string(canonical.join(script)).unwrap(),
        "important"
    );
    let report =
        adapters::adopt_skills(&store, &registry, home.path(), &selected, true, false).unwrap();
    assert!(fs::read_to_string(report.backups[0].join("SKILL.md"))
        .unwrap()
        .contains("v2"));
}

#[cfg(unix)]
#[test]
fn independent_sources_are_distinct_and_failed_overwrite_preserves_prior_version() {
    let (home, store, registry) = sandbox();
    store
        .create_skill("review", "local", &["coding".into()], "keep")
        .unwrap();
    let mut selected = vec![];
    for folder in [".claude", ".codex"] {
        let src = home.path().join(folder).join("skills/review");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("SKILL.md"), folder).unwrap();
        selected.push((src, vec!["coding".into()]));
    }
    assert_eq!(
        adapters::scan_external_skills(&store, &registry, home.path()).len(),
        2
    );
    assert!(
        adapters::adopt_skills(&store, &registry, home.path(), &selected, true, false).is_err()
    );
    std::os::unix::fs::symlink("missing", selected[0].0.join("broken")).unwrap();
    assert!(
        adapters::adopt_skills(&store, &registry, home.path(), &selected[..1], true, false)
            .is_err()
    );
    assert!(store.load_skill_body("review").unwrap().1.contains("keep"));
    adapters::adopt_skills(&store, &registry, home.path(), &selected[..1], false, true).unwrap();
    adapters::release_skill(&store, &selected[0].0).unwrap();
    assert!(selected[0].0.join("broken").is_symlink());
}

#[test]
fn invalid_mcp_leaves_instructions_and_binding_intact_and_history_can_restore() {
    let (home, store, registry) = sandbox();
    let path = home.path().join(".codex/AGENTS.md");
    let mcp = home.path().join(".codex/config.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "My original\n").unwrap();
    fs::write(&mcp, "[broken").unwrap();
    let mut binding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let c = compile_for_binding(&store, &binding).unwrap();
    assert!(registry.attach_and_save(&store, &mut binding, &c).is_err());
    assert!(store.get_binding("codex").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "My original\n");
    fs::write(&mcp, "# preserve").unwrap();
    registry.attach_and_save(&store, &mut binding, &c).unwrap();
    let files = adapters::inspect_agent_file(&path, home.path(), &store.backups_dir()).unwrap();
    assert_eq!(files.backups.len(), 1);
    adapters::restore_file_backup(&path, &files.backups[0].filename, &store.backups_dir()).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "My original\n");
    assert!(!registry
        .projection_issues(&store, &binding, &c)
        .unwrap()
        .is_empty());
}

#[test]
fn dsh_is_managed_and_read_only_and_legacy_backups_are_scoped() {
    let (home, store, registry) = sandbox();
    let b = HarnessBinding::new("dsh", vec!["life-admin".into()], VaultAccess::AskEachTime);
    let c = compile_for_binding(&store, &b).unwrap();
    let path = registry
        .attach(&store, &b, &c)
        .unwrap()
        .instructions_path
        .unwrap();
    adapters::surgical::backup_file(&path, &store.backups_dir(), "dsh").unwrap();
    let file = adapters::inspect_agent_file(&path, home.path(), &store.backups_dir()).unwrap();
    assert!(file.read_only && file.user_content.is_empty());
    assert_eq!(file.managed_scenes, c.resolved_scenes);
    assert_eq!(file.backups.len(), 1);
    assert!(
        adapters::save_agent_file_safely(&path, "override", false, &store.backups_dir()).is_err()
    );
    let original = fs::read_to_string(&path).unwrap();
    assert!(original.contains("pcontext_vault_request"));
    fs::write(&path, "my hand-written file").unwrap();
    assert!(registry.attach(&store, &b, &c).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "my hand-written file");
}

#[test]
fn opencode_uses_local_command_array_and_cursor_avoids_global_agents() {
    let (home, store, _) = sandbox();
    for spec in adapters::harness_templates() {
        if spec.id == "cursor" {
            assert!(spec.instructions.is_none());
        }
        AdapterRegistry::save_custom_adapter(&store, &spec).unwrap();
    }
    let registry =
        AdapterRegistry::load(&store, home.path().into(), "/my path/pcontext".into()).unwrap();
    let b = HarnessBinding::new("opencode", vec!["coding".into()], VaultAccess::Deny);
    let c = compile_for_binding(&store, &b).unwrap();
    let path = registry
        .attach(&store, &b, &c)
        .unwrap()
        .mcp_config_path
        .unwrap();
    let config: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let mcp = &config["mcp"]["pcontext"];
    assert_eq!(mcp["type"], "local");
    assert_eq!(mcp["command"][0], "/my path/pcontext");
    assert_eq!(mcp["command"][3], "mcp");
    assert!(mcp.get("args").is_none());
}

#[test]
fn projection_keeps_full_rules_and_does_not_echo_handwritten_content() {
    use pcontext_core::{new_context_item, ContextKind, Priority};
    let (home, store, registry) = sandbox();
    let path = home.path().join(".codex/AGENTS.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let body = format!("{}\n\nOnly after approval.", "A long rule. ".repeat(100));
    let item = new_context_item(
        "deploy".into(),
        ContextKind::Methodology,
        "Deployment".into(),
        vec!["coding".into()],
        Priority::High,
        body.clone(),
    );
    store.create_context_item(&item).unwrap();
    let mut b = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let original = format!("# Existing\r\n{}\r\n", body.replace('\n', "\r\n"));
    fs::write(&path, &original).unwrap();
    let c = registry.compile(&store, &b).unwrap();
    assert_eq!(
        (c.included_items, c.existing_items, c.omitted_items),
        (0, 1, 0)
    );
    assert!(!c.static_markdown.contains("A long rule"));
    registry.attach_and_save(&store, &mut b, &c).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.starts_with(&original));
    assert_eq!(saved.matches("Only after approval.").count(), 1);
    assert!(registry
        .projection_issues(&store, &b, &registry.compile(&store, &b).unwrap())
        .unwrap()
        .is_empty());

    // Only the original lines can suppress an entry, never the managed copy.
    fs::write(&path, saved.replace(&original, "# Notes\n")).unwrap();
    let c = registry.compile(&store, &b).unwrap();
    assert_eq!((c.included_items, c.existing_items), (1, 0));
    assert!(c.static_markdown.contains("Only after approval."));
    registry.attach_and_save(&store, &mut b, &c).unwrap();
    assert_eq!(
        c.content_fingerprint,
        registry.compile(&store, &b).unwrap().content_fingerprint
    );
    b.projection.max_static_tokens = 200;
    let limited = registry.compile(&store, &b).unwrap();
    assert_eq!((limited.included_items, limited.omitted_items), (0, 1));
    assert!(limited.estimated_tokens <= 200 && !limited.static_markdown.contains("A long rule"));
}

#[test]
fn case_negation_and_exceptions_do_not_suppress_rules() {
    use pcontext_core::{new_context_item, ContextKind, Priority};
    let (home, store, registry) = sandbox();
    let path = home.path().join(".codex/AGENTS.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "never deploy\nSave\n- verify\n- test\n").unwrap();
    for word in ["deploy", "save", "verify", "test"] {
        let mut item = new_context_item(
            word.into(),
            ContextKind::Methodology,
            word.into(),
            vec!["coding".into()],
            Priority::High,
            word.into(),
        );
        if word == "test" {
            item.guidance.except = "when offline".into();
        }
        store.create_context_item(&item).unwrap();
    }
    let b = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let c = registry.compile(&store, &b).unwrap();
    assert_eq!((c.existing_items, c.included_items), (1, 3));
    assert!(c.static_markdown.contains("when offline"));
    assert!(!c.static_markdown.contains("verify"));
}

#[test]
fn project_scope_preserves_user_rules_and_cannot_mutate_global_or_neighbor() {
    use adapters::projects::{project, sync_projects, ProjectAction};
    use pcontext_core::{new_context_item, ContextKind, Priority, ProjectBinding};
    let (home, store, registry) = sandbox();
    let dir = home.path().join("work");
    let mut cfg = store.load_config().unwrap();
    cfg.workspace_roots.push(dir.display().to_string());
    store.save_config(&cfg).unwrap();
    for project in ["first", "other"] {
        fs::create_dir_all(dir.join(project)).unwrap();
        fs::write(dir.join(project).join("AGENTS.md"), "Handwritten\n").unwrap();
    }
    let mut item = new_context_item(
        "rule".into(),
        ContextKind::Methodology,
        "Rule".into(),
        vec!["coding".into()],
        Priority::Normal,
        "custom text".into(),
    );
    store.create_context_item(&item).unwrap();
    let path = dir.join("first/AGENTS.md");
    let dest = ProjectBinding {
        path: path.clone(),
        scenes: vec!["coding".into()],
        max_tokens: 600,
    };
    let preview = project(
        &store,
        &registry,
        dest.clone(),
        ProjectAction::Preview,
        None,
    )
    .unwrap();
    assert!(preview.diff.proposed_raw.contains("custom text"));
    assert!(!preview.diff.proposed_raw.contains("pcontext_search"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "Handwritten\n");
    assert!(project(
        &store,
        &registry,
        dest.clone(),
        ProjectAction::Apply,
        Some("old")
    )
    .is_err());
    let r = project(
        &store,
        &registry,
        dest.clone(),
        ProjectAction::Apply,
        Some("Handwritten\n"),
    )
    .unwrap();
    assert!(r.backup.unwrap().exists());
    assert!(store.list_bindings().unwrap().is_empty());
    assert!(!home.path().join(".codex").exists());
    item.body = "updated rule".into();
    store.save_context_item(&item).unwrap();
    let (mut ok, mut errors) = (vec![], vec![]);
    sync_projects(&store, &registry, &mut ok, &mut errors).unwrap();
    assert_eq!(ok.len(), 1);
    assert!(errors.is_empty());
    assert!(fs::read_to_string(&path).unwrap().contains("updated rule"));
    assert_eq!(
        fs::read_to_string(dir.join("other/AGENTS.md")).unwrap(),
        "Handwritten\n"
    );
    let global = ProjectBinding {
        path: home.path().join(".codex/AGENTS.md"),
        ..dest.clone()
    };
    assert!(project(&store, &registry, global, ProjectAction::Apply, None).is_err());
    project(&store, &registry, dest, ProjectAction::Detach, None).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "Handwritten\n");
    assert!(store.load_config().unwrap().projects.is_empty());
}

#[test]
fn command_ownership_and_switching_frontends_are_checked_without_executing_user_config() {
    let (home, store, _) = sandbox();
    let cli = std::env::current_exe().unwrap();
    let desktop = home
        .path()
        .join("PContext.app/Contents/MacOS/pcontext-desktop");
    fs::create_dir_all(desktop.parent().unwrap()).unwrap();
    fs::write(&desktop, "test launcher").unwrap();
    let a =
        AdapterRegistry::load(&store, home.path().into(), desktop.display().to_string()).unwrap();
    let b = AdapterRegistry::load(&store, home.path().into(), cli.display().to_string()).unwrap();
    for id in ["codex", "claude-code", "dsh"] {
        let mut binding = HarnessBinding::new(id, vec!["coding".into()], VaultAccess::Deny);
        let c = compile_for_binding(&store, &binding).unwrap();
        let res = a.attach_and_save(&store, &mut binding, &c).unwrap();
        let mcp = res.mcp_config_path.unwrap();
        let rules = res.instructions_path.unwrap();
        let existing = fs::read_to_string(&mcp).unwrap();
        if id == "claude-code" {
            let v: serde_json::Value = serde_json::from_str(&existing).unwrap();
            fs::write(&mcp, serde_json::to_string(&v).unwrap()).unwrap();
        }
        assert!(b
            .projection_issues(&store, &store.get_binding(id).unwrap(), &c)
            .unwrap()
            .is_empty());
        let unrelated = existing.replace(&store.root().display().to_string(), "/another/profile");
        assert_ne!(existing, unrelated);
        fs::write(&mcp, &unrelated).unwrap();
        assert!(b.plan_attach(&store, &binding, &c).is_err());
        assert!(b.attach_and_save(&store, &mut binding, &c).is_err());
        let removed = b.detach(&store, id).unwrap();
        assert!(!removed.mcp_removed && !removed.instructions_cleaned);
        assert_eq!(fs::read_to_string(&mcp).unwrap(), unrelated);
        assert!(rules.is_file());
        fs::write(&mcp, &existing).unwrap();
        let report = b.attach_and_save(&store, &mut binding, &c).unwrap();
        assert_eq!(report.backups_created.len(), 1);
        assert!(fs::read_to_string(&mcp)
            .unwrap()
            .contains(&cli.display().to_string()));
    }
}

#[test]
fn copilot_cli_preset_is_a_local_server_with_permissions_scoped_by_mcp() {
    let (home, store, _) = sandbox();
    let spec = adapters::harness_templates()
        .into_iter()
        .find(|s| s.id == "copilot")
        .unwrap();
    AdapterRegistry::save_custom_adapter(&store, &spec).unwrap();
    let r = AdapterRegistry::load(&store, home.path().into(), "/pcontext".to_string()).unwrap();
    let b = HarnessBinding::new("copilot", vec!["core".into()], VaultAccess::Deny);
    let path = r
        .attach(&store, &b, &compile_for_binding(&store, &b).unwrap())
        .unwrap()
        .mcp_config_path
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let entry = &v["mcpServers"]["pcontext"];
    assert_eq!(entry["type"], "local");
    assert_eq!(entry["tools"], serde_json::json!(["*"]));
    assert_eq!(entry["args"][4], "copilot");
}

#[test]
fn hand_written_bytes_survive_managed_fences_and_repeated_attach() {
    use adapters::surgical::{
        remove_managed_fence, split_user_and_managed, stitch_user_and_managed, upsert_managed_fence,
    };
    for original in [
        "规则无换行",
        "",
        "  ",
        "original\n",
        "original  \r\n",
        "line breaks  \nnext line\n\n\n",
        "\n\t\n",
    ] {
        let first = upsert_managed_fence(original, "codex", &["core".into()], "sample");
        let second = upsert_managed_fence(&first, "codex", &["coding".into()], "revised");
        assert_eq!(remove_managed_fence(&second), (original.to_string(), true));
        let (user, block, _) = split_user_and_managed(&second);
        assert_eq!(original, user);
        let edited = format!("{original}new line  ");
        let third = stitch_user_and_managed(&edited, block.as_deref());
        assert_eq!(remove_managed_fence(&third), (edited, true));
    }
}

#[cfg(unix)]
#[test]
fn snapshots_follow_the_real_parent_directory_for_project_aliases() {
    let (home, store, _) = sandbox();
    let workspace = home.path().join("real");
    let alias = home.path().join("alias");
    fs::create_dir(&workspace).unwrap();
    std::os::unix::fs::symlink(&workspace, &alias).unwrap();
    let path = workspace.join("AGENTS.md");
    fs::write(&path, "original").unwrap();
    adapters::save_agent_file_safely(&path, "edited", true, &store.backups_dir()).unwrap();
    let alt = alias.join("AGENTS.md");
    let list = adapters::list_file_backups(&alt, &store.backups_dir());
    assert_eq!(list.len(), 1);
    adapters::restore_file_backup(&alt, &list[0].filename, &store.backups_dir()).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "original");
}

#[cfg(unix)]
#[test]
fn failed_binding_publication_rolls_back_files_links_and_restored_sources_together() {
    let (home, store, registry) = sandbox();
    let original = home.path().join(".codex/skills/old");
    fs::create_dir_all(&original).unwrap();
    fs::write(original.join("SKILL.md"), "old source").unwrap();
    let selection = vec![(original.clone(), vec!["coding".into()])];
    adapters::adopt_skills(&store, &registry, home.path(), &selection, false, true).unwrap();
    store
        .create_skill("separate", "Private", &["life-admin".into()], "private")
        .unwrap();
    let mut binding = HarnessBinding::new("codex", vec!["coding".into()], VaultAccess::Deny);
    let compiled = compile_for_binding(&store, &binding).unwrap();
    let report = registry
        .attach_and_save(&store, &mut binding, &compiled)
        .unwrap();
    let instructions = report.instructions_path.unwrap();
    let config = report.mcp_config_path.unwrap();
    let before = [fs::read(&instructions).unwrap(), fs::read(&config).unwrap()];
    let old_command = binding.last_projected_command.clone();
    let old_stamp = binding.last_projected_at;
    // A read-only user-managed link simulates a store that can be read but not replaced.
    let file = store.bindings_dir().join("codex.toml");
    let saved = home.path().join("external-binding");
    fs::rename(&file, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &file).unwrap();
    binding.scenes = vec!["life-admin".into()];
    let updated = compile_for_binding(&store, &binding).unwrap();
    let other =
        AdapterRegistry::load(&store, home.path().into(), "/elsewhere/pcontext".into()).unwrap();
    assert!(other
        .attach_and_save(&store, &mut binding, &updated)
        .is_err());
    assert_eq!(
        before,
        [fs::read(&instructions).unwrap(), fs::read(&config).unwrap()]
    );
    assert_eq!(binding.last_projected_at, old_stamp);
    assert_eq!(binding.last_projected_command, old_command);
    assert_eq!(store.get_binding("codex").unwrap().scenes, vec!["coding"]);
    assert!(original.is_symlink());
    assert!(!home.path().join(".codex/skills/separate").is_symlink());
    adapters::release_skill(&store, &original).unwrap();
    assert_eq!(
        fs::read_to_string(original.join("SKILL.md")).unwrap(),
        "old source"
    );
}

#[test]
fn dsh_cordis_preserves_raw_user_rows_comments_tags_and_empty_lists() {
    let (home, store, registry) = sandbox();
    let dir = home.path().join(".dsh");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cordis.patch.yml");
    let binding = HarnessBinding::new("dsh", vec!["coding".into()], VaultAccess::Deny);
    let c = compile_for_binding(&store, &binding).unwrap();
    for original in [
        "# created by dsh\n[]\n",
        "# profile\n- id: another\n  disabled: !!js 'false' # keep me\n",
    ] {
        fs::write(&path, original).unwrap();
        registry.attach(&store, &binding, &c).unwrap();
        let first = fs::read_to_string(&path).unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_str(&first).unwrap();
        let row = &yaml[0]["insert"][0];
        assert_eq!(row["name"], "@deepseek-ai/dsh-mcp-client");
        assert_eq!(row["config"]["serverName"], "pcontext");
        assert_eq!(row["config"]["transport"], "stdio");
        assert_eq!(row["config"]["args"][4], "dsh");
        let again = registry.attach(&store, &binding, &c).unwrap();
        assert!(again.backups_created.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
        registry.detach(&store, "dsh").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn dsh_migrates_only_its_legacy_mapping_and_refuses_unknown_settings() {
    let (home, store, registry) = sandbox();
    let dir = home.path().join(".dsh");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cordis.patch.yml");
    let b = HarnessBinding::new("dsh", vec!["coding".into()], VaultAccess::Deny);
    let c = compile_for_binding(&store, &b).unwrap();
    let legacy = serde_json::json!({"mcp":{"servers":{"pcontext":{"transport":"stdio","command":"pcontext","args":["--home",store.root(),"mcp","--binding","dsh"]}}}});
    let legacy = serde_yaml::to_string(&legacy).unwrap();
    fs::write(&path, &legacy).unwrap();
    let report = registry.attach(&store, &b, &c).unwrap();
    assert!(report
        .backups_created
        .iter()
        .any(|p| fs::read_to_string(p).unwrap() == legacy));
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("serverName: pcontext"));
    for other in [
        "other: something\n",
        "- insert:\n    - id: my-bridge\n      config:\n        serverName: pcontext\n",
        "- id: mcp-pcontext\n  disabled: false\n",
    ] {
        fs::write(&path, other).unwrap();
        assert!(registry.attach(&store, &b, &c).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), other);
    }
}

#[test]
fn antigravity_migrates_only_this_home_with_a_preview_and_backup() {
    let (home, store, registry) = sandbox();
    let old = home.path().join(".gemini/antigravity/mcp_config.json");
    let new = home.path().join(".gemini/config/mcp_config.json");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    let mut b = HarnessBinding::new("antigravity", vec!["coding".into()], VaultAccess::Deny);
    store.save_binding(&b).unwrap();
    let c = compile_for_binding(&store, &b).unwrap();
    let legacy = serde_json::json!({"mcpServers":{"pcontext":{"command":"pcontext","args":["--home",store.root(),"mcp","--binding","antigravity"]},"other":{"command":"example"}}});
    let legacy_bytes = legacy.to_string();
    fs::write(&old, &legacy_bytes).unwrap();
    let plan = registry.plan_attach(&store, &b, &c).unwrap();
    assert!(plan
        .actions
        .iter()
        .any(|a| matches!(a, adapters::PlannedAction::RemoveLegacyMcp { .. })));
    assert!(!new.exists());
    assert_eq!(fs::read_to_string(&old).unwrap(), legacy.to_string());
    let report = registry.attach_and_save(&store, &mut b, &c).unwrap();
    assert_eq!(report.mcp_config_path, Some(new.clone()));
    assert!(new.exists());
    assert!(report
        .backups_created
        .iter()
        .any(|p| fs::read_to_string(p).unwrap() == legacy_bytes));
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&old).unwrap()).unwrap();
    assert_eq!(
        parsed,
        serde_json::json!({"mcpServers":{"other":{"command":"example"}}})
    );
    let foreign = legacy
        .to_string()
        .replace(&store.root().display().to_string(), "/another/hub");
    fs::write(&old, &foreign).unwrap();
    registry.detach_and_forget(&store, "antigravity").unwrap();
    assert_eq!(fs::read_to_string(&old).unwrap(), foreign);
}
