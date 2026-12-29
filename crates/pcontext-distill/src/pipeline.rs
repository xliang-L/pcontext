use std::path::Path;

use pcontext_adapters::AdapterRegistry;
use pcontext_core::{InboxCandidate, PContextStore};
use serde::{Deserialize, Serialize};

use crate::cursor::CursorStore;
use crate::error::{DistillError, Result};
use crate::extractor::{extract_via_llm, LlmDistillConfig};
use crate::harvest::harvest_with_warnings;

#[derive(Clone, Default)]
pub struct SyncOptions {
    /// Sources to scan. A connected tool defaults to itself and accepts only one source.
    pub harnesses: Vec<String>,
    /// Require the configured model to run on loopback. Never contact a remote API.
    pub offline_only: bool,
    /// Preview extracted candidates without writing to inbox or advancing cursors.
    pub dry_run: bool,
    /// Include unchanged sessions only when explicitly requested.
    pub rescan: bool,
    /// Maximum recent sessions per source. Defaults to one when connected and 20 otherwise.
    pub max_sessions_per_harness: Option<usize>,
    /// Optional explicit model configuration, otherwise use the enabled profile.
    pub llm_config: Option<LlmDistillConfig>,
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
    pub filtered: usize,
    pub workflows_processed: usize,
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
    let mut op =
        (!opts.dry_run).then(|| pcontext_core::operations::Operation::start(store, "distill"));
    let cfg = store.load_config()?.distill;
    let llm_cfg = if let Some(model) = &opts.llm_config {
        model.clone()
    } else {
        LlmDistillConfig::configured(store, &cfg)?
    };
    if opts.offline_only
        && (llm_cfg.provider != pcontext_core::ModelSource::Api
            || !LlmDistillConfig::validate_url(&llm_cfg.base_url)?)
    {
        return Err(DistillError::Distill(
            "--offline requires a local model at 127.0.0.1, localhost or [::1]".into(),
        ));
    }
    let _guard = store.lock("harvest")?;
    if let Some(job) = &llm_cfg.progress {
        job.check()?;
    }
    let scenes = llm_cfg.scenes(store)?;
    let cursors = CursorStore::open(&store.index_db_path())?;
    let mut seen = pcontext_core::review::Seen::load(store)?;
    let limit = opts
        .max_sessions_per_harness
        .unwrap_or(if llm_cfg.binding.is_some() { 1 } else { 20 })
        .max(1);
    let target_harnesses: Vec<String> = if llm_cfg.binding.is_some() {
        // A mounted tool never receives every detected client's transcripts
        // implicitly. A different single source requires explicit selection.
        match opts.harnesses.as_slice() {
            [] => vec![llm_cfg.provider.id().to_owned()],
            [only] if !only.trim().is_empty() => vec![only.clone()],
            _ => {
                return Err(DistillError::Distill(
                    "请选择单一会话来源 / Choose one source for a connected tool.".into(),
                ))
            }
        }
    } else if opts.harnesses.is_empty() {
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
        filtered: 0,
        workflows_processed: 0,
        skipped_sessions: 0,
        candidates: Vec::new(),
    };

    'sources: for harness_id in &target_harnesses {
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
        let learn = workflows_allowed(store, harness_id)
            && llm_cfg.binding.as_ref().is_none_or(|mount| {
                harness_id == llm_cfg.provider.id() && mount.scenes.iter().any(|s| s == "coding")
            });
        let mut processed = std::collections::HashSet::new();
        if learn {
            let journal = pcontext_core::learning::Journal::open(store)?;
            for workflow in journal.pending(harness_id, limit.min(8))? {
                if !workflows_allowed(store, harness_id) {
                    break;
                }
                processed.insert(crate::workflow::identity(&workflow));
                let completed = handle_workflow(
                    store,
                    &workflow,
                    &llm_cfg,
                    opts.dry_run,
                    &mut seen,
                    &mut report,
                )?;
                if completed && !opts.dry_run {
                    journal.consume(workflow.id)?;
                }
            }
        }
        let sessions = harvest_with_warnings(
            spec,
            home_dir,
            &cursors,
            limit,
            opts.rescan,
            learn,
            &mut report.warnings,
        )?;

        for session in sessions {
            report.sessions_scanned += 1;
            report.turns_processed += session.turns.len();
            report.secrets_scrubbed += session.redactions.iter().map(|r| r.count).sum::<usize>();

            if let Some(mount) = &llm_cfg.binding {
                mount.check(llm_cfg.provider)?;
            }
            let outcome = match extract_via_llm(&session, &scenes, &llm_cfg) {
                Ok(v) => v,
                Err(err) => {
                    if let Some(job) = &llm_cfg.progress {
                        job.check()?;
                    }
                    report.llm_failed_sessions += 1;
                    if report.llm_failed_sessions <= 5 {
                        report.warnings.push(format!("{} · {err} · 未记录进度，可重试 / Not checkpointed. Retry this session.",session.harness));
                    }
                    // Do not repeatedly launch a disconnected or failing tool.
                    if let Some(mount) = &llm_cfg.binding {
                        mount.check(llm_cfg.provider)?;
                        break 'sources;
                    }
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
            report.filtered += outcome.filtered;
            if outcome.rejected > 0 {
                report.rejected += outcome.rejected;
                report.llm_failed_sessions += 1;
                report.warnings.push(format!("{} · {} 条建议缺少有效原文、分类或场景，未记录进度 / Invalid or ungrounded suggestions discarded. Retry available.",session.harness,outcome.rejected));
            } else if outcome.sent > 0 {
                report.llm_succeeded_sessions += 1;
            }
            if let Some(mount) = &llm_cfg.binding {
                mount.check(llm_cfg.provider)?;
            }
            if let Some(job) = &llm_cfg.progress {
                job.check()?;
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

            let mut finished = true;
            if let Some(project) = session.project.as_ref() {
                for steps in session.completed {
                    if !workflows_allowed(store, harness_id) {
                        break;
                    }
                    let flow = pcontext_core::learning::Workflow {
                        id: 0,
                        harness: harness_id.clone(),
                        session: pcontext_core::guidance::fingerprint(
                            session.session_id.as_bytes(),
                        ),
                        project: project.clone(),
                        steps,
                    };
                    if processed.insert(crate::workflow::identity(&flow)) {
                        finished &= handle_workflow(
                            store,
                            &flow,
                            &llm_cfg,
                            opts.dry_run,
                            &mut seen,
                            &mut report,
                        )?;
                    }
                }
            }
            // The input window is deliberately bounded. A successful scan is complete
            // even if some older turns did not fit. Otherwise every automatic sync
            // would resend the same text and incur another model charge.
            if !opts.dry_run && finished && outcome.rejected == 0 {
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

    if let Some(op) = op.as_mut() {
        op.finish(
            report.llm_failed_sessions > 0 || report.rejected > 0,
            &[
                ("sessions", report.sessions_scanned),
                ("added", report.candidates_queued),
                ("duplicates", report.duplicates_skipped),
                ("failed", report.llm_failed_sessions),
                ("filtered", report.filtered),
                ("rejected", report.rejected),
            ],
        );
    }
    Ok(report)
}

fn workflows_allowed(store: &PContextStore, host: &str) -> bool {
    matches!(host, "codex" | "claude-code")
        && store.get_binding(host).is_ok_and(|b| {
            b.enabled
                && b.recall
                && b.learn_workflows
                && b.harvest.enabled
                && b.write_policy == pcontext_core::WritePolicy::Propose
                && pcontext_core::hooks::resolve_coding(store, &b)
        })
}

fn handle_workflow(
    store: &PContextStore,
    flow: &pcontext_core::learning::Workflow,
    model: &LlmDistillConfig,
    preview: bool,
    seen: &mut pcontext_core::review::Seen,
    report: &mut SyncReport,
) -> Result<bool> {
    let id = crate::workflow::identity(flow);
    if store.inbox_dir().join(format!("{id}.toml")).is_file() {
        return Ok(true);
    }
    report.workflows_processed += 1;
    let decision = crate::workflow::learn(flow, model);
    if let Some(job) = &model.progress {
        job.check()?;
    }
    if let Some(mount) = &model.binding {
        mount.check(model.provider)?;
    }
    match decision {
        Ok(candidate) => {
            report.used_llm = true;
            if let Some(mut row) = candidate {
                if !workflows_allowed(store, &flow.harness) {
                    return Ok(false);
                }
                if seen.reserve(&mut row) {
                    if !preview {
                        store.add_inbox_candidate(&row)?;
                    }
                    report.candidates_queued += 1;
                    report.candidates.push(row);
                } else {
                    report.duplicates_skipped += 1;
                }
            } else {
                report.filtered += 1;
            }
            Ok(true)
        }
        Err(e) => {
            if model.binding.is_some() {
                return Err(e);
            }
            report.llm_failed_sessions += 1;
            if report.warnings.len() < 5 {
                report
                    .warnings
                    .push(format!("Workflow review will retry / 流程复核将重试 · {e}"));
            }
            Ok(false)
        }
    }
}
