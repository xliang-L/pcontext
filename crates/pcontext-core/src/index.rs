use std::collections::HashSet;
use std::path::Path;
use std::time::UNIX_EPOCH;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::Result;
use crate::model::{ContextKind, ItemStatus};
use crate::store::PContextStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub scenes: Vec<String>,
    pub priority: String,
    pub snippet: String,
    pub body: String,
}

pub struct SearchIndex {
    conn: Connection,
}

impl SearchIndex {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE VIRTUAL TABLE IF NOT EXISTS context_fts USING fts5(
                id UNINDEXED,
                kind UNINDEXED,
                scenes UNINDEXED,
                priority UNINDEXED,
                title,
                body,
                tokenize = 'unicode61'
            );
            CREATE TABLE IF NOT EXISTS index_meta (
                key TEXT PRIMARY KEY,
                val TEXT NOT NULL
            );
            ",
        )?;
        Ok(Self { conn })
    }

    pub fn open_for_store(store: &PContextStore) -> Result<Self> {
        store.ensure_initialized()?;
        Self::open(&store.index_db_path())
    }

    /// Rebuild the FTS5 index from all active L1/L2 items on disk.
    pub fn rebuild(&mut self, store: &PContextStore) -> Result<usize> {
        let items = store.list_context_items(None)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM context_fts", [])?;

        let mut count = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO context_fts (id, kind, scenes, priority, title, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for item in items {
                if item.status != ItemStatus::Active {
                    continue;
                }
                let scenes_csv = item.scenes.join(",");
                let priority = format!("{:?}", item.priority).to_lowercase();
                stmt.execute(params![
                    item.id,
                    item.kind.to_string(),
                    scenes_csv,
                    priority,
                    item.title,
                    item.body,
                ])?;
                count += 1;
            }
        }
        tx.execute(
            "INSERT INTO index_meta (key, val) VALUES ('fingerprint', ?1)
             ON CONFLICT(key) DO UPDATE SET val = excluded.val",
            params![compute_items_dir_fingerprint(store)],
        )?;
        tx.commit()?;
        Ok(count)
    }

    /// Rebuild FTS5 index only when on-disk L1/L2 markdown files changed (cheap stat fingerprint).
    pub fn sync_if_stale(&mut self, store: &PContextStore) -> Result<bool> {
        let current = compute_items_dir_fingerprint(store);
        let stored: Option<String> = self
            .conn
            .query_row(
                "SELECT val FROM index_meta WHERE key = 'fingerprint'",
                [],
                |row| row.get(0),
            )
            .ok();
        if stored.as_deref() == Some(current.as_str()) {
            return Ok(false);
        }
        self.rebuild(store)?;
        Ok(true)
    }

    /// Search active items strictly scoped to `allowed_scenes`.
    pub fn search(
        &self,
        query: &str,
        allowed_scenes: &[String],
        kind_filter: Option<ContextKind>,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let allowed_set: HashSet<&str> = allowed_scenes.iter().map(|s| s.as_str()).collect();
        if allowed_set.is_empty() {
            return Ok(Vec::new());
        }

        let safe_query = build_fts_query(query);
        let fetch_limit = (limit.max(1) * 4) as i64;
        let kind_str = kind_filter.map(|k| k.to_string());

        let mut results = Vec::new();
        if safe_query.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT id, kind, scenes, priority, title, body FROM context_fts LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![fetch_limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?;

            for row in rows {
                let (id, kind, scenes_csv, priority, title, body) = row?;
                if let Some(ref kf) = kind_str {
                    if &kind != kf {
                        continue;
                    }
                }
                let scenes = split_csv(&scenes_csv);
                if scenes.iter().any(|s| allowed_set.contains(s.as_str())) {
                    let snippet = truncate_chars(&body, 220);
                    results.push(SearchHit {
                        id,
                        kind,
                        title,
                        scenes,
                        priority,
                        snippet,
                        body,
                    });
                    if results.len() >= limit {
                        break;
                    }
                }
            }
            return Ok(results);
        }

        let mut stmt = self.conn.prepare(
            "SELECT id, kind, scenes, priority, title, snippet(context_fts, 5, '[', ']', '...', 24), body
             FROM context_fts
             WHERE context_fts MATCH ?1
             ORDER BY bm25(context_fts)
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![safe_query, fetch_limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;

        for row in rows {
            let (id, kind, scenes_csv, priority, title, snippet, body) = row?;
            if let Some(ref kf) = kind_str {
                if &kind != kf {
                    continue;
                }
            }
            let scenes = split_csv(&scenes_csv);
            if scenes.iter().any(|s| allowed_set.contains(s.as_str())) {
                results.push(SearchHit {
                    id,
                    kind,
                    title,
                    scenes,
                    priority,
                    snippet,
                    body,
                });
                if results.len() >= limit {
                    break;
                }
            }
        }
        Ok(results)
    }
}

fn split_csv(csv: &str) -> Vec<String> {
    csv.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let taken: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

/// Convert user search input into safe quoted FTS5 terms (OR-combined for recall).
fn build_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-'))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect();
    tokens.join(" OR ")
}

fn compute_items_dir_fingerprint(store: &PContextStore) -> String {
    let mut entries = Vec::new();
    for dir in [store.memories_dir(), store.methodologies_dir()] {
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(dir)
            .min_depth(1)
            .max_depth(2)
            .into_iter()
            .flatten()
        {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("md") {
                let meta = std::fs::metadata(path).ok();
                let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let mtime_nanos = meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                entries.push(format!("{}|{}|{}", path.display(), len, mtime_nanos));
            }
        }
    }
    entries.sort();
    let mut hash: u64 = 0xcbf29ce484222325;
    for e in entries {
        for b in e.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
