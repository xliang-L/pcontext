use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use pcontext_core::{validate_id, PContextStore, VaultAccess};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::crypto::{decrypt_aead, derive_key_argon2id, encrypt_aead, random_salt, MasterKey};
use crate::error::{Result, VaultError};
use crate::model::{EphemeralLease, VaultItemKind, VaultItemMeta, VaultItemSecret};

#[path = "moments.rs"]
pub mod moments;

const KEYRING_SERVICE: &str = "dev.pcontext.vault";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnlockMode {
    Passphrase,
    Keychain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultHeader {
    pub version: u32,
    pub vault_id: String,
    pub unlock_mode: UnlockMode,
    /// Present in Passphrase mode (base64 16-byte salt).
    pub argon2_salt_b64: Option<String>,
    /// Present in Passphrase mode: DEK encrypted under Argon2id-derived KEK.
    pub wrapped_dek_b64: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug)]
pub enum RecordWrite {
    Create,
    Update(DateTime<Utc>),
    /// Compatibility with the original library API. Interactive clients use Create or Update.
    Upsert,
}

pub struct VaultStore {
    vault_dir: PathBuf,
    runtime_dir: PathBuf,
    header: VaultHeader,
    key: MasterKey,
    conn: Connection,
}

impl VaultStore {
    fn header_path(vault_dir: &Path) -> PathBuf {
        vault_dir.join("vault.header.json")
    }

    fn db_path(vault_dir: &Path) -> PathBuf {
        vault_dir.join("vault.enc.db")
    }

    fn blobs_dir(vault_dir: &Path) -> PathBuf {
        vault_dir.join("blobs")
    }

    fn ephemeral_dir(runtime_dir: &Path) -> PathBuf {
        runtime_dir.join("ephemeral")
    }

    pub fn is_initialized(store: &PContextStore) -> bool {
        Self::header_path(&store.vault_dir()).is_file()
    }

    pub fn load_header(store: &PContextStore) -> Result<VaultHeader> {
        let hp = Self::header_path(&store.vault_dir());
        if !hp.is_file() {
            return Err(VaultError::NotInitialized);
        }
        let raw = fs::read_to_string(hp)?;
        Ok(serde_json::from_str(&raw)?)
    }

    fn reserve_new(store: &PContextStore) -> Result<fs::File> {
        let guard = store.lock("vault-init")?;
        let dir = store.vault_dir();
        if Self::header_path(&dir).try_exists()?
            || Self::db_path(&dir).try_exists()?
            || (Self::blobs_dir(&dir).is_dir()
                && fs::read_dir(Self::blobs_dir(&dir))?.next().is_some())
        {
            return Err(VaultError::InvalidInput(
                "Vault data already exists. Unlock or restore it, do not initialize again.".into(),
            ));
        }
        Ok(guard)
    }

    fn owner(&self) -> Result<PContextStore> {
        let root = self
            .runtime_dir
            .parent()
            .ok_or_else(|| VaultError::InvalidInput("Missing vault root".into()))?;
        Ok(PContextStore::new(root.into()))
    }

    /// Check only scene IDs in the catalog. This also protects records while the vault is locked.
    pub fn delete_scene_if_unused(store: &PContextStore, id: &str) -> pcontext_core::Result<bool> {
        let _guard = store.lock("vault-write")?;
        let path = Self::db_path(&store.vault_dir());
        if path.try_exists()? {
            let conn =
                Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let count:u64=conn.query_row(
                "SELECT COUNT(*) FROM vault_items WHERE EXISTS (SELECT 1 FROM json_each(vault_items.scenes_json) WHERE value=?1)",
                [id], |row|row.get(0))?;
            let has_moments:bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='personal_moments')", [], |r|r.get(0))?;
            let count = count
                + if has_moments {
                    conn.query_row(
                        "SELECT COUNT(*) FROM personal_moments WHERE scene=?1",
                        [id],
                        |r| r.get::<_, u64>(0),
                    )?
                } else {
                    0
                };
            if count > 0 {
                return Err(pcontext_core::CoreError::SceneInUse {
                    id: id.to_string(),
                    references: vec![format!("vault ({count})")],
                });
            }
        }
        store.delete_scene(id)
    }

    pub fn ensure_new_item(&self, id: &str) -> Result<()> {
        validate_id(id)?;
        match self.get_metadata(id) {
            Err(VaultError::ItemNotFound(_)) => Ok(()),
            Ok(_) => Err(VaultError::InvalidInput(format!(
                "Item '{id}' already exists. Edit it or choose a different ID."
            ))),
            Err(e) => Err(e),
        }
    }

    /// Initialize an encrypted L0 Vault sealed by an Argon2id-derived KEK from a passphrase.
    pub fn init_with_passphrase(store: &PContextStore, passphrase: &str) -> Result<Self> {
        let _guard = Self::reserve_new(store)?;
        if passphrase.chars().count() < 8 || passphrase.trim().is_empty() {
            return Err(VaultError::InvalidInput(
                "passphrase must be at least 8 characters".into(),
            ));
        }
        let vault_dir = store.vault_dir();
        fs::create_dir_all(Self::blobs_dir(&vault_dir))?;
        restrict_dir_mode(&vault_dir);

        let vault_id = Uuid::new_v4().to_string();
        let dek = MasterKey::random();
        let salt = random_salt();
        let kek = derive_key_argon2id(passphrase, &salt)?;
        let wrapped = encrypt_aead(&kek, vault_id.as_bytes(), &dek.0)?;

        let header = VaultHeader {
            version: 1,
            vault_id,
            unlock_mode: UnlockMode::Passphrase,
            argon2_salt_b64: Some(B64.encode(salt)),
            wrapped_dek_b64: Some(B64.encode(wrapped)),
            created_at: Utc::now(),
        };
        pcontext_core::files::create_new(
            &Self::header_path(&vault_dir),
            serde_json::to_string_pretty(&header)?,
        )?;

        let conn = open_vault_db(&Self::db_path(&vault_dir))?;
        Ok(Self {
            vault_dir,
            runtime_dir: store.runtime_dir(),
            header,
            key: dek,
            conn,
        })
    }

    /// Initialize an encrypted L0 Vault whose 256-bit DEK is stored in the OS Keychain.
    pub fn init_with_keychain(store: &PContextStore) -> Result<Self> {
        let _guard = Self::reserve_new(store)?;
        let vault_dir = store.vault_dir();
        fs::create_dir_all(Self::blobs_dir(&vault_dir))?;
        restrict_dir_mode(&vault_dir);

        let vault_id = Uuid::new_v4().to_string();
        let dek = MasterKey::random();
        let encoded = zeroize::Zeroizing::new(B64.encode(dek.0));
        crate::keychain::save_verified(KEYRING_SERVICE, &vault_id, &encoded)?;

        let header = VaultHeader {
            version: 1,
            vault_id,
            unlock_mode: UnlockMode::Keychain,
            argon2_salt_b64: None,
            wrapped_dek_b64: None,
            created_at: Utc::now(),
        };
        pcontext_core::files::create_new(
            &Self::header_path(&vault_dir),
            serde_json::to_string_pretty(&header)?,
        )?;

        let conn = open_vault_db(&Self::db_path(&vault_dir))?;
        Ok(Self {
            vault_dir,
            runtime_dir: store.runtime_dir(),
            header,
            key: dek,
            conn,
        })
    }

    /// Unlock a passphrase-protected vault.
    pub fn unlock_with_passphrase(store: &PContextStore, passphrase: &str) -> Result<Self> {
        let header = Self::load_header(store)?;
        if header.unlock_mode != UnlockMode::Passphrase {
            return Err(VaultError::InvalidInput(
                "vault is configured for OS keychain unlock, not passphrase".into(),
            ));
        }
        let salt_vec = B64
            .decode(
                header
                    .argon2_salt_b64
                    .as_deref()
                    .ok_or_else(|| VaultError::Crypto("missing salt in vault header".into()))?,
            )
            .map_err(|e| VaultError::Crypto(format!("bad salt b64: {e}")))?;
        let salt: [u8; 16] = salt_vec
            .try_into()
            .map_err(|_| VaultError::Crypto("invalid salt length".into()))?;
        let wrapped = B64
            .decode(
                header
                    .wrapped_dek_b64
                    .as_deref()
                    .ok_or_else(|| VaultError::Crypto("missing wrapped DEK".into()))?,
            )
            .map_err(|e| VaultError::Crypto(format!("bad wrapped DEK b64: {e}")))?;

        let kek = derive_key_argon2id(passphrase, &salt)?;
        let mut dek_bytes = decrypt_aead(&kek, header.vault_id.as_bytes(), &wrapped)?;
        let dek = MasterKey::from_slice(&dek_bytes)?;
        dek_bytes.zeroize();

        let vault_dir = store.vault_dir();
        if !Self::db_path(&vault_dir).is_file() {
            return Err(VaultError::InvalidInput(
                "Missing vault database. Restore from backup before unlocking.".into(),
            ));
        }
        let conn = open_vault_db(&Self::db_path(&vault_dir))?;
        Ok(Self {
            vault_dir,
            runtime_dir: store.runtime_dir(),
            header,
            key: dek,
            conn,
        })
    }

    /// Unlock an OS keychain-protected vault.
    pub fn unlock_with_keychain(store: &PContextStore) -> Result<Self> {
        let header = Self::load_header(store)?;
        if header.unlock_mode != UnlockMode::Keychain {
            return Err(VaultError::InvalidInput(
                "vault requires a passphrase to unlock".into(),
            ));
        }
        let entry = keyring::Entry::new(KEYRING_SERVICE, &header.vault_id)
            .map_err(|e| VaultError::Keyring(e.to_string()))?;
        let mut encoded = entry
            .get_password()
            .map_err(|e| VaultError::Keyring(e.to_string()))?;
        let mut raw = B64
            .decode(&encoded)
            .map_err(|e| VaultError::Crypto(format!("bad keychain DEK: {e}")))?;
        encoded.zeroize();
        let dek = MasterKey::from_slice(&raw)?;
        raw.zeroize();

        let vault_dir = store.vault_dir();
        if !Self::db_path(&vault_dir).is_file() {
            return Err(VaultError::InvalidInput(
                "Missing vault database. Restore from backup before unlocking.".into(),
            ));
        }
        let conn = open_vault_db(&Self::db_path(&vault_dir))?;
        Ok(Self {
            vault_dir,
            runtime_dir: store.runtime_dir(),
            header,
            key: dek,
            conn,
        })
    }

    /// Automatically unlock using keychain or `$PCONTEXT_VAULT_PASSPHRASE` / explicit passphrase.
    pub fn unlock_auto(store: &PContextStore, passphrase: Option<&str>) -> Result<Self> {
        let header = Self::load_header(store)?;
        match header.unlock_mode {
            UnlockMode::Keychain => Self::unlock_with_keychain(store),
            UnlockMode::Passphrase => {
                if let Some(p) = passphrase {
                    return Self::unlock_with_passphrase(store, p);
                }
                if let Ok(env_p) = std::env::var("PCONTEXT_VAULT_PASSPHRASE") {
                    if !env_p.is_empty() {
                        return Self::unlock_with_passphrase(store, &env_p);
                    }
                }
                Err(VaultError::Locked)
            }
        }
    }

    /// Export a consistent SQLite snapshot (including WAL) with a portable wrapper
    /// around the existing data key. Never export the keychain entry or change the source.
    pub(crate) fn portable_snapshot(&self, dir: &Path, passphrase: &str) -> Result<()> {
        fs::create_dir_all(dir)?;
        let salt = random_salt();
        let key = derive_key_argon2id(passphrase, &salt)?;
        let mut header = self.header.clone();
        header.unlock_mode = UnlockMode::Passphrase;
        header.argon2_salt_b64 = Some(B64.encode(salt));
        header.wrapped_dek_b64 =
            Some(B64.encode(encrypt_aead(&key, header.vault_id.as_bytes(), &self.key.0)?));
        pcontext_core::files::create_new(
            &Self::header_path(dir),
            serde_json::to_vec_pretty(&header)?,
        )?;
        self.conn
            .backup(rusqlite::DatabaseName::Main, Self::db_path(dir), None)?;
        let conn = Connection::open(Self::db_path(dir))?;
        let mut statement = conn.prepare("SELECT id FROM vault_items WHERE has_blob=1")?;
        fs::create_dir_all(Self::blobs_dir(dir))?;
        for row in statement.query_map([], |r| r.get::<_, String>(0))? {
            let id = row?;
            validate_id(&id)?;
            let name = format!("{id}.enc");
            fs::copy(
                Self::blobs_dir(&self.vault_dir).join(&name),
                Self::blobs_dir(dir).join(&name),
            )?;
        }
        Ok(())
    }

    pub fn header(&self) -> &VaultHeader {
        &self.header
    }

    /// Store or update an encrypted structured record (account, identity fields, secret).
    #[allow(clippy::too_many_arguments)]
    pub fn put_record(
        &self,
        id: &str,
        kind: VaultItemKind,
        label: &str,
        scenes: &[String],
        policy: VaultAccess,
        fields: BTreeMap<String, String>,
        notes: Option<String>,
    ) -> Result<VaultItemMeta> {
        self.write_record(
            id,
            kind,
            label,
            scenes,
            policy,
            fields,
            notes,
            RecordWrite::Upsert,
        )
    }

    /// Serialize read/compare/write across desktop, CLI and the web service. Never hold
    /// this lock while prompting a user for values or a passphrase.
    #[allow(clippy::too_many_arguments)]
    pub fn write_record(
        &self,
        id: &str,
        kind: VaultItemKind,
        label: &str,
        scenes: &[String],
        policy: VaultAccess,
        fields: BTreeMap<String, String>,
        notes: Option<String>,
        mode: RecordWrite,
    ) -> Result<VaultItemMeta> {
        validate_id(id)?;
        let store = self.owner()?;
        let _guard = store.lock("vault-write")?;
        store.validate_scenes(scenes)?;
        if label.trim().is_empty() || fields.keys().any(|s| s.trim().is_empty()) {
            return Err(VaultError::InvalidInput(
                "Label and field names cannot be blank".into(),
            ));
        }
        match mode {
            RecordWrite::Create => self.ensure_new_item(id)?,
            RecordWrite::Update(expected) => {
                let current = self.get_metadata(id)?;
                if current.updated_at != expected {
                    return Err(VaultError::Changed);
                }
                if current.has_blob != (kind == VaultItemKind::Asset) {
                    return Err(VaultError::InvalidInput(
                        "Keep the existing attachment type".into(),
                    ));
                }
            }
            RecordWrite::Upsert => {}
        }
        if matches!(mode, RecordWrite::Create) && kind == VaultItemKind::Asset {
            return Err(VaultError::InvalidInput(
                "Upload attachments using add-asset".into(),
            ));
        }
        let field_names: Vec<String> = fields.keys().cloned().collect();
        let secret = VaultItemSecret { fields, notes };
        let mut pt = serde_json::to_vec(&secret)?;
        let aad = format!("record:{id}");
        let ct = encrypt_aead(&self.key, aad.as_bytes(), &pt)?;
        pt.zeroize();

        let now = Utc::now();
        self.conn.execute(
            "INSERT INTO vault_items
                (id, kind, label, scenes_json, field_names_json, policy, has_blob, blob_filename, blob_mime, blob_size, secret_envelope, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, NULL, NULL, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                kind=excluded.kind,
                label=excluded.label,
                scenes_json=excluded.scenes_json,
                field_names_json=excluded.field_names_json,
                policy=excluded.policy,
                secret_envelope=excluded.secret_envelope,
                updated_at=excluded.updated_at",
            params![
                id,
                kind.to_string(),
                label,
                serde_json::to_string(scenes)?,
                serde_json::to_string(&field_names)?,
                policy.to_string(),
                ct,
                now.to_rfc3339(),
            ],
        )?;

        self.get_metadata(id)
    }

    /// Encrypt an image, PDF or other private attachment.
    #[allow(clippy::too_many_arguments)]
    pub fn put_asset(
        &self,
        id: &str,
        label: &str,
        scenes: &[String],
        policy: VaultAccess,
        src_path: &Path,
        extra_fields: BTreeMap<String, String>,
        notes: Option<String>,
    ) -> Result<VaultItemMeta> {
        validate_id(id)?;
        for s in scenes {
            validate_id(s)?;
        }
        if !src_path.is_file() {
            return Err(VaultError::InvalidInput(format!(
                "source asset file not found: {}",
                src_path.display()
            )));
        }

        let raw = zeroize::Zeroizing::new(fs::read(src_path)?);
        let filename = src_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("asset.bin");
        self.put_asset_bytes(
            id,
            label,
            scenes,
            policy,
            filename,
            &raw,
            extra_fields,
            notes,
        )
    }

    /// Keep upload bytes in memory. The metadata may be shared, so do not store
    /// the original filename, which can disclose the contents of a private attachment.
    #[allow(clippy::too_many_arguments)]
    pub fn put_asset_bytes(
        &self,
        id: &str,
        label: &str,
        scenes: &[String],
        policy: VaultAccess,
        filename: &str,
        raw_bytes: &[u8],
        extra_fields: BTreeMap<String, String>,
        notes: Option<String>,
    ) -> Result<VaultItemMeta> {
        let store = self.owner()?;
        let _guard = store.lock("vault-write")?;
        store.validate_scenes(scenes)?;
        self.ensure_new_item(id)?;
        if label.trim().is_empty() || raw_bytes.is_empty() {
            return Err(VaultError::InvalidInput(
                "Provide a label and non-empty attachment".into(),
            ));
        }
        let blob_size = raw_bytes.len() as u64;
        let mime = guess_mime(filename).to_string();
        let filename = match mime.as_str() {
            "image/png" => "image.png",
            "image/jpeg" => "image.jpg",
            "image/webp" => "image.webp",
            "application/pdf" => "document.pdf",
            _ => "attachment.bin",
        }
        .to_owned();

        let blob_aad = format!("blob:{id}");
        let enc_blob = encrypt_aead(&self.key, blob_aad.as_bytes(), raw_bytes)?;

        fs::create_dir_all(Self::blobs_dir(&self.vault_dir))?;
        let blob_path = Self::blobs_dir(&self.vault_dir).join(format!("{id}.enc"));

        let field_names: Vec<String> = extra_fields.keys().cloned().collect();
        let secret = VaultItemSecret {
            fields: extra_fields,
            notes,
        };
        let mut pt = serde_json::to_vec(&secret)?;
        let aad = format!("record:{id}");
        let ct = encrypt_aead(&self.key, aad.as_bytes(), &pt)?;
        pt.zeroize();

        let now = Utc::now();
        pcontext_core::files::create_new(&blob_path, enc_blob)?;
        let write_result = self.conn.execute(
            "INSERT INTO vault_items
                (id, kind, label, scenes_json, field_names_json, policy, has_blob, blob_filename, blob_mime, blob_size, secret_envelope, updated_at)
             VALUES (?1, 'asset', ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                label,
                serde_json::to_string(scenes)?,
                serde_json::to_string(&field_names)?,
                policy.to_string(),
                filename,
                mime,
                blob_size as i64,
                ct,
                now.to_rfc3339(),
            ],
        );
        if let Err(e) = write_result {
            let _ = fs::remove_file(&blob_path);
            return Err(e.into());
        }

        self.get_metadata(id)
    }

    pub fn get_metadata(&self, id: &str) -> Result<VaultItemMeta> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, label, scenes_json, field_names_json, policy, has_blob, blob_filename, blob_mime, blob_size, updated_at
             FROM vault_items WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Err(VaultError::ItemNotFound(id.to_string()));
        };
        row_to_meta(row)
    }

    /// List non-sensitive metadata catalog, optionally filtered by allowed scenes.
    pub fn list_metadata(&self, allowed_scenes: Option<&[String]>) -> Result<Vec<VaultItemMeta>> {
        let allowed_set: Option<HashSet<&str>> =
            allowed_scenes.map(|s| s.iter().map(String::as_str).collect());

        let mut stmt = self.conn.prepare(
            "SELECT id, kind, label, scenes_json, field_names_json, policy, has_blob, blob_filename, blob_mime, blob_size, updated_at
             FROM vault_items ORDER BY updated_at DESC, id ASC",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let meta = row_to_meta(row)?;
            if let Some(ref allowed) = allowed_set {
                if !meta.scenes.iter().any(|sc| allowed.contains(sc.as_str())) {
                    continue;
                }
            }
            out.push(meta);
        }
        Ok(out)
    }

    /// Decrypt full structured record for an item.
    pub fn reveal_secret(&self, id: &str) -> Result<VaultItemSecret> {
        let mut stmt = self
            .conn
            .prepare("SELECT secret_envelope FROM vault_items WHERE id = ?1")?;
        let mut rows = stmt.query(params![id])?;
        let Some(row) = rows.next()? else {
            return Err(VaultError::ItemNotFound(id.to_string()));
        };
        let ct: Vec<u8> = row.get(0)?;
        let aad = format!("record:{id}");
        let mut pt = decrypt_aead(&self.key, aad.as_bytes(), &ct)?;
        let secret: VaultItemSecret = serde_json::from_slice(&pt)?;
        pt.zeroize();
        Ok(secret)
    }

    /// Decrypt ONLY the requested subset of fields for least-privilege JIT handoff.
    pub fn reveal_fields(
        &self,
        id: &str,
        requested_fields: &[String],
    ) -> Result<BTreeMap<String, String>> {
        let secret = self.reveal_secret(id)?;
        if requested_fields.is_empty() {
            return Ok(secret.fields);
        }
        let mut subset = BTreeMap::new();
        for f in requested_fields {
            let val = secret
                .fields
                .get(f)
                .ok_or_else(|| VaultError::FieldNotFound {
                    item: id.to_string(),
                    field: f.clone(),
                })?;
            subset.insert(f.clone(), val.clone());
        }
        Ok(subset)
    }

    /// Decrypt an encrypted binary asset directly in memory (for localhost Vault Manager preview).
    /// Never writes plaintext bytes to disk.
    pub fn read_blob_bytes(&self, id: &str) -> Result<(Vec<u8>, String)> {
        let meta = self.get_metadata(id)?;
        if !meta.has_blob {
            return Err(VaultError::NoBlob(id.to_string()));
        }
        let enc_path = Self::blobs_dir(&self.vault_dir).join(format!("{id}.enc"));
        let enc_bytes = fs::read(&enc_path)?;
        let blob_aad = format!("blob:{id}");
        let pt = decrypt_aead(&self.key, blob_aad.as_bytes(), &enc_bytes)?;
        let mime = meta
            .blob_mime
            .unwrap_or_else(|| "application/octet-stream".to_string());
        Ok((pt, mime))
    }

    /// Decrypt an encrypted binary asset into `runtime/ephemeral/` with mode 0600 and a TTL lease.
    pub fn materialize_ephemeral_blob(&self, id: &str, ttl_seconds: u64) -> Result<EphemeralLease> {
        let meta = self.get_metadata(id)?;
        if !meta.has_blob {
            return Err(VaultError::NoBlob(id.to_string()));
        }
        let enc_path = Self::blobs_dir(&self.vault_dir).join(format!("{id}.enc"));
        let enc_bytes = fs::read(&enc_path)?;
        let blob_aad = format!("blob:{id}");
        let mut pt = decrypt_aead(&self.key, blob_aad.as_bytes(), &enc_bytes)?;

        let eph_dir = Self::ephemeral_dir(&self.runtime_dir);
        fs::create_dir_all(&eph_dir)?;
        restrict_dir_mode(&eph_dir);

        let lease_id = Uuid::new_v4().to_string();
        let ext = meta
            .blob_filename
            .as_deref()
            .and_then(|n| Path::new(n).extension().and_then(|e| e.to_str()))
            .unwrap_or("bin");
        let dst = eph_dir.join(format!("{lease_id}.{ext}"));

        pcontext_core::files::create_new(&dst, &pt)?;
        pt.zeroize();
        restrict_file_mode(&dst);

        let expires_at = Utc::now() + Duration::seconds(ttl_seconds.clamp(1, 300) as i64);
        Ok(EphemeralLease {
            lease_id,
            path: dst,
            expires_at,
        })
    }

    pub fn delete_item(&self, id: &str) -> Result<bool> {
        validate_id(id)?;
        let _guard = self.owner()?.lock("vault-write")?;
        let affected = self
            .conn
            .execute("DELETE FROM vault_items WHERE id = ?1", params![id])?;
        let blob_path = Self::blobs_dir(&self.vault_dir).join(format!("{id}.enc"));
        if blob_path.is_file() {
            zeroize_and_remove_file(&blob_path)?;
        }
        Ok(affected > 0)
    }
}

/// Overwrite a temporary decrypted file with zeros before unlinking it.
pub fn zeroize_and_remove_file(path: &Path) -> Result<()> {
    if path.is_symlink() || !path.is_file() {
        return Ok(());
    }
    if let Ok(meta) = fs::metadata(path) {
        let len = meta.len() as usize;
        if len > 0 {
            if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
                let zeros = vec![0u8; len.min(65_536)];
                let mut remaining = len;
                while remaining > 0 {
                    let chunk = remaining.min(zeros.len());
                    let _ = f.write_all(&zeros[..chunk]);
                    remaining -= chunk;
                }
                let _ = f.sync_all();
            }
        }
    }
    fs::remove_file(path)?;
    Ok(())
}

fn open_vault_db(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    restrict_file_mode(path);
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        CREATE TABLE IF NOT EXISTS vault_items (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            label TEXT NOT NULL,
            scenes_json TEXT NOT NULL,
            field_names_json TEXT NOT NULL,
            policy TEXT NOT NULL,
            has_blob INTEGER NOT NULL DEFAULT 0,
            blob_filename TEXT,
            blob_mime TEXT,
            blob_size INTEGER,
            secret_envelope BLOB NOT NULL,
            updated_at TEXT NOT NULL
        );
        ",
    )?;
    moments::init(&conn)?;
    Ok(conn)
}

fn row_to_meta(row: &rusqlite::Row<'_>) -> Result<VaultItemMeta> {
    let kind_raw: String = row.get(1)?;
    let scenes_raw: String = row.get(3)?;
    let fields_raw: String = row.get(4)?;
    let policy_raw: String = row.get(5)?;
    let has_blob: i64 = row.get(6)?;
    let blob_size: Option<i64> = row.get(9)?;
    let updated_raw: String = row.get(10)?;

    let kind = match kind_raw.as_str() {
        "account" => VaultItemKind::Account,
        "preference" => VaultItemKind::Preference,
        "identity" => VaultItemKind::Identity,
        "asset" => VaultItemKind::Asset,
        _ => VaultItemKind::Secret,
    };
    let policy = match policy_raw.as_str() {
        "deny" => VaultAccess::Deny,
        "metadata-only" => VaultAccess::MetadataOnly,
        "ask-each-time" => VaultAccess::AskEachTime,
        _ => VaultAccess::Deny,
    };
    let updated_at = DateTime::parse_from_rfc3339(&updated_raw)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(VaultItemMeta {
        id: row.get(0)?,
        kind,
        label: row.get(2)?,
        scenes: serde_json::from_str(&scenes_raw).unwrap_or_default(),
        field_names: serde_json::from_str(&fields_raw).unwrap_or_default(),
        has_blob: has_blob != 0,
        blob_filename: row.get(7)?,
        blob_mime: row.get(8)?,
        blob_size: blob_size.map(|v| v.max(0) as u64),
        policy,
        updated_at,
    })
}

fn guess_mime(filename: &str) -> &'static str {
    match Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(unix)]
fn restrict_dir_mode(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_dir_mode(_path: &Path) {}

#[cfg(unix)]
fn restrict_file_mode(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_file_mode(_path: &Path) {}
