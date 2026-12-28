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
            CREATE VIRTUAL TABLE IF NOT EXISTS context_substring USING fts5(
                title, body, tokenize = 'trigram', content = ''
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
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let snapshot = compute_items_dir_fingerprint(store);
        let items = store.list_context_items(None)?;
        tx.execute(
            "INSERT INTO context_substring(context_substring) VALUES ('delete-all')",
            [],
        )?;
        tx.execute("DELETE FROM context_fts", [])?;

        let mut count = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO context_fts (id, kind, scenes, priority, title, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            let mut substr_stmt = tx
                .prepare("INSERT INTO context_substring(rowid, title, body) VALUES (?1, ?2, ?3)")?;
            for item in items {
                if item.status != ItemStatus::Active
                    || item.guidance.paused
                    || item.guidance.project.is_some()
                {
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
                if item.title.chars().chain(item.body.chars()).any(is_cjk) {
                    substr_stmt.execute(params![tx.last_insert_rowid(), item.title, item.body])?;
                }
                count += 1;
            }
        }
        tx.execute(
            "INSERT INTO index_meta (key, val) VALUES ('fingerprint', ?1)
             ON CONFLICT(key) DO UPDATE SET val = excluded.val",
            params![snapshot],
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
        if allowed_scenes.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        // unicode61 supplies Latin prefixes. Trigrams add mid-sentence CJK matches.
        // FTS5 cannot index substrings shorter than 3 characters, so match those literally.
        let terms: Vec<_> = query
            .split_whitespace()
            .map(|term| term.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|term| !term.is_empty())
            .take(64)
            .collect();
        if !query.trim().is_empty() && terms.is_empty() {
            return Ok(vec![]);
        }
        let cjk: Vec<_> = terms
            .iter()
            .copied()
            .filter(|t| t.chars().any(is_cjk))
            .collect();
        let short: Vec<_> = cjk
            .iter()
            .copied()
            .filter(|t| t.chars().count() < 3)
            .collect();
        let long: Vec<_> = terms
            .iter()
            .copied()
            .filter(|t| t.chars().count() >= 3)
            .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
            .collect();
        let mut parts = vec![];
        if terms.is_empty() {
            parts.push("SELECT rowid AS id, 0 AS score FROM context_fts");
        } else {
            parts.push(
                "SELECT rowid AS id, rank AS score FROM context_fts WHERE context_fts MATCH ?1",
            );
        }
        if !long.is_empty() {
            parts
                .push("SELECT rowid, rank FROM context_substring WHERE context_substring MATCH ?2");
        }
        if !short.is_empty() {
            parts.push("SELECT rowid, 0 FROM context_fts WHERE EXISTS (
              SELECT 1 FROM json_each(?3) AS q WHERE instr(lower(title), lower(q.value)) > 0 OR instr(lower(body), lower(q.value)) > 0)");
        }
        // Filter *before* limiting, including for empty queries. Otherwise many matches in
        // another scene can silently crowd out all permitted results.
        let sql = format!("WITH matches AS ({}), best AS (SELECT id, min(score) AS score FROM matches GROUP BY id)
            SELECT f.id, f.kind, f.scenes, f.priority, f.title, f.body FROM best b
            JOIN context_fts f ON f.rowid=b.id
            WHERE (?4 IS NULL OR f.kind=?4) AND EXISTS (
              SELECT 1 FROM json_each(?5) AS sc WHERE instr(',' || f.scenes || ',', ',' || sc.value || ',') > 0
            ) ORDER BY b.score, f.rowid LIMIT ?6", parts.join(" UNION ALL "));
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![
                build_fts_query(&terms.join(" ")),
                long.join(" OR "),
                serde_json::json!(short).to_string(),
                kind_filter.map(|k| k.to_string()),
                serde_json::json!(allowed_scenes).to_string(),
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| {
                let body: String = row.get(5)?;
                Ok(SearchHit {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    scenes: split_csv(&row.get::<_, String>(2)?),
                    priority: row.get(3)?,
                    title: row.get(4)?,
                    snippet: excerpt(&body, &terms),
                    body,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0x20000..=0x323af)
}

fn excerpt(body: &str, terms: &[&str]) -> String {
    let folded = body.to_ascii_lowercase();
    let pos = terms
        .iter()
        .filter_map(|t| folded.find(&t.to_ascii_lowercase()))
        .min()
        .unwrap_or(0);
    let start = body[..pos]
        .char_indices()
        .rev()
        .nth(60)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let text = truncate_chars(&body[start..], 220);
    if start == 0 {
        text
    } else {
        format!("…{text}")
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
    format!("scoped-3:{hash:016x}")
}
