//! Optional workflow learning consumes only confirmed command labels. The model
//! decides usefulness and describes applicability, but cannot invent shell steps.
use crate::{
    extractor::{call_model, verify_proposals},
    native::object,
    DistillError, LlmDistillConfig, Result,
};
use pcontext_core::{
    guidance::fingerprint, hooks::safe_step, learning::Workflow, CandidateStatus, ContextKind,
    Guidance, InboxCandidate, Priority,
};
use serde::Deserialize;
use serde_json::{json, Value};

/// Where Codex returns only stdout to a hook, the completed execution record in
/// the same explicitly selected transcript can supply an authoritative exit code.
#[derive(Default)]
pub(crate) struct Completed {
    current: Vec<String>,
    pub batches: Vec<Vec<String>>,
}
impl Completed {
    pub fn push(&mut self, v: &Value) {
        if v["type"] != "event_msg" {
            return;
        }
        let ev = &v["payload"];
        match ev["type"].as_str() {
            Some("task_started" | "turn_aborted" | "turn_failed") => self.current.clear(),
            Some("task_complete" | "turn_completed") => {
                self.current.dedup();
                if self.current.len() >= 2
                    && self.current.last().is_some_and(|s| s.starts_with("ok "))
                {
                    if self.batches.len() >= 3 {
                        self.batches.remove(0);
                    }
                    self.batches.push(std::mem::take(&mut self.current));
                }
                self.current.clear()
            }
            Some("exec_command_end") if self.current.len() < 16 => {
                let Some(code) = ev["exit_code"].as_i64() else {
                    return;
                };
                let source = &ev["command"];
                let raw = if let Some(arr) = source.as_array() {
                    let parts = arr.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                    if parts.len() != arr.len() {
                        return;
                    }
                    match parts.as_slice() {
                        [shell, "-lc" | "-c", cmd]
                            if matches!(shell.rsplit('/').next(), Some("sh" | "bash" | "zsh")) =>
                        {
                            cmd.to_string()
                        }
                        _ => parts.join(" "),
                    }
                } else {
                    source.as_str().unwrap_or_default().to_owned()
                };
                if let Some(step) = safe_step(&raw) {
                    self.current.push(format!(
                        "{} {step}",
                        if code == 0 { "ok" } else { "failed" }
                    ))
                }
            }
            _ => (),
        }
    }
}

#[derive(Deserialize)]
struct Proposal {
    title: String,
    trigger: String,
    rationale: String,
    #[serde(default)]
    cues: Vec<String>,
}
pub(crate) fn identity(flow: &Workflow) -> String {
    format!(
        "run-{}",
        fingerprint(format!("{}\n{}", flow.project.id, flow.steps.join("\n")).as_bytes())
    )
}

pub(crate) fn learn(flow: &Workflow, model: &LlmDistillConfig) -> Result<Option<InboxCandidate>> {
    let mut steps = vec![];
    for status in &flow.steps {
        let Some((outcome, cmd)) = status.split_once(' ') else {
            return Ok(None);
        };
        if !matches!(outcome, "ok" | "failed") || safe_step(cmd).as_deref() != Some(cmd) {
            return Ok(None);
        }
        if outcome == "ok" {
            steps.push(cmd);
        }
    }
    if steps.is_empty()
        || flow.steps.len() < 2
        || !flow.steps.last().is_some_and(|x| x.starts_with("ok "))
    {
        return Ok(None);
    }
    let data = json!({"observed_steps":flow.steps,"project_only":true});
    let schema = object(
        json!({"keep":{"type":"boolean"},"title":{"type":"string"},"trigger":{"type":"string"},
        "rationale":{"type":"string"},"cues":{"type":"array","items":{"type":"string"}}}),
    );
    let answer = call_model(model, include_str!("workflow-prompt.txt"), &data, &schema)?;
    match answer["keep"].as_bool() {
        Some(false) => return Ok(None),
        Some(true) => (),
        None => return Err(DistillError::Distill("Missing workflow decision".into())),
    }
    let mut proposal: Proposal = serde_json::from_value(answer)
        .map_err(|_| DistillError::Distill("Invalid workflow judgement".into()))?;
    proposal.title = proposal.title.trim().to_owned();
    if proposal.title.is_empty()
        || proposal.title.chars().count() > 80
        || proposal.trigger.trim().is_empty()
    {
        return Err(DistillError::Distill("Incomplete workflow label".into()));
    }
    let guidance = Guidance {
        trigger: proposal.trigger,
        rationale: proposal.rationale,
        cues: proposal.cues,
        origin: "workflow".into(),
        project: Some(flow.project.clone()),
        session: flow.session.clone(),
        ..Default::default()
    };
    guidance.validate()?;
    let trace = flow.steps.join("\n");
    let id = identity(flow);
    let body = steps
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}. {}", i + 1, s))
        .collect::<Vec<_>>()
        .join("\n");
    let mut row = InboxCandidate {
        id: id.clone(),
        title: proposal.title,
        kind: ContextKind::Methodology,
        scenes: vec!["coding".into()],
        source_quote: Some(trace),
        source_model: Some(model.label()),
        priority: Priority::Normal,
        created_at: chrono::Utc::now(),
        status: CandidateStatus::Pending,
        body,
        proposed_by: format!("workflow:{}", flow.harness),
        skill_name: (steps.len() > 1).then_some(id),
        guidance,
        is_vault_hint: false,
    };
    pcontext_core::scrubber::validate_plaintext(&[&row.title, &row.body])?;
    if model.semantic_review {
        if !verify_proposals(
            model,
            &data,
            std::slice::from_mut(&mut row),
            Some(&flow.project),
            false,
        )?[0]
        {
            return Ok(None);
        }
        row.guidance.reviewed = true;
    }
    Ok(Some(row))
}
