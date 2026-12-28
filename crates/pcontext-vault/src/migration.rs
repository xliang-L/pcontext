//! Encrypted portable backups. No local bindings, service state or machine-specific
//! credentials are restored. Decode into a sibling directory, then publish in one rename.
use crate::crypto::{decrypt_aead, derive_key_argon2id, encrypt_aead, random_salt, SALT_LEN};
use crate::{Result, VaultError, VaultStore};
use pcontext_core::{files::create_new, resolve_scenes, PContextStore};
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path};
use walkdir::WalkDir;
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"PCTX\x01\r\n";
const FOLDERS: [&str; 5] = ["scenes", "memories", "methodologies", "skills", "inbox"];
const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FILES: usize = 50_000;

#[derive(Debug, Default, Serialize)]
pub struct MigrationReport {
    pub file_count: usize,
    pub data_bytes: u64,
    pub with_vault: bool,
    pub scenes: usize,
    pub memories: usize,
    pub rules: usize,
    pub skills: usize,
    pub inbox: usize,
    pub vault_items: usize,
    pub attachments: usize,
    pub personal_memories: usize,
    pub memory_photos: usize,
}

fn invalid(msg: &str) -> VaultError {
    VaultError::InvalidInput(msg.into())
}

fn allowed(path: &Path) -> bool {
    if path
        .components()
        .any(|p| !matches!(p, Component::Normal(_)))
        || path.to_str().is_none_or(|s| s.contains(['\\', ':', '\0']))
    {
        return false;
    }
    let parts: Vec<_> = path.iter().map(|x| x.to_string_lossy()).collect();
    if parts.len() < 2 {
        return false;
    }
    match parts[0].as_ref() {
        "scenes" | "inbox" => parts.len() == 2 && parts[1].ends_with(".toml"),
        "memories" | "methodologies" => {
            parts.len() <= 3 && path.extension().is_some_and(|v| v == "md")
        }
        "skills" => parts.len() >= 3 && !parts[1].starts_with('.'),
        "vault" => {
            (parts.len() == 2 && matches!(parts[1].as_ref(), "vault.enc.db" | "vault.header.json"))
                || (parts.len() == 3 && parts[1] == "blobs" && parts[2].ends_with(".enc"))
        }
        _ => false,
    }
}

impl MigrationReport {
    fn add(&mut self, bytes: u64) -> Result<()> {
        self.data_bytes = self.data_bytes.saturating_add(bytes);
        self.file_count += 1;
        if self.data_bytes > MAX_BYTES || self.file_count > MAX_FILES {
            return Err(invalid("Backup limit: 512 MiB or 50,000 files"));
        }
        Ok(())
    }
}

pub fn export(
    store: &PContextStore,
    vault: Option<&VaultStore>,
    passphrase: &str,
    out: &Path,
) -> Result<MigrationReport> {
    store.ensure_initialized()?;
    if passphrase.len() > 4096 {
        return Err(invalid("Passphrase exceeds 4096 bytes"));
    }
    if passphrase.chars().count() < 8 || passphrase.trim().is_empty() {
        return Err(invalid(
            "Use at least 8 characters for the backup passphrase",
        ));
    }
    if out.try_exists()? || out.is_symlink() {
        return Err(invalid(
            "Backup file already exists. Choose a new filename.",
        ));
    }
    let _review = store.lock("review")?;
    let _skills = store.lock("skills")?;
    let _vault = store.lock("vault-write")?;
    let _scenes = store.lock("scenes")?;
    let mut report = MigrationReport {
        file_count: 0,
        data_bytes: 0,
        with_vault: vault.is_some(),
        ..Default::default()
    };
    let _content = store.lock("content-write")?;
    // Count actual library entries, not the number of auxiliary files in each skill.
    report.scenes = store.list_scenes()?.len();
    report.skills = store.list_skills()?.len();
    report.inbox = store.list_inbox(false)?.len();
    for item in store.list_context_items(None)? {
        match item.kind {
            pcontext_core::ContextKind::Memory => report.memories += 1,
            pcontext_core::ContextKind::Methodology => report.rules += 1,
        }
    }
    let snapshot = tempfile::tempdir_in(store.runtime_dir())?;
    if let Some(vault) = vault {
        let items = vault.list_metadata(None)?;
        report.vault_items = items.len();
        (report.personal_memories, report.memory_photos) = vault.moment_counts()?;
        report.attachments = items.iter().filter(|v| v.has_blob).count();
        vault.portable_snapshot(&snapshot.path().join("vault"), passphrase)?;
    }
    let mut archive = tar::Builder::new(zstd::Encoder::new(Vec::new(), 3)?);
    let library = store.library_root();
    for folder in FOLDERS.into_iter().chain(vault.map(|_| "vault")) {
        let root = if folder == "vault" {
            snapshot.path()
        } else {
            library.as_path()
        };
        let dir = root.join(folder);
        if dir.is_symlink() {
            return Err(invalid("Backup directories may not be symbolic links"));
        }
        for entry in WalkDir::new(dir).follow_links(false).sort_by_file_name() {
            let entry = entry.map_err(io::Error::other)?;
            if entry.file_type().is_dir() {
                continue;
            }
            let path = entry.path();
            if !entry.file_type().is_file() {
                return Err(VaultError::InvalidInput(format!(
                    "Cannot pack link or special file: {}",
                    path.display()
                )));
            }
            let name = path.strip_prefix(root).map_err(io::Error::other)?;
            if !allowed(name) {
                continue;
            }
            let size = fs::metadata(path)?.len();
            report.add(size)?;
            let mut file = fs::File::open(path)?;
            archive.append_file(name, &mut file)?;
        }
    }
    let payload = Zeroizing::new(archive.into_inner()?.finish()?);
    let salt = random_salt();
    let key = derive_key_argon2id(passphrase, &salt)?;
    let mut result = MAGIC.to_vec();
    result.extend_from_slice(&salt);
    result.extend_from_slice(&encrypt_aead(&key, MAGIC, &payload)?);
    create_new(out, &result)?;
    Ok(report)
}

/// A verify run also opens the restored catalog and decrypts every entry in the private staging area.
pub fn import(
    source: &Path,
    dest: &Path,
    passphrase: &str,
    verify_only: bool,
) -> Result<MigrationReport> {
    if !source.is_file()
        || source.is_symlink()
        || fs::metadata(source)?.len() > MAX_BYTES + 8 * 1024 * 1024
    {
        return Err(invalid("Expected a local .pctx.enc backup under 520 MiB"));
    }
    if !verify_only && (dest.is_symlink() || dest.try_exists()?) {
        return Err(invalid(
            "Restore into a new location. Existing directories are never overwritten.",
        ));
    }
    let bytes = fs::read(source)?;
    let data = bytes
        .strip_prefix(MAGIC)
        .filter(|d| d.len() > SALT_LEN)
        .ok_or_else(|| invalid("Invalid or unsupported PContext archive"))?;
    let salt: &[u8; SALT_LEN] = data[..SALT_LEN]
        .try_into()
        .map_err(|_| invalid("Missing salt"))?;
    let key = derive_key_argon2id(passphrase, salt)?;
    let payload = Zeroizing::new(decrypt_aead(&key, MAGIC, &data[SALT_LEN..])?);
    drop(bytes);
    let decoder = zstd::Decoder::new(&payload[..])?;
    let mut archive = tar::Archive::new(decoder.take(MAX_BYTES + 64 * 1024 * 1024));
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stage = if verify_only {
        tempfile::tempdir()?
    } else {
        tempfile::Builder::new()
            .prefix(".pcontext-restore-")
            .tempdir_in(parent)?
    };
    let mut seen = HashSet::new();
    let mut report = MigrationReport {
        file_count: 0,
        data_bytes: 0,
        with_vault: false,
        ..Default::default()
    };
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if !entry.header().entry_type().is_file() || !allowed(&path) || !seen.insert(path.clone()) {
            return Err(invalid("Unsupported or duplicate archive entry"));
        }
        report.add(entry.size())?;
        report.with_vault |= path.starts_with("vault");
        let target = stage.path().join(path);
        fs::create_dir_all(target.parent().unwrap())?;
        let mut file = fs::File::create_new(&target)?;
        if io::copy(&mut entry, &mut file)? != entry.size() {
            return Err(invalid("Truncated backup entry"));
        }
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if entry.header().mode()? & 0o111 != 0 {
                0o700
            } else {
                0o600
            };
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
    }
    if !seen.contains(Path::new("scenes/core.toml")) {
        return Err(invalid("Missing core scene"));
    }
    let store = PContextStore::new(stage.path().into());
    store.init()?;
    // Respect deleted starter scenes in the source hub.
    for id in ["life-admin", "coding"] {
        let rel = format!("scenes/{id}.toml");
        if !seen.contains(Path::new(&rel)) {
            fs::remove_file(store.root().join(rel))?;
        }
    }
    let ids: Vec<_> = store.list_scenes()?.into_iter().map(|s| s.id).collect();
    resolve_scenes(&store, &ids)?;
    report.scenes = ids.len();
    report.inbox = store.list_inbox(false)?.len();
    for item in store.list_context_items(None)? {
        match item.kind {
            pcontext_core::ContextKind::Memory => report.memories += 1,
            pcontext_core::ContextKind::Methodology => report.rules += 1,
        }
    }
    report.skills = store.list_skills()?.len();
    if report.with_vault {
        let vault = VaultStore::unlock_with_passphrase(&store, passphrase)?;
        (report.personal_memories, report.memory_photos) = vault.moment_counts()?;
        for moment in vault.moments()? {
            store.validate_scenes(std::slice::from_ref(&moment.scene))?;
            for photo in moment.photos {
                for thumbnail in [true, false] {
                    let original =
                        Zeroizing::new(vault.moment_photo(&moment.id, &photo, thumbnail)?);
                    crate::moments::photo_mime(&original)?;
                }
            }
        }
        for item in vault.list_metadata(None)? {
            report.vault_items += 1;
            report.attachments += usize::from(item.has_blob);
            pcontext_core::validate_id(&item.id)?;
            store.validate_scenes(&item.scenes)?;
            vault.reveal_secret(&item.id)?;
            if item.has_blob {
                let _bytes = Zeroizing::new(vault.read_blob_bytes(&item.id)?.0);
            }
        }
    }
    if !verify_only {
        if dest.try_exists()? || dest.is_symlink() {
            return Err(invalid("Restore location already exists"));
        }
        fs::rename(stage.path(), dest)?;
    }
    Ok(report)
}

/// Restore a verified archive on a new machine without replacing a running
/// daemon's configuration, live sockets or locks. Refuse to hide existing data.
pub fn activate_on_empty(
    store: &PContextStore,
    source: &Path,
    passphrase: &str,
) -> Result<MigrationReport> {
    let temp = tempfile::Builder::new()
        .prefix(".pcontext-receive-")
        .tempdir_in(store.root())?;
    let staged = temp.path().join("verified");
    let report = import(source, &staged, passphrase, false)?;
    let ready = temp.path().join("library");
    fs::create_dir(&ready)?;
    for name in FOLDERS.into_iter().chain(["vault"]) {
        fs::rename(staged.join(name), ready.join(name))?;
    }
    create_new(&ready.join(".pcontext-received"), b"1")?;
    let _harvest = store.lock("harvest")?;
    let _review = store.lock("review")?;
    let _skills = store.lock("skills")?;
    let _init = store.lock("vault-init")?;
    let _vault = store.lock("vault-write")?;
    let _scenes = store.lock("scenes")?;
    let _bindings = store.lock("bindings")?;
    let _content = store.lock("content-write")?;
    if !store.can_activate_transfer()? {
        return Err(invalid("当前资料库已有数据，请恢复到独立目录 / Existing data detected. Restore to a separate folder."));
    }
    fs::rename(ready, store.root().join("library"))?;
    Ok(report)
}
