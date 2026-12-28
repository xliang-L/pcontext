use std::path::Path;

use pcontext_adapters::AdapterRegistry;
use pcontext_core::{InboxCandidate, PContextStore};
use serde::{Deserialize, Serialize};

use crate::cursor::CursorStore;
use crate::error::Result;
use crate::extractor::{extract_heuristic, extract_via_llm, LlmDistillConfig};
use crate::harvest::harvest_with_warnings;

#[derive(Clone)]
pub struct SyncOptions {
    /// Specific harness IDs to harvest; empty means all registered harnesses.
    pub harnesses: Vec<String>,
    /// Force local offline heuristic extractor even if LLM env vars exist.
    pub offline_only: bool,
    /// Preview extracted candidates without writing to inbox or advancing cursors.
    pub dry_run: bool,
    /// Include unchanged sessions only when explicitly requested.
    pub rescan: bool,
    /// Maximum recent sessions to inspect per harness per sync run.
    pub max_sessions_per_harness: usize,
    /// Optional explicit LLM config (otherwise checks env vars unless offline_only).
    pub llm_config: Option<LlmDistillConfig>,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            harnesses: Vec::new(),
            offline_only: false,
            dry_run: false,
            rescan: false,
            max_sessions_per_harness: 20,
            llm_config: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub harnesses_scanned: Vec<String>,
    pub sessions_scanned: usize,
    pub turns_processed: usize,
    pub secrets_scrubbed: usize,
    pub candidates_queued: usize,
    pub duplicates_skipped: usize,
    pub used_llm: bool,
    pub llm_configured: bool,
    pub llm_succeeded_sessions: usize,
    pub llm_failed_sessions: usize,
    pub warnings: Vec<String>,
    pub candidates: Vec<InboxCandidate>,
}

/// Run an incremental cross-harness harvest + secret scrub + distillation + Review Inbox enqueue.
pub fn run_sync(
    store: &PContextStore,
    registry: &AdapterRegistry,
    home_dir: &Path,
    opts: &SyncOptions,
) -> Result<SyncReport> {
    store.ensure_initialized()?;
    let _guard = store.lock("harvest")?;
    let scenes = store.list_scenes()?;
    let cursors = CursorStore::open(&store.index_db_path())?;

    let mut seen = pcontext_core::review::Seen::load(store)?;
    let hub_cfg = store.load_config()?;
    let llm_cfg = if opts.offline_only {
        None
    } else {
        opts.llm_config
            .clone()
            .or_else(|| LlmDistillConfig::from_hub_or_env(&hub_cfg.distill))
    };

    let target_harnesses: Vec<String> = if opts.harnesses.is_empty() {
        registry
            .detect_all()
            .into_iter()
            .filter(|d| d.installed)
            .map(|d| d.id)
            .collect()
    } else {
        opts.harnesses.clone()
    };

    let mut warnings = Vec::new();
    if !opts.offline_only && llm_cfg.is_none() {
        warnings.push(
            "Model is disabled or the configured key is unavailable. Using local extraction."
                .to_string(),
        );
    }

    let mut report = SyncReport {
        harnesses_scanned: target_harnesses.clone(),
        sessions_scanned: 0,
        turns_processed: 0,
        secrets_scrubbed: 0,
        candidates_queued: 0,
        duplicates_skipped: 0,
        used_llm: false,
        llm_configured: llm_cfg.is_some(),
        llm_succeeded_sessions: 0,
        llm_failed_sessions: 0,
        warnings,
        candidates: Vec::new(),
    };

    for harness_id in &target_harnesses {
        let spec = registry.get(harness_id)?;
        match store.get_binding(harness_id) {
            Ok(binding) if !binding.harvest.enabled || !binding.enabled => {
                report
                    .warnings
                    .push(format!("Skipped disabled harvest for {harness_id}"));
                continue;
            }
            Err(pcontext_core::CoreError::BindingNotFound(_)) | Ok(_) => {}
            Err(e) => {
                report.warnings.push(format!(
                    "Could not verify harvesting settings for {harness_id}: {e}"
                ));
                continue;
            }
        }
        let sessions = harvest_with_warnings(
            spec,
            home_dir,
            &cursors,
            opts.max_sessions_per_harness,
            opts.rescan,
            &mut report.warnings,
        )?;

        for session in sessions {
            report.sessions_scanned += 1;
            report.turns_processed += session.turns.len();
            report.secrets_scrubbed += session.redactions.iter().map(|r| r.count).sum::<usize>();

            let mut extracted = if let Some(ref cfg) = llm_cfg {
                match extract_via_llm(&session, &scenes, cfg) {
                    Ok(cands) => {
                        report.llm_succeeded_sessions += 1;
                        report.used_llm = true;
                        cands
                    }
                    Err(err) => {
                        report.llm_failed_sessions += 1;
                        if report.warnings.len() < 5 {
                            report.warnings.push(format!(
                                "LLM failed on {} ({}): {err}; fell back to offline heuristic.",
                                session.harness, session.session_id
                            ));
                        }
                        extract_heuristic(&session, &scenes)
                    }
                }
            } else {
                extract_heuristic(&session, &scenes)
            };

            if !session.redactions.is_empty() && !extracted.iter().any(|c| c.is_vault_hint) {
                extracted.extend(
                    extract_heuristic(&session, &scenes)
                        .into_iter()
                        .filter(|c| c.is_vault_hint),
                );
            }
            for mut cand in extracted {
                if !seen.reserve(&mut cand) {
                    report.duplicates_skipped += 1;
                    continue;
                }
                if !opts.dry_run {
                    store.add_inbox_candidate(&cand)?;
                }
                report.candidates_queued += 1;
                report.candidates.push(cand);
            }

            if !opts.dry_run {
                cursors.upsert_precise(
                    &session.source_path,
                    &session.harness,
                    session.size_bytes,
                    session.mtime_secs,
                    session.subsec_nanos,
                )?;
            }
        }
    }

    Ok(report)
}
