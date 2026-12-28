use std::path::Path;

use pcontext_adapters::AdapterRegistry;
use pcontext_core::{InboxCandidate, PContextStore};
use serde::{Deserialize, Serialize};

use crate::cursor::CursorStore;
use crate::error::{DistillError, Result};
use crate::extractor::{extract_via_llm, LlmDistillConfig};
use crate::harvest::harvest_with_warnings;

#[derive(Clone)]
pub struct SyncOptions {
    /// Specific harness IDs to harvest; empty means all registered harnesses.
    pub harnesses: Vec<String>,
    /// Require the configured model to run on loopback. Never contact a remote API.
    pub offline_only: bool,
    /// Preview extracted candidates without writing to inbox or advancing cursors.
    pub dry_run: bool,
    /// Include unchanged sessions only when explicitly requested.
    pub rescan: bool,
    /// Maximum recent sessions to inspect per harness per sync run.
    pub max_sessions_per_harness: usize,
    /// Optional explicit model configuration, otherwise use the enabled profile.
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
    pub rejected: usize,
    pub skipped_sessions: usize,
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
    let cfg = store.load_config()?.distill;
    let llm_cfg = opts
        .llm_config
        .clone()
        .or_else(|| LlmDistillConfig::from_hub_or_env(&cfg))
        .ok_or_else(|| {
            DistillError::Distill(
                "请先在设置中启用可用的提炼模型 / Configure a model in Settings before distilling."
                    .into(),
            )
        })?;
    if opts.offline_only && !LlmDistillConfig::validate_url(&llm_cfg.base_url)? {
        return Err(DistillError::Distill(
            "--offline requires a local model at 127.0.0.1, localhost or [::1]".into(),
        ));
    }
    let _guard = store.lock("harvest")?;
    let scenes = store.list_scenes()?;
    let cursors = CursorStore::open(&store.index_db_path())?;
    let mut seen = pcontext_core::review::Seen::load(store)?;
    let target_harnesses: Vec<String> = if opts.harnesses.is_empty() {
        registry.default_harvest_ids(store)?
    } else {
        opts.harnesses.clone()
    };

    let mut report = SyncReport {
        harnesses_scanned: target_harnesses.clone(),
        sessions_scanned: 0,
        turns_processed: 0,
        secrets_scrubbed: 0,
        candidates_queued: 0,
        duplicates_skipped: 0,
        used_llm: false,
        llm_configured: true,
        llm_succeeded_sessions: 0,
        llm_failed_sessions: 0,
        warnings: Vec::new(),
        rejected: 0,
        skipped_sessions: 0,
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

            let outcome = match extract_via_llm(&session, &scenes, &llm_cfg) {
                Ok(v) => v,
                Err(err) => {
                    report.llm_failed_sessions += 1;
                    if report.llm_failed_sessions <= 5 {
                        report.warnings.push(format!("{} · {err} · 未记录进度，可重试 / Not checkpointed. Retry this session.",session.harness));
                    }
                    // Failed calls never create suggestions and never consume a session.
                    continue;
                }
            };
            if outcome.sent == 0 {
                report.skipped_sessions += 1;
            } else {
                report.used_llm = true;
            }
            if outcome.omitted > 0 {
                report.warnings.push(format!(
                    "{} · {} messages exceeded the model input budget",
                    session.harness, outcome.omitted
                ));
            }
            if outcome.rejected > 0 {
                report.rejected += outcome.rejected;
                report.llm_failed_sessions += 1;
                report.warnings.push(format!("{} · {} 条建议缺少有效原文、分类或场景，未记录进度 / Invalid or ungrounded suggestions discarded. Retry available.",session.harness,outcome.rejected));
            } else if outcome.sent > 0 {
                report.llm_succeeded_sessions += 1;
            }
            for mut cand in outcome.candidates {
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

            // The input window is deliberately bounded. A successful scan is complete
            // even if some older turns did not fit. Otherwise every automatic sync
            // would resend the same text and incur another model charge.
            if !opts.dry_run && outcome.rejected == 0 {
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
