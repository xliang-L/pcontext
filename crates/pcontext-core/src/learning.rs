//! On-device delivery receipts and feedback. Restrict storage to identifiers,
//! counters and an allow-listed vocabulary of workflow steps. No raw hook events.
use crate::{guidance::fingerprint, CoreError, PContextStore, ProjectScope, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Default, Debug, Serialize)]
pub struct Stats {
    pub shown: u32,
    pub helpful: u32,
    pub harmful: u32,
    pub last_shown: i64,
    pub last_feedback: i64,
}

impl Stats {
    /// Feedback affects tie breaking, not access or the relevance threshold.
    pub(crate) fn adjustment(&self) -> i32 {
        let age = (Utc::now().timestamp() - self.last_feedback).max(0) as f64 / 86400.;
        let weight = (self.helpful as f64 - 3. * self.harmful as f64) * 0.5f64.powf(age / 60.);
        (weight * 4.).round().clamp(-20., 12.) as i32
    }
    pub fn needs_review(&self) -> bool {
        self.harmful > 0 && self.harmful.saturating_mul(2) >= self.helpful
            || (self.last_shown > 0
                && Utc::now().timestamp() - self.last_shown.max(self.last_feedback) > 90 * 86400)
    }
}
#[derive(Clone, Copy, Deserialize, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Feedback {
    Helpful,
    Harmful,
    Reset,
}

pub struct Journal(Connection);

#[derive(Debug)]
pub struct Workflow {
    pub id: i64,
    pub harness: String,
    pub project: ProjectScope,
    pub session: String,
    pub steps: Vec<String>,
}

impl Journal {
    pub fn open(store: &PContextStore) -> Result<Self> {
        store.ensure_initialized()?;
        let path = store.runtime_dir().join("learning.sqlite");
        if path.is_symlink() {
            return Err(CoreError::Conflict("Invalid learning database".into()));
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_millis(150))?;
        conn.execute_batch("
          PRAGMA journal_mode=WAL;
          CREATE TABLE IF NOT EXISTS metrics(
            version TEXT PRIMARY KEY,shown INTEGER NOT NULL DEFAULT 0,helpful INTEGER NOT NULL DEFAULT 0,
            harmful INTEGER NOT NULL DEFAULT 0,last_shown INTEGER NOT NULL DEFAULT 0,last_feedback INTEGER NOT NULL DEFAULT 0);
          CREATE TABLE IF NOT EXISTS delivered(
            scope TEXT,version TEXT,at_time INTEGER NOT NULL,PRIMARY KEY(scope,version));
          CREATE INDEX IF NOT EXISTS delivered_age ON delivered(at_time);
          CREATE TABLE IF NOT EXISTS steps(
            id INTEGER PRIMARY KEY, scope TEXT,host TEXT,call_id TEXT,step TEXT,at_time INTEGER NOT NULL,UNIQUE(scope,call_id));
          CREATE TABLE IF NOT EXISTS workflows(
            id INTEGER PRIMARY KEY AUTOINCREMENT,host TEXT,scope TEXT,project TEXT,name TEXT,steps TEXT,at_time INTEGER NOT NULL);
        ")?;
        Ok(Self(conn))
    }

    pub fn stats(&self) -> Result<HashMap<String, Stats>> {
        let mut stmt = self.0.prepare(
            "SELECT version,shown,helpful,harmful,last_shown,last_feedback FROM metrics",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                Stats {
                    shown: r.get(1)?,
                    helpful: r.get(2)?,
                    harmful: r.get(3)?,
                    last_shown: r.get(4)?,
                    last_feedback: r.get(5)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn feedback(&self, version: &str, vote: Feedback) -> Result<()> {
        if version.len() != 32 || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CoreError::Conflict("Invalid lesson version".into()));
        }
        let (up, down) = match vote {
            Feedback::Helpful => (1, 0),
            Feedback::Harmful => (0, 1),
            Feedback::Reset => (0, 0),
        };
        self.0.execute("INSERT INTO metrics(version,helpful,harmful,last_feedback) VALUES (?1,?2,?3,unixepoch())
            ON CONFLICT(version) DO UPDATE SET helpful=helpful*?4+?2,harmful=harmful*?4+?3,last_feedback=unixepoch()",
            params![version,up,down,up+down])?;
        Ok(())
    }

    pub fn clear(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "DELETE FROM metrics; DELETE FROM delivered; DELETE FROM steps; DELETE FROM workflows;",
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn reset_session(&self, scope: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM delivered WHERE scope=?1", [scope])?;
        Ok(())
    }

    pub(crate) fn deliver(
        &mut self,
        scope: &str,
        ordered: &[(String, usize)],
        limit: usize,
        budget: usize,
    ) -> Result<Vec<usize>> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM delivered WHERE at_time < unixepoch()-86400",
            [],
        )?;
        let mut selected = Vec::new();
        let mut left = budget;
        for (index, (ver, size)) in ordered.iter().enumerate() {
            if selected.len() >= limit {
                break;
            }
            if *size > left {
                continue;
            }
            if tx.execute(
                "INSERT OR IGNORE INTO delivered(scope,version,at_time) VALUES (?1,?2,unixepoch())",
                params![scope, ver],
            )? == 1
            {
                tx.execute(
                    "INSERT INTO metrics(version,shown,last_shown) VALUES (?1,1,unixepoch())
                    ON CONFLICT(version) DO UPDATE SET shown=shown+1,last_shown=unixepoch()",
                    [ver],
                )?;
                selected.push(index);
                left -= size;
            }
        }
        tx.commit()?;
        Ok(selected)
    }

    pub(crate) fn step(&self, host: &str, session: &str, call_id: &str, step: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM steps WHERE at_time < unixepoch()-3600", [])?;
        self.0.execute(
            "INSERT OR IGNORE INTO steps(scope,host,call_id,step,at_time)
            SELECT ?1,?2,?3,?4,unixepoch() WHERE (SELECT COUNT(*) FROM steps WHERE scope=?1)<16",
            params![session, host, fingerprint(call_id.as_bytes()), step],
        )?;
        Ok(())
    }

    /// Only complete, nontrivial sequences survive. Never infer success from Stop.
    pub(crate) fn finish(&mut self, host: &str, scope: &str, project: &ProjectScope) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut steps = tx
            .prepare(
                "SELECT step FROM steps WHERE scope=?1 AND at_time>=unixepoch()-3600 ORDER BY id",
            )?
            .query_map([scope], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tx.execute("DELETE FROM steps WHERE scope=?1", [scope])?;
        tx.execute(
            "DELETE FROM workflows WHERE at_time < unixepoch()-604800",
            [],
        )?;
        steps.dedup();
        if steps.len() >= 2 && steps.last().is_some_and(|x| x.starts_with("ok ")) {
            let trace = steps.join("\n");
            let queued: Option<i64> = tx
                .query_row(
                    "SELECT id FROM workflows WHERE host=?1 AND project=?2 AND steps=?3 LIMIT 1",
                    params![host, project.id, trace],
                    |r| r.get(0),
                )
                .optional()?;
            if queued.is_none() {
                tx.execute("INSERT INTO workflows(host,scope,project,name,steps,at_time) VALUES(?1,?2,?3,?4,?5,unixepoch())",
                    params![host,scope,project.id,project.name,trace])?;
                tx.execute("DELETE FROM workflows WHERE id NOT IN (SELECT id FROM workflows ORDER BY id DESC LIMIT 100)",[])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn pending(&self, host: &str, limit: usize) -> Result<Vec<Workflow>> {
        let mut stmt=self.0.prepare("SELECT id,scope,project,name,steps FROM workflows WHERE host=?1 AND at_time>=unixepoch()-604800 ORDER BY id LIMIT ?2")?;
        let rows = stmt.query_map(params![host, limit.min(100) as i64], |r| {
            Ok(Workflow {
                id: r.get(0)?,
                harness: host.into(),
                session: r.get(1)?,
                project: ProjectScope {
                    id: r.get(2)?,
                    name: r.get(3)?,
                },
                steps: r.get::<_, String>(4)?.lines().map(str::to_owned).collect(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn consume(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM workflows WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn discard_workflows(&mut self, host: &str) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM steps WHERE host=?1", [host])?;
        tx.execute("DELETE FROM workflows WHERE host=?1", [host])?;
        tx.commit()?;
        Ok(())
    }
}
