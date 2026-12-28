//! Writes are staged on the same filesystem. Never truncate a prior version on failure.
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use crate::{CoreError, PContextStore, Result};

pub fn write_atomic(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    write_staged(path, bytes.as_ref(), false)
}

pub fn create_new(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    write_staged(path, bytes.as_ref(), true).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            CoreError::Conflict(format!(
                "{} already exists. Choose a different ID or edit the existing entry.",
                path.display()
            ))
        } else {
            e.into()
        }
    })
}

fn write_staged(path: &Path, bytes: &[u8], exclusive: bool) -> io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(metadata) = path.symlink_metadata() {
        if !metadata.is_file() || exclusive {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Refusing to replace {}", path.display()),
            ));
        }
        tmp.as_file().set_permissions(metadata.permissions())?;
    }
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if exclusive {
        tmp.persist_noclobber(path)
    } else {
        tmp.persist(path)
    }
    .map(|_| ())
    .map_err(|e| e.error)
}

impl PContextStore {
    /// Serialize dependent read/validate/commit operations across CLI, daemon and MCP.
    pub fn lock(&self, domain: &str) -> Result<File> {
        crate::validate_id(domain)?;
        self.ensure_initialized()?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.runtime_dir().join(format!("{domain}.lock")))?;
        file.lock()?;
        Ok(file)
    }
}
