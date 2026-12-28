use pcontext_adapters::{
    surgical::{expand_home, upsert_managed_fence},
    AdapterRegistry, AdapterSource, PlannedAction,
};
use pcontext_core::{compile_for_binding, HarnessBinding, PContextStore, VaultAccess};
use std::{fs, path::Path};

fn registry(store: &PContextStore, home: &Path) -> AdapterRegistry {
    AdapterRegistry::load(store, home.into(), "/My App/pcontext".into()).unwrap()
}

fn binding(id: &str) -> HarnessBinding {
    HarnessBinding::new(id, vec!["coding".into()], VaultAccess::Deny)
}

fn write(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn gemini_and_antigravity_never_overwrite_or_detach_each_others_rules() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let store = PContextStore::new(home.join("hub"));
    store.init().unwrap();
    let r = registry(&store, home);
    let shared = home.join(".gemini/GEMINI.md");
    let independent = home.join(".gemini/config/AGENTS.md");
    let original = "My rules\n";
    let legacy = upsert_managed_fence(original, "antigravity", &["core".into()], "old");
    write(&shared, &legacy);
    let mut gemini = binding("gemini");
    let g = compile_for_binding(&store, &gemini).unwrap();
    assert!(r.plan_attach(&store, &gemini, &g).is_err());
    r.detach(&store, "gemini").unwrap();
    assert_eq!(fs::read_to_string(&shared).unwrap(), legacy);
    assert!(!r
        .detect_all()
        .iter()
        .any(|d| d.id == "antigravity" && d.installed));
    let mut agy = binding("antigravity");
    let a = compile_for_binding(&store, &agy).unwrap();
    // Without a preexisting binding and matching MCP entry, leave it alone.
    r.attach_and_save(&store, &mut agy, &a).unwrap();
    assert_eq!(fs::read_to_string(&shared).unwrap(), legacy);
    let plan = r.plan_attach(&store, &agy, &a).unwrap();
    assert!(plan.actions.iter().any(|action| matches!(action,
        PlannedAction::RemoveLegacyInstructions{path} if path == &shared)));
    assert_eq!(fs::read_to_string(&shared).unwrap(), legacy);
    let report = r.attach_and_save(&store, &mut agy, &a).unwrap();
    assert!(report
        .backups_created
        .iter()
        .any(|p| fs::read_to_string(p).unwrap() == legacy));
    assert_eq!(fs::read_to_string(&shared).unwrap(), original);
    r.attach_and_save(&store, &mut gemini, &g).unwrap();
    assert!(fs::read_to_string(&independent)
        .unwrap()
        .contains("antigravity"));
    r.detach_and_forget(&store, "antigravity").unwrap();
    assert!(!independent.exists());
    assert!(fs::read_to_string(&shared)
        .unwrap()
        .contains("binding=\"gemini\""));
    gemini.projection.static_instructions = false;
    let plan = r.plan_attach(&store, &gemini, &g).unwrap();
    assert!(plan
        .actions
        .iter()
        .any(|a| matches!(a, PlannedAction::RemoveLegacyInstructions { .. })));
    r.attach_and_save(&store, &mut gemini, &g).unwrap();
    assert_eq!(fs::read_to_string(&shared).unwrap(), original);
}

#[test]
fn config_edits_keep_comments_literals_user_servers_and_reject_ambiguous_keys() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let store = PContextStore::new(home.join("hub"));
    store.init().unwrap();
    let r = registry(&store, home);
    for (id, original) in [
        (
            "openclaw",
            "{ // keep\n theme:'blue', mcp: {servers: {other: {command:'demo'},},},}",
        ),
        (
            "zed",
            "{ // keep\n \"theme\":\"blue\", \"context_servers\": { \"other\": {}, },}",
        ),
        ("amp", "{ // keep\n \"amp.mcpServers\": {\"other\":{}}, }"),
        ("vscode", "{ // keep\n \"servers\": {\"other\":{}}, }"),
        ("opencode", "{ // keep\n \"mcp\": {\"other\":{}}, }"),
    ] {
        let path = expand_home(&r.get(id).unwrap().mcp.as_ref().unwrap().path, home);
        write(&path, original);
        let mut b = binding(id);
        let c = compile_for_binding(&store, &b).unwrap();
        r.attach_and_save(&store, &mut b, &c).unwrap();
        let first = fs::read_to_string(&path).unwrap();
        assert!(
            first.contains("// keep") && first.contains("other") && first.contains("pcontext"),
            "{id}"
        );
        assert!(r.projection_issues(&store, &b, &c).unwrap().is_empty());
        r.detach_and_forget(&store, id).unwrap();
        let detached = fs::read_to_string(&path).unwrap();
        assert!(
            detached.contains("// keep")
                && detached.contains("other")
                && !detached.contains("pcontext"),
            "{id}"
        );
        if id == "openclaw" {
            assert!(detached.contains("theme:'blue'"));
        }
    }
    let path = home.join(".gemini/settings.json");
    for invalid in [
        r#"{"mcpServers":{},"mcpServers":{}}"#,
        r#"{"mcpServers":{"pcontext":{},"pcontext":{}}}"#,
        r#"{"mcpServers":{"pcontext":{"command":"different"}}}"#,
        r#"{"mcpServers":false}"#,
        "{broken",
    ] {
        write(&path, invalid);
        let mut b = binding("gemini");
        let c = compile_for_binding(&store, &b).unwrap();
        assert!(r.plan_attach(&store, &b, &c).is_err());
        assert!(r.attach_and_save(&store, &mut b, &c).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        assert!(!home.join(".gemini/GEMINI.md").exists());
    }
}

#[test]
fn saved_overrides_and_bound_targets_survive_catalog_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let store = PContextStore::new(home.join("hub"));
    store.init().unwrap();
    let r = registry(&store, home);
    write(&home.join(".pi/agent/sessions/example/run.jsonl"), "{}");
    assert!(!r
        .default_harvest_ids(&store)
        .unwrap()
        .contains(&"pi".to_string()));
    let mut pi = binding("pi");
    let c = compile_for_binding(&store, &pi).unwrap();
    r.attach_and_save(&store, &mut pi, &c).unwrap();
    assert_eq!(r.default_harvest_ids(&store).unwrap(), ["pi"]);
    let mut b = binding("opencode");
    let c = compile_for_binding(&store, &b).unwrap();
    let report = r.attach_and_save(&store, &mut b, &c).unwrap();
    let new = home.join(".config/opencode/opencode.jsonc");
    write(&new, "// my file\n{}");
    let r = registry(&store, home);
    r.detach_and_forget(&store, "opencode").unwrap();
    assert!(!fs::read_to_string(report.mcp_config_path.unwrap())
        .unwrap()
        .contains("pcontext"));
    assert_eq!(fs::read_to_string(&new).unwrap(), "// my file\n{}");
    let mut spec = r.get("gemini").unwrap().clone();
    spec.mcp.as_mut().unwrap().path = "~/personal/config.json".into();
    spec.harvest = None;
    AdapterRegistry::save_custom_adapter(&store, &spec).unwrap();
    let r = registry(&store, home);
    assert_eq!(
        r.get("gemini").unwrap().mcp.as_ref().unwrap().path,
        "~/personal/config.json"
    );
    assert!(r.get("gemini").unwrap().harvest.is_none());
    assert!(r
        .detect_all()
        .iter()
        .any(|d| d.id == "gemini" && d.source == AdapterSource::Declarative));
}

#[cfg(unix)]
#[test]
fn mcp_only_binding_leaves_shared_instruction_symlink_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let store = PContextStore::new(home.join("hub"));
    store.init().unwrap();
    let registry = registry(&store, home);
    let shared = home.join("shared.md");
    write(&shared, "Private rules");
    fs::create_dir(home.join(".gemini")).unwrap();
    let rules = home.join(".gemini/GEMINI.md");
    std::os::unix::fs::symlink(&shared, &rules).unwrap();
    let mut b = binding("gemini");
    b.projection.static_instructions = false;
    let compiled = compile_for_binding(&store, &b).unwrap();
    registry.attach_and_save(&store, &mut b, &compiled).unwrap();
    registry.detach_and_forget(&store, "gemini").unwrap();
    assert!(rules.is_symlink());
    assert_eq!(fs::read_to_string(shared).unwrap(), "Private rules");
}

#[test]
fn changing_executable_does_not_expand_client_tool_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let store = PContextStore::new(home.join("hub"));
    store.init().unwrap();
    let mut b = binding("copilot");
    let compiled = compile_for_binding(&store, &b).unwrap();
    let path = registry(&store, home)
        .attach_and_save(&store, &mut b, &compiled)
        .unwrap()
        .mcp_config_path
        .unwrap();
    let mut doc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let server = &mut doc["mcpServers"]["pcontext"];
    server["tools"] = serde_json::json!(["pcontext_search"]);
    server["enabled"] = false.into();
    write(&path, &doc.to_string());
    let updated = AdapterRegistry::load(&store, home.into(), "/new/pcontext".into()).unwrap();
    updated.attach_and_save(&store, &mut b, &compiled).unwrap();
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    doc["mcpServers"]["pcontext"]["command"] = "/new/pcontext".into();
    assert_eq!(after, doc);
}
