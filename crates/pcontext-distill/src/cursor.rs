use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::harvest::HarvestedSession;

/// The prefix is over eligible user messages, independent of assistant output,
/// file encoding, and model window boundaries. Never store transcript text.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct MessageProgress {
    pub count: usize,
    digest: String,
    pub complete: bool,
}

impl MessageProgress {
    pub fn advance(&mut self, messages: &[&str]) {
        for text in messages {
            self.digest =
                pcontext_core::guidance::fingerprint(format!("{}:{text}", self.digest).as_bytes());
            self.count += 1;
        }
        self.complete = false;
    }

    pub fn matches(&self, messages: &[&str]) -> bool {
        let Some(prefix) = messages.get(..self.count) else {
            return false;
        };
        let mut actual = Self::default();
        actual.advance(prefix);
        self.digest == actual.digest
    }
}

#[derive(Debug, Clone)]
pub struct FileCursor {
    pub file_path: String,
    pub harness: String,
    pub size_bytes: u64,
    pub mtime_secs: i64,
    pub subsec_nanos: Option<u32>,
    pub(crate) progress: Option<MessageProgress>,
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
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('harvest_cursors') WHERE name='mtime_nanos')", [], |row| row.get::<_,bool>(0)
        )? {
            conn.execute(
                "ALTER TABLE harvest_cursors ADD COLUMN mtime_nanos INTEGER",
                [],
            )?;
        }
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('harvest_cursors') WHERE name='user_progress')", [], |row| row.get::<_,bool>(0)
        )? {
            conn.execute("ALTER TABLE harvest_cursors ADD COLUMN user_progress TEXT", [])?;
        }
        Ok(Self { conn })
    }

    pub fn get(&self, file_path: &Path) -> Result<Option<FileCursor>> {
        let key = file_path.display().to_string();
        let mut stmt = self.conn.prepare(
            "SELECT file_path, harness, size_bytes, mtime_secs, mtime_nanos, user_progress FROM harvest_cursors WHERE file_path = ?1",
        )?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(FileCursor {
                file_path: row.get(0)?,
                harness: row.get(1)?,
                size_bytes: row.get::<_, i64>(2)?.max(0) as u64,
                mtime_secs: row.get(3)?,
                subsec_nanos: row.get(4)?,
                progress: row
                    .get::<_, Option<String>>(5)?
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?,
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
        self.upsert_precise(file_path, harness, size_bytes, mtime_secs, None)
    }

    pub fn upsert_precise(
        &self,
        file_path: &Path,
        harness: &str,
        size_bytes: u64,
        mtime_secs: i64,
        subsec_nanos: Option<u32>,
    ) -> Result<()> {
        self.write(
            file_path,
            harness,
            size_bytes,
            mtime_secs,
            subsec_nanos,
            None,
        )
    }

    pub(crate) fn checkpoint(
        &self,
        session: &HarvestedSession,
        progress: &MessageProgress,
    ) -> Result<()> {
        self.write(
            &session.source_path,
            &session.harness,
            session.size_bytes,
            session.mtime_secs,
            session.subsec_nanos,
            Some(serde_json::to_string(progress)?),
        )
    }

    fn write(
        &self,
        file_path: &Path,
        harness: &str,
        size_bytes: u64,
        mtime_secs: i64,
        subsec_nanos: Option<u32>,
        progress: Option<String>,
    ) -> Result<()> {
        let key = file_path.display().to_string();
        self.conn.execute(
            "INSERT INTO harvest_cursors (file_path, harness, size_bytes, mtime_secs, updated_at, mtime_nanos, user_progress)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(file_path) DO UPDATE SET
                harness=excluded.harness,
                size_bytes=excluded.size_bytes,
                mtime_secs=excluded.mtime_secs,
                mtime_nanos=excluded.mtime_nanos,
                user_progress=excluded.user_progress,
                updated_at=excluded.updated_at",
            params![
                key,
                harness,
                size_bytes as i64,
                mtime_secs,
                Utc::now().to_rfc3339(), subsec_nanos, progress
            ],
        )?;
        Ok(())
    }
}
