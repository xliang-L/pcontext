pub mod audit;
pub mod crypto;
pub mod error;
pub mod keychain;
pub mod migration;
pub mod model;
pub mod scrubber;
pub mod store;

pub use audit::AuditLog;
pub use error::{Result, VaultError};
pub use model::{
    AuditEvent, AuditOutcome, EphemeralLease, VaultItemKind, VaultItemMeta, VaultItemSecret,
};
pub use scrubber::{scrub_secrets, RedactionRecord, ScrubResult};
pub use store::moments;
pub use store::{zeroize_and_remove_file, RecordWrite, UnlockMode, VaultHeader, VaultStore};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use pcontext_core::{PContextStore, VaultAccess};
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn encrypted_vault_records_assets_and_ephemeral_zeroize() {
        let dir = TempDir::new().unwrap();
        let store = PContextStore::new(dir.path().to_path_buf());
        store.init().unwrap();

        let vault = VaultStore::init_with_passphrase(&store, "correct-horse-battery").unwrap();

        // Store encrypted identity record
        let mut fields = BTreeMap::new();
        fields.insert("full_name".into(), "Zhang San".into());
        fields.insert("phone".into(), "13800138000".into());
        let meta = vault
            .put_record(
                "cn-identity",
                VaultItemKind::Identity,
                "Personal Legal Identity",
                &["life-admin".into()],
                VaultAccess::AskEachTime,
                fields,
                Some("KYC only".into()),
            )
            .unwrap();
        assert_eq!(meta.field_names, vec!["full_name", "phone"]);

        // Store encrypted binary ID photo asset
        let src_img = dir.path().join("sample_id.jpg");
        let fake_jpg = b"\xFF\xD8\xFF\xE0FAKE_ID_CARD_IMAGE_BYTES";
        fs::write(&src_img, fake_jpg).unwrap();

        let asset_meta = vault
            .put_asset(
                "cn-id-front",
                "National ID Card (Front)",
                &["life-admin".into()],
                VaultAccess::AskEachTime,
                &src_img,
                BTreeMap::new(),
                None,
            )
            .unwrap();
        assert!(asset_meta.has_blob);
        assert_eq!(asset_meta.blob_mime.as_deref(), Some("image/jpeg"));

        // Verify encrypted blob on disk does NOT contain raw plaintext bytes
        let enc_bytes = fs::read(store.vault_dir().join("blobs/cn-id-front.enc")).unwrap();
        assert!(!enc_bytes.windows(fake_jpg.len()).any(|w| w == fake_jpg));

        // Wrong passphrase must fail
        assert!(VaultStore::unlock_with_passphrase(&store, "wrong-pass").is_err());

        // Re-unlock with right passphrase and enforce scene-scoped listing
        let unlocked = VaultStore::unlock_with_passphrase(&store, "correct-horse-battery").unwrap();
        assert_eq!(
            unlocked
                .list_metadata(Some(&["coding".into()]))
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            unlocked
                .list_metadata(Some(&["life-admin".into()]))
                .unwrap()
                .len(),
            2
        );

        // Reveal single field only
        let subset = unlocked
            .reveal_fields("cn-identity", &["phone".into()])
            .unwrap();
        assert_eq!(subset.len(), 1);
        assert_eq!(subset.get("phone").map(String::as_str), Some("13800138000"));

        // Materialize ephemeral blob, verify content, then zeroize & remove
        let lease = unlocked
            .materialize_ephemeral_blob("cn-id-front", 30)
            .unwrap();
        assert_eq!(fs::read(&lease.path).unwrap(), fake_jpg);
        zeroize_and_remove_file(&lease.path).unwrap();
        assert!(!lease.path.exists());
    }

    #[test]
    fn secret_scrubber_redacts_keys_passwords_and_id_numbers() {
        let dirty = "Use key sk-ant-api03-abcdef1234567890XYZ and ghp_1234567890abcdefghij123456. \
                     Also password=MySuperSecret99! and ID 11010519900307123X.";
        let res = scrub_secrets(dirty);
        assert!(res.total_redactions() >= 4);
        assert!(!res.scrubbed_text.contains("sk-ant-"));
        assert!(!res.scrubbed_text.contains("ghp_123456"));
        assert!(!res.scrubbed_text.contains("MySuperSecret99"));
        assert!(!res.scrubbed_text.contains("11010519900307123X"));
        assert!(res.scrubbed_text.contains("<REDACTED:ANTHROPIC_KEY>"));
        assert!(res.scrubbed_text.contains("<REDACTED:GITHUB_TOKEN>"));
        assert!(res.scrubbed_text.contains("<REDACTED:CN_ID_NUMBER>"));
    }

    #[test]
    fn audit_log_records_and_queries_events() {
        let dir = TempDir::new().unwrap();
        let audit = AuditLog::open(&dir.path().join("audit.sqlite")).unwrap();
        audit
            .record(
                "dsh",
                "life-admin",
                "cn-id-front",
                &["file_path".into()],
                "Upload developer KYC",
                AuditOutcome::Approved,
                Some("lease-123".into()),
            )
            .unwrap();
        let recent = audit.list_recent(10).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].harness, "dsh");
        assert_eq!(recent[0].outcome, AuditOutcome::Approved);
    }
}
