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
