use pcontext_core::{CoreError, HarnessBinding, PContextStore, VaultAccess, VaultScope};
use tempfile::TempDir;

#[test]
fn removing_a_mount_drops_private_grants_even_if_the_scene_is_recreated() {
    let root = TempDir::new().unwrap();
    let store = PContextStore::new(root.path().into());
    store.init().unwrap();
    let scene = store.get_scene("life-admin").unwrap();
    let mut binding =
        HarnessBinding::new("codex", vec![scene.id.clone()], VaultAccess::AskEachTime);
    store.save_binding(&binding).unwrap();
    assert!(store.delete_scene(&scene.id).is_err());
    binding.set_scene_scope(vec!["core".into()], VaultAccess::AskEachTime, None);
    assert!(binding.vault.allowed_scenes.is_empty());
    store.save_binding(&binding).unwrap();
    assert!(store.delete_scene(&scene.id).unwrap());
    store.create_scene(&scene).unwrap();
    let direct = vec![scene.id.clone()];
    binding.set_scene_scope(direct.clone(), VaultAccess::AskEachTime, None);
    assert_eq!(
        VaultScope::load(&store, &binding)
            .unwrap()
            .access(&scene.id),
        VaultAccess::Deny
    );
    binding.set_scene_scope(direct.clone(), VaultAccess::AskEachTime, Some(direct));
    assert_eq!(
        VaultScope::load(&store, &binding)
            .unwrap()
            .access(&scene.id),
        VaultAccess::AskEachTime
    );
}

#[test]
fn removing_starters_and_renaming_core_survive_reinitialization() {
    let temp = TempDir::new().unwrap();
    let store = PContextStore::new(temp.path().into());
    store.init().unwrap();
    let core = store.get_scene("core").unwrap();
    let mut renamed = core.clone();
    renamed.name = "通用".into();
    store.update_scene(&renamed, &core).unwrap();
    assert!(store.delete_scene("core").is_err());
    for id in ["coding", "life-admin"] {
        assert!(store.delete_scene(id).unwrap());
    }
    assert!(!store.init().unwrap());
    assert_eq!(store.list_scenes().unwrap(), [renamed]);
    // Incomplete profiles can still recover their mandatory base scene.
    std::fs::remove_file(store.scenes_dir().join("core.toml")).unwrap();
    store.init().unwrap();
    assert_eq!(store.list_scenes().unwrap(), [core]);
}

#[test]
fn stale_writes_do_not_restore_deleted_scenes_or_overwrite_tighter_access() {
    let temp = TempDir::new().unwrap();
    let store = PContextStore::new(temp.path().into());
    store.init().unwrap();
    let original = store.get_scene("life-admin").unwrap();
    let mut edited = original.clone();
    edited.defaults.vault_access = VaultAccess::Deny;
    store.update_scene(&edited, &original).unwrap();
    assert!(matches!(
        store.update_scene(&original, &original),
        Err(CoreError::Conflict(_))
    ));
    assert!(matches!(
        store.delete_scene_checked(&original.id, Some(&original)),
        Err(CoreError::Conflict(_))
    ));
    assert_eq!(store.get_scene("life-admin").unwrap(), edited);
    assert!(store
        .delete_scene_checked(&edited.id, Some(&edited))
        .unwrap());
    assert!(store.update_scene(&original, &edited).is_err());
    assert!(store
        .create_skill("stale", "desc", std::slice::from_ref(&edited.id), "no")
        .is_err());
    assert!(store
        .save_binding(&HarnessBinding::new(
            "codex",
            vec![edited.id],
            VaultAccess::AskEachTime
        ))
        .is_err());
    assert!(store.get_scene("life-admin").is_err());
}

#[test]
fn custom_scenes_resolve_by_id_and_only_inherit_public_content() {
    let temp = TempDir::new().unwrap();
    let store = PContextStore::new(temp.path().into());
    store.init().unwrap();
    let mut scene = store.get_scene("coding").unwrap();
    scene.id = "travel".into();
    scene.name = "旅行".into();
    scene.inherits = vec!["life-admin".into()];
    scene.defaults.vault_access = VaultAccess::MetadataOnly;
    store.create_scene(&scene).unwrap();
    let tool = HarnessBinding::new("codex", vec![scene.id.clone()], VaultAccess::AskEachTime);
    store.save_binding(&tool).unwrap();
    let mut next = scene.clone();
    next.name = "旅拍".into();
    store.update_scene(&next, &scene).unwrap();
    let scope = VaultScope::load(&store, &tool).unwrap();
    assert_eq!(scope.access("life-admin"), VaultAccess::Deny);
    assert_eq!(scope.access("travel"), VaultAccess::MetadataOnly);
    assert_eq!(store.get_binding("codex").unwrap().scenes, ["travel"]);
    assert_eq!(
        store.find_scene_references("travel").unwrap(),
        ["binding:codex"]
    );
    assert_eq!(
        store.find_scene_references("life-admin").unwrap(),
        ["scene:travel"]
    );
    assert!(store.delete_scene("life-admin").is_err());
    assert!(store.delete_scene("travel").is_err());
    store.delete_binding("codex").unwrap();
    let mut cfg = store.load_config().unwrap();
    cfg.default_scene = "travel".into();
    store.save_config(&cfg).unwrap();
    assert!(store.delete_scene("travel").is_err());
    cfg.default_scene = "core".into();
    store.save_config(&cfg).unwrap();
    assert!(store.delete_scene("travel").unwrap());
    assert!(store.delete_scene("life-admin").unwrap());
}
