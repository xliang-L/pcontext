//! Local diagnostic receipts. Never persist prompts, file names, request
//! bodies, model output, free-form errors or account identifiers here.
use crate::{files::write_atomic, PContextStore};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, time::Instant};

const KEEP: usize = 200;
const FILE: &str = "operations.jsonl";

#[derive(Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub at: String,
    pub action: String,
    pub outcome: String,
    pub elapsed_ms: u64,
    pub counts: BTreeMap<String, usize>,
}

/// Newest first. Atomic replacement keeps readers independent of the writer lock.
pub fn recent(store: &PContextStore) -> io::Result<Vec<Receipt>> {
    let path = store.runtime_dir().join(FILE);
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
        Ok(m) if !m.is_file() || m.len() > 1024 * 1024 => {
            return Err(io::Error::other("Invalid operation log"))
        }
        Ok(_) => {}
    }
    fs::read_to_string(path)?
        .lines()
        .rev()
        .take(KEEP)
        .map(|line| serde_json::from_str(line).map_err(io::Error::other))
        .collect()
}

pub struct Operation<'a> {
    store: &'a PContextStore,
    start: Instant,
    action: &'static str,
    outcome: &'static str,
    counts: BTreeMap<String, usize>,
}

impl<'a> Operation<'a> {
    pub fn start(store: &'a PContextStore, action: &'static str) -> Self {
        Self {
            store,
            start: Instant::now(),
            action,
            outcome: "failed",
            counts: BTreeMap::new(),
        }
    }

    pub fn finish(&mut self, partial: bool, counts: &[(&'static str, usize)]) {
        self.outcome = if partial { "partial" } else { "ok" };
        self.counts = counts.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    }

    fn save(&self) -> crate::Result<()> {
        let receipt = Receipt {
            at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            action: self.action.into(),
            outcome: self.outcome.into(),
            elapsed_ms: self.start.elapsed().as_millis() as u64,
            counts: self.counts.clone(),
        };
        let _lock = self.store.lock("operations")?;
        let old = recent(self.store)?;
        let mut buf = Vec::new();
        for row in old.iter().take(KEEP - 1).rev().chain([&receipt]) {
            serde_json::to_writer(&mut buf, row).map_err(io::Error::other)?;
            buf.push(b'\n');
        }
        write_atomic(&self.store.runtime_dir().join(FILE), buf)?;
        Ok(())
    }
}

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        // An early return records a failure. Logging must not turn a completed
        // write into a failed operation that the caller might repeat.
        if let Err(error) = self.save() {
            eprintln!("PContext operation log unavailable: {error}");
        }
    }
}
