use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection};

use crate::error::Result;

#[derive(Debug, Clone)]
pub struct FileCursor {
    pub file_path: String,
    pub harness: String,
    pub size_bytes: u64,
    pub mtime_secs: i64,
}

pub struct CursorStore {
    conn: Connection,
}

impl CursorStore {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS harvest_cursors (
                file_path TEXT PRIMARY KEY,
                harness TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                mtime_secs INTEGER NOT NULL,
                updated_at TEXT NOT NULL
            );
            ",
        )?;
        Ok(Self { conn })
    }

    pub fn get(&self, file_path: &Path) -> Result<Option<FileCursor>> {
        let key = file_path.display().to_string();
        let mut stmt = self.conn.prepare(
            "SELECT file_path, harness, size_bytes, mtime_secs FROM harvest_cursors WHERE file_path = ?1",
        )?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(FileCursor {
                file_path: row.get(0)?,
                harness: row.get(1)?,
                size_bytes: row.get::<_, i64>(2)?.max(0) as u64,
                mtime_secs: row.get(3)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn upsert(
        &self,
        file_path: &Path,
        harness: &str,
        size_bytes: u64,
        mtime_secs: i64,
    ) -> Result<()> {
        let key = file_path.display().to_string();
        self.conn.execute(
            "INSERT INTO harvest_cursors (file_path, harness, size_bytes, mtime_secs, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(file_path) DO UPDATE SET
                harness=excluded.harness,
                size_bytes=excluded.size_bytes,
                mtime_secs=excluded.mtime_secs,
                updated_at=excluded.updated_at",
            params![
                key,
                harness,
                size_bytes as i64,
                mtime_secs,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }
}
