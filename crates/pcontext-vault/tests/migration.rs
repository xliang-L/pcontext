use pcontext_core::{
    new_context_item, ContextKind, HarnessBinding, PContextStore, Priority, VaultAccess,
};
use pcontext_vault::{
    migration::{export, import},
    VaultItemKind, VaultStore,
};
use std::fs;
use tempfile::TempDir;

#[test]
fn backup_roundtrip_preserves_live_wal_assets_and_scripts_and_has_no_machine_credentials() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().join("original"));
    store.init().unwrap();
    store
        .create_context_item(&new_context_item(
            "backup".into(),
            ContextKind::Memory,
            "本地备份".into(),
            vec!["core".into()],
            Priority::Normal,
            "plaintext-marker".into(),
        ))
        .unwrap();
    store
        .create_skill("check", "review", &["coding".into()], "Check tests")
        .unwrap();
    fs::create_dir_all(store.skills_dir().join("check/scripts")).unwrap();
    fs::write(store.skills_dir().join("check/scripts/deep.sh"), "run").unwrap();
    store
        .save_binding(&HarnessBinding::new(
            "codex",
            vec!["core".into()],
            VaultAccess::Deny,
        ))
        .unwrap();
    fs::write(store.runtime_dir().join("private"), "runtime-marker").unwrap();
    let vault = VaultStore::init_with_passphrase(&store, "source-phrase").unwrap();
    vault
        .put_record(
            "profile",
            VaultItemKind::Account,
            "Test",
            &["core".into()],
            VaultAccess::Deny,
            [("demo".into(), "mock-only-field".into())].into(),
            None,
        )
        .unwrap();
    vault
        .put_asset_bytes(
            "doc",
            "demo",
            &["core".into()],
            VaultAccess::AskEachTime,
            "proof.jpg",
            b"mock-only-asset",
            Default::default(),
            None,
        )
        .unwrap();
    let output = dir.path().join("archive.pctx.enc");
    let dest = dir.path().join("restored");
    let pass = "portable-phrase";
    let report = export(&store, Some(&vault), pass, &output).unwrap();
    assert!(report.with_vault);
    assert!(export(&store, None, pass, &output).is_err());
    let mut raw = fs::read(&output).unwrap();
    let text = String::from_utf8_lossy(&raw);
    for needle in [
        "mock-only-asset",
        "mock-only-field",
        "plaintext-marker",
        "portable-phrase",
        "runtime-marker",
    ] {
        assert!(!text.contains(needle));
    }
    assert!(import(&output, &dest, "wrong-key", false).is_err());
    assert!(!dest.exists());
    assert_eq!(
        import(&output, &dest, pass, true).unwrap().file_count,
        report.file_count
    );
    assert!(!dest.exists());
    let last = raw.len() - 1;
    raw[last] ^= 1;
    let broken = dir.path().join("corrupt.pctx.enc");
    fs::write(&broken, raw).unwrap();
    assert!(import(&broken, &dest, pass, false).is_err());
    assert!(!dest.exists());
    assert!(import(&output, store.root(), pass, false).is_err());
    import(&output, &dest, pass, false).unwrap();
    let restored = PContextStore::new(dest);
    assert_eq!(
        fs::read_to_string(restored.skills_dir().join("check/scripts/deep.sh")).unwrap(),
        "run"
    );
    assert_eq!(
        restored.list_context_items(None).unwrap()[0].body,
        "plaintext-marker"
    );
    assert!(restored.list_bindings().unwrap().is_empty());
    assert!(!restored.runtime_dir().join("private").exists());
    let restored_vault = VaultStore::unlock_with_passphrase(&restored, pass).unwrap();
    assert_eq!(
        restored_vault.reveal_secret("profile").unwrap().fields["demo"],
        "mock-only-field"
    );
    assert_eq!(
        restored_vault.read_blob_bytes("doc").unwrap().0,
        b"mock-only-asset"
    );
    assert!(VaultStore::unlock_with_passphrase(&store, "source-phrase").is_ok());
}

#[test]
fn omit_vault_and_never_publish_over_an_existing_directory() {
    let dir = TempDir::new().unwrap();
    let store = PContextStore::new(dir.path().join("src"));
    store.init().unwrap();
    let out = dir.path().join("archive");
    let pass = "long-enough";
    export(&store, None, pass, &out).unwrap();
    let dest = dir.path().join("new");
    import(&out, &dest, pass, false).unwrap();
    assert!(!VaultStore::is_initialized(&PContextStore::new(
        dest.clone()
    )));
    assert!(import(&out, &dest, pass, false).is_err());
}

#[test]
fn stale_clients_cannot_overwrite_or_recreate_records_and_locked_scene_refs_are_protected() {
    use pcontext_vault::{RecordWrite, VaultError};
    let tmp = TempDir::new().unwrap();
    let store = PContextStore::new(tmp.path().join("hub"));
    store.init().unwrap();
    let vault = VaultStore::init_with_passphrase(&store, "fixture-only").unwrap();
    let other = VaultStore::unlock_with_passphrase(&store, "fixture-only").unwrap();
    let write = |client: &VaultStore, label: &str, mode| {
        client.write_record(
            "demo",
            VaultItemKind::Account,
            label,
            &["life-admin".into()],
            VaultAccess::Deny,
            [("user".into(), "fixture".into())].into(),
            None,
            mode,
        )
    };
    let first = write(&vault, "first", RecordWrite::Create).unwrap();
    assert!(write(&other, "second", RecordWrite::Create).is_err());
    let updated = write(&other, "edited", RecordWrite::Update(first.updated_at)).unwrap();
    assert!(matches!(
        write(&vault, "old", RecordWrite::Update(first.updated_at)),
        Err(VaultError::Changed)
    ));
    assert_eq!(vault.get_metadata("demo").unwrap().label, "edited");
    drop(vault);
    drop(other);
    assert!(matches!(
        VaultStore::delete_scene_if_unused(&store, "life-admin"),
        Err(pcontext_core::CoreError::SceneInUse { .. })
    ));
    let vault = VaultStore::unlock_with_passphrase(&store, "fixture-only").unwrap();
    vault.delete_item("demo").unwrap();
    assert!(write(&vault, "stale", RecordWrite::Update(updated.updated_at)).is_err());
    assert!(vault.list_metadata(None).unwrap().is_empty());
    assert!(VaultStore::delete_scene_if_unused(&store, "life-admin").unwrap());
}

#[test]
fn activate_empty_profile_is_atomic_keeps_local_settings_and_can_export_again() {
    use pcontext_vault::migration::activate_on_empty;
    let dir = TempDir::new().unwrap();
    let source = PContextStore::new(dir.path().join("sender"));
    let receiver = PContextStore::new(dir.path().join("receiver"));
    source.init().unwrap();
    receiver.init().unwrap();
    let mut local = receiver.load_config().unwrap();
    local.daemon_port = 39999;
    receiver.save_config(&local).unwrap();
    fs::write(receiver.runtime_dir().join("local-service"), "alive").unwrap();
    let mut sc = source.get_scene("life-admin").unwrap();
    sc.defaults.vault_access = VaultAccess::MetadataOnly;
    source.save_scene(&sc).unwrap();
    source
        .create_context_item(&new_context_item(
            "voice".into(),
            ContextKind::Memory,
            "Voice".into(),
            vec!["core".into()],
            Priority::Normal,
            "Lead with the decision".into(),
        ))
        .unwrap();
    source
        .save_binding(&HarnessBinding::new(
            "codex",
            vec!["coding".into()],
            VaultAccess::AskEachTime,
        ))
        .unwrap();
    let vault = VaultStore::init_with_passphrase(&source, "fixture-old").unwrap();
    vault
        .put_record(
            "food",
            VaultItemKind::Preference,
            "Food",
            &["life-admin".into()],
            VaultAccess::AskEachTime,
            [("preference".into(), "sample-text".into())].into(),
            None,
        )
        .unwrap();
    vault
        .put_asset_bytes(
            "receipt",
            "Ticket",
            &["life-admin".into()],
            VaultAccess::Deny,
            "image.png",
            b"demo-image",
            Default::default(),
            None,
        )
        .unwrap();
    let path = dir.path().join("move.pctx.enc");
    let password = "fixture-transfer";
    export(&source, Some(&vault), password, &path).unwrap();
    assert!(receiver.can_activate_transfer().unwrap());
    assert!(activate_on_empty(&receiver, &path, "wrong-passphrase").is_err());
    assert_eq!(receiver.library_root(), receiver.root());
    let info = activate_on_empty(&receiver, &path, password).unwrap();
    assert_eq!(
        (info.memories, info.vault_items, info.attachments),
        (1, 2, 1)
    );
    assert!(!receiver.can_activate_transfer().unwrap());
    let reopened = PContextStore::new(receiver.root().to_owned());
    assert_eq!(reopened.load_config().unwrap().daemon_port, 39999);
    assert!(reopened.list_bindings().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(reopened.runtime_dir().join("local-service")).unwrap(),
        "alive"
    );
    assert_eq!(
        reopened
            .get_scene("life-admin")
            .unwrap()
            .defaults
            .vault_access,
        VaultAccess::MetadataOnly
    );
    assert_eq!(reopened.list_context_items(None).unwrap()[0].id, "voice");
    let new_vault = VaultStore::unlock_with_passphrase(&reopened, password).unwrap();
    assert_eq!(
        new_vault.get_metadata("food").unwrap().kind,
        VaultItemKind::Preference
    );
    assert_eq!(
        new_vault.read_blob_bytes("receipt").unwrap().0,
        b"demo-image"
    );
    new_vault
        .put_record(
            "food",
            VaultItemKind::Preference,
            "Food",
            &["life-admin".into()],
            VaultAccess::Deny,
            [("preference".into(), "edited".into())].into(),
            None,
        )
        .unwrap();
    let next = dir.path().join("next.pctx.enc");
    export(&reopened, Some(&new_vault), password, &next).unwrap();
    let last = PContextStore::new(dir.path().join("last"));
    import(&next, last.root(), password, false).unwrap();
    assert_eq!(last.list_context_items(None).unwrap()[0].id, "voice");
    assert_eq!(
        VaultStore::unlock_with_passphrase(&last, password)
            .unwrap()
            .reveal_secret("food")
            .unwrap()
            .fields["preference"],
        "edited"
    );
    assert!(activate_on_empty(&receiver, &path, password).is_err());
    assert_eq!(
        vault.reveal_secret("food").unwrap().fields["preference"],
        "sample-text"
    );
}

#[test]
fn transfer_does_not_hide_changes_made_after_inspection() {
    let tmp = TempDir::new().unwrap();
    let store = PContextStore::new(tmp.path().join("existing"));
    store.init().unwrap();
    let pass = "transfer-fixture";
    let path = tmp.path().join("test.pctx.enc");
    export(&store, None, pass, &path).unwrap();
    assert!(store.can_activate_transfer().unwrap());
    let mut scene = store.get_scene("coding").unwrap();
    scene.name = "My modified scene".into();
    store.save_scene(&scene).unwrap();
    assert!(!store.can_activate_transfer().unwrap());
    assert!(pcontext_vault::migration::activate_on_empty(&store, &path, pass).is_err());
    assert_eq!(store.get_scene("coding").unwrap().name, "My modified scene");
    assert!(!store.root().join("library").exists());
}

#[test]
fn custom_scene_dependencies_remain_private_and_deletions_survive_transfer() {
    use pcontext_vault::moments::{Moment, MomentBody};
    let temp = TempDir::new().unwrap();
    let store = PContextStore::new(temp.path().join("source"));
    store.init().unwrap();
    let mut custom = store.get_scene("life-admin").unwrap();
    custom.name = "胶片摄影".into();
    custom.id = "film".into();
    store.create_scene(&custom).unwrap();
    for id in ["coding", "life-admin"] {
        store.delete_scene(id).unwrap();
    }
    let vault = VaultStore::init_with_passphrase(&store, "scene-test-only").unwrap();
    vault
        .put_record(
            "hidden-key",
            VaultItemKind::Preference,
            "private label",
            &["film".into()],
            VaultAccess::Deny,
            [("preference".into(), "private content".into())].into(),
            None,
        )
        .unwrap();
    for pending in [false, true] {
        let mut photo = Moment::new(
            "film".into(),
            MomentBody {
                title: "private trip".into(),
                story: format!("distinct photo story {pending}"),
                ..Default::default()
            },
            Default::default(),
        );
        photo.pending = pending;
        vault.save_moment(photo, Vec::new()).unwrap();
    }
    store
        .create_skill("shoot", "外拍流程", &["film".into()], "test")
        .unwrap();
    let output = temp.path().join("custom.pctx.enc");
    export(&store, Some(&vault), "scene-backup-only", &output).unwrap();
    drop(vault);
    let dest = temp.path().join("restored");
    import(&output, &dest, "scene-backup-only", false).unwrap();
    for profile in [store, PContextStore::new(dest)] {
        profile.init().unwrap();
        assert_eq!(profile.list_scenes().unwrap().len(), 2);
        assert_eq!(profile.get_scene("film").unwrap(), custom);
        assert_eq!(
            profile.find_scene_references("film").unwrap(),
            ["skill:shoot", "vault:1", "moments:2"]
        );
        assert!(matches!(
            profile.delete_scene("film"),
            Err(pcontext_core::CoreError::SceneInUse { .. })
        ));
        profile.delete_skill("shoot").unwrap();
        assert!(matches!(
            VaultStore::delete_scene_if_unused(&profile, "film"),
            Err(pcontext_core::CoreError::SceneInUse { .. })
        ));
        assert_eq!(
            profile.find_scene_references("film").unwrap(),
            ["vault:1", "moments:2"]
        );
    }
}
