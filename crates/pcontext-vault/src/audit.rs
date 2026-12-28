use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::error::Result;
use crate::model::{AuditEvent, AuditOutcome};

pub struct AuditLog {
    conn: Connection,
}

impl AuditLog {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS audit_events (
                id TEXT PRIMARY KEY,
                timestamp TEXT NOT NULL,
                harness TEXT NOT NULL,
                scene TEXT NOT NULL,
                item_id TEXT NOT NULL,
                fields_json TEXT NOT NULL,
                reason TEXT NOT NULL,
                outcome TEXT NOT NULL,
                ephemeral_lease_id TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_audit_ts ON audit_events(timestamp DESC);
            ",
        )?;
        Ok(Self { conn })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        harness: &str,
        scene: &str,
        item_id: &str,
        fields: &[String],
        reason: &str,
        outcome: AuditOutcome,
        ephemeral_lease_id: Option<String>,
    ) -> Result<AuditEvent> {
        let ev = AuditEvent {
            id: Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            harness: harness.to_string(),
            scene: scene.to_string(),
            item_id: item_id.to_string(),
            fields: fields.to_vec(),
            reason: reason.to_string(),
            outcome,
            ephemeral_lease_id,
        };
        self.conn.execute(
            "INSERT INTO audit_events (id, timestamp, harness, scene, item_id, fields_json, reason, outcome, ephemeral_lease_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                ev.id,
                ev.timestamp.to_rfc3339(),
                ev.harness,
                ev.scene,
                ev.item_id,
                serde_json::to_string(&ev.fields)?,
                ev.reason,
                ev.outcome.to_string(),
                ev.ephemeral_lease_id,
            ],
        )?;
        Ok(ev)
    }

    pub fn list_recent(&self, limit: usize) -> Result<Vec<AuditEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, timestamp, harness, scene, item_id, fields_json, reason, outcome, ephemeral_lease_id
             FROM audit_events
             ORDER BY timestamp DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |row| {
            let ts_raw: String = row.get(1)?;
            let fields_raw: String = row.get(5)?;
            let outcome_raw: String = row.get(7)?;
            Ok((
                row.get::<_, String>(0)?,
                ts_raw,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                fields_raw,
                row.get::<_, String>(6)?,
                outcome_raw,
                row.get::<_, Option<String>>(8)?,
            ))
        })?;

        let mut events = Vec::new();
        for row in rows {
            let (id, ts_raw, harness, scene, item_id, fields_raw, reason, outcome_raw, lease) =
                row?;
            let timestamp = DateTime::parse_from_rfc3339(&ts_raw)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let fields: Vec<String> = serde_json::from_str(&fields_raw).unwrap_or_default();
            let outcome = match outcome_raw.as_str() {
                "approved" => AuditOutcome::Approved,
                "denied" => AuditOutcome::Denied,
                "expired" => AuditOutcome::Expired,
                _ => AuditOutcome::BlockedByPolicy,
            };
            events.push(AuditEvent {
                id,
                timestamp,
                harness,
                scene,
                item_id,
                fields,
                reason,
                outcome,
                ephemeral_lease_id: lease,
            });
        }
        Ok(events)
    }
}
