use chrono::Utc;
use pcontext_core::{slugify, CandidateStatus, ContextKind, InboxCandidate, Priority, Scene};
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::json;

use crate::error::{DistillError, Result};
use crate::harvest::{HarvestedSession, SessionTurn};

#[derive(Clone)]
pub struct LlmDistillConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

pub const LLM_SERVICE: &str = "dev.pcontext.distill";

impl Drop for LlmDistillConfig {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.api_key.zeroize();
    }
}

impl LlmDistillConfig {
    pub fn account(id: &str, base: &str) -> String {
        format!("{}@{}", id, base.trim().trim_end_matches('/'))
    }

    pub fn validate_url(raw: &str) -> Result<bool> {
        let url = reqwest::Url::parse(raw.trim())
            .map_err(|_| DistillError::Distill("Enter a valid base URL".into()))?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        if !(url.scheme() == "https" || (local && url.scheme() == "http"))
            || url.password().is_some()
            || !url.username().is_empty()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(DistillError::Distill(
                "Use HTTPS or loopback HTTP, without credentials or query parameters".into(),
            ));
        }
        Ok(local)
    }

    /// The disabled state is an explicit local-only choice, even if another app set a key.
    pub fn from_hub_or_env(settings: &pcontext_core::DistillSettings) -> Option<Self> {
        if !settings.enabled || settings.model.trim().is_empty() {
            return None;
        }
        let local = Self::validate_url(&settings.base_url).ok()?;
        let api_key = if let Some(id) = &settings.keychain_id {
            pcontext_vault::keychain::load(LLM_SERVICE, &Self::account(id, &settings.base_url))
                .ok()?
                .to_string()
        } else if settings.api_key_env.trim().is_empty() {
            String::new()
        } else {
            std::env::var(&settings.api_key_env).unwrap_or_default()
        };
        if !local && api_key.trim().is_empty() {
            return None;
        }
        Some(Self {
            base_url: settings.base_url.trim().into(),
            api_key,
            model: settings.model.clone(),
        })
    }

    /// Discover optional LLM config from environment variables (OpenAI / DeepSeek / custom compatible endpoint).
    pub fn from_env() -> Option<Self> {
        let base = std::env::var("PCONTEXT_LLM_BASE_URL").ok();
        let model = std::env::var("PCONTEXT_LLM_MODEL").ok();
        let api_key = std::env::var("PCONTEXT_LLM_API_KEY").unwrap_or_default();
        if base.is_some() || model.is_some() || !api_key.trim().is_empty() {
            // Respect an explicit endpoint, even if it is misconfigured. Never reroute
            // an intended local request to an unrelated cloud provider.
            let base_url = base.unwrap_or_else(|| "https://api.deepseek.com/v1".into());
            let local = Self::validate_url(&base_url).ok()?;
            let model = model.unwrap_or_else(|| "deepseek-chat".into());
            if model.trim().is_empty() || (!local && api_key.trim().is_empty()) {
                return None;
            }
            return Some(Self {
                base_url,
                api_key,
                model,
            });
        }
        if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
            if !key.trim().is_empty() {
                return Some(Self {
                    base_url: "https://api.deepseek.com/v1".into(),
                    api_key: key,
                    model: "deepseek-chat".into(),
                });
            }
        }
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            if !key.trim().is_empty() {
                return Some(Self {
                    base_url: "https://api.openai.com/v1".into(),
                    api_key: key,
                    model: "gpt-4o-mini".into(),
                });
            }
        }
        None
    }
}

#[derive(Debug, Deserialize)]
struct LlmCandidateDto {
    kind: String,
    title: String,
    body: String,
    scenes: Vec<String>,
    evidence: String,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    skill_name: Option<String>,
}

/// Quick connectivity & credential verification for configured OpenAI-compatible distiller endpoint.
pub fn test_llm_connection(cfg: &LlmDistillConfig) -> Result<String> {
    LlmDistillConfig::validate_url(&cfg.base_url)?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = model_client(cfg, 30)?;
    let mut req = client.post(&url).json(&json!({
        "model": cfg.model,
        "max_tokens": 12,
        "temperature": 0.0,
        "messages": [
            { "role": "user", "content": "Reply with OK" }
        ]
    }));
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send()?;
    let status = resp.status();
    if !status.is_success() {
        return Err(DistillError::Distill(format!("LLM returned HTTP {status}")));
    }
    let body: serde_json::Value = resp.json()?;
    let reply = body["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| DistillError::Distill("Expected a chat completion response".into()))?
        .trim()
        .to_string();
    if !cfg.api_key.is_empty() && reply.contains(&cfg.api_key) {
        return Err(DistillError::Distill("Invalid provider reply".into()));
    }
    Ok(pcontext_vault::scrub_secrets(&reply)
        .scrubbed_text
        .chars()
        .take(120)
        .collect())
}

/// Never send a loopback model request through a system HTTP proxy.
fn model_client(cfg: &LlmDistillConfig, seconds: u64) -> Result<Client> {
    let local = LlmDistillConfig::validate_url(&cfg.base_url)?;
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(seconds));
    Ok(if local { builder.no_proxy() } else { builder }.build()?)
}

#[derive(Default, serde::Serialize)]
pub struct Extraction {
    pub candidates: Vec<InboxCandidate>,
    pub rejected: usize,
    pub omitted: usize,
    pub sent: usize,
}

const MAX_TEXT: usize = 14_000;

/// Preview a supplied passage without reading sessions, the vault or the inbox.
pub fn distill_text(text: &str, scenes: &[Scene], cfg: &LlmDistillConfig) -> Result<Extraction> {
    if text.trim().is_empty() || text.len() > MAX_TEXT {
        return Err(DistillError::Distill(
            "请输入 1–14,000 字节的正文 / Enter 1–14,000 bytes of text".into(),
        ));
    }
    pcontext_core::scrubber::validate_plaintext(&[text])?;
    let turn = SessionTurn {
        role: "user".into(),
        text: text.trim().into(),
    };
    extract_messages(&[turn], "preview", scenes, cfg)
}

pub fn extract_via_llm(
    session: &HarvestedSession,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
) -> Result<Extraction> {
    extract_messages(&session.turns, &session.harness, scenes, cfg)
}

fn extract_messages(
    turns: &[SessionTurn],
    harness: &str,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
) -> Result<Extraction> {
    let mut result = Extraction::default();
    let mut messages = Vec::new();
    let mut bytes = 0;
    let mut at_limit = false;
    for turn in turns.iter().rev().filter(|t| t.role == "user") {
        let text = turn.text.trim();
        if text.is_empty()
            || text.contains("<REDACTED:")
            || pcontext_core::scrubber::validate_plaintext(&[text]).is_err()
        {
            continue;
        }
        if at_limit || bytes + text.len() > MAX_TEXT || messages.len() >= 80 {
            // Do not skip over a long correction and send an earlier preference by itself.
            at_limit = true;
            result.omitted += 1;
            continue;
        }
        bytes += text.len();
        messages.push(text);
    }
    if messages.is_empty() {
        return Ok(result);
    }
    messages.reverse();
    result.sent = messages.len();
    let catalog = scenes
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": pcontext_vault::scrub_secrets(&s.name).scrubbed_text,
                "scope": pcontext_vault::scrub_secrets(&s.description).scrubbed_text
            })
        })
        .collect::<Vec<_>>();
    let input = json!({"available_scenes":catalog,"user_messages":messages});
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = model_client(cfg, 90)?;
    let mut request = client.post(&url).json(&json!({
        "model":cfg.model,
        "temperature":0.0,
        "max_tokens":1800,
        "response_format":{"type":"json_object"},
        "messages":[
           {"role":"system","content":include_str!("distill-prompt.txt")},
           {"role":"user","content":input.to_string()}
        ]
    }));
    if !cfg.api_key.trim().is_empty() {
        request = request.bearer_auth(&cfg.api_key);
    }
    let response = request.send()?;
    if !response.status().is_success() {
        return Err(DistillError::Distill(format!(
            "Model HTTP {}",
            response.status()
        )));
    }
    let answer: serde_json::Value = response.json()?;
    let reply = &answer["choices"][0];
    if reply["finish_reason"] == "length" {
        return Err(DistillError::Distill(
            "模型回答被截断 / Incomplete model response".into(),
        ));
    }
    let content = reply["message"]["content"]
        .as_str()
        .ok_or_else(|| DistillError::Distill("Missing model content".into()))?
        .trim();
    let json = content
        .strip_prefix("```json")
        .or_else(|| content.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(content);
    let parsed: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| DistillError::Distill("模型没有返回有效 JSON / Invalid model JSON".into()))?;
    let rows = parsed["candidates"]
        .as_array()
        .ok_or_else(|| DistillError::Distill("Missing candidates array".into()))?;
    if rows.len() > 6 {
        return Err(DistillError::Distill(
            "Too many suggestions in the model response".into(),
        ));
    }
    for row in rows {
        if let Some(candidate) = validated_candidate(row, &messages, harness, scenes, cfg) {
            result.candidates.push(candidate);
        } else {
            result.rejected += 1;
        }
    }
    Ok(result)
}

fn validated_candidate(
    row: &serde_json::Value,
    messages: &[&str],
    harness: &str,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
) -> Option<InboxCandidate> {
    let dto: LlmCandidateDto = serde_json::from_value(row.clone()).ok()?;
    let title = dto.title.trim();
    let body = dto.body.trim();
    let evidence = dto.evidence.trim();
    let fields = [
        title,
        body,
        evidence,
        dto.skill_name.as_deref().unwrap_or(""),
        cfg.model.as_str(),
    ];
    if title.is_empty()
        || title.chars().count() > 80
        || body.is_empty()
        || body.chars().count() > 2400
        || !(4..=240).contains(&evidence.chars().count())
        || !messages.iter().any(|t| t.contains(evidence))
        || fields.iter().any(|s| {
            s.contains("<REDACTED:") || (!cfg.api_key.is_empty() && s.contains(&cfg.api_key))
        })
        || pcontext_core::scrubber::validate_plaintext(&fields).is_err()
        || dto.scenes.len() != 1
        || !scenes.iter().any(|s| s.id == dto.scenes[0])
    {
        return None;
    }
    let (kind, skill_name) = match dto.kind.as_str() {
        "skill" => {
            let slug = dto
                .skill_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| slugify(title));
            pcontext_core::validate_id(&slug).ok()?;
            (ContextKind::Methodology, Some(slug))
        }
        "methodology" => (ContextKind::Methodology, None),
        "memory" => (ContextKind::Memory, None),
        _ => return None,
    };
    let priority = match dto.priority.as_deref() {
        Some("high") => Priority::High,
        Some("low") => Priority::Low,
        _ => Priority::Normal,
    };
    Some(InboxCandidate {
        id: pcontext_core::review::candidate_id("dist", title),
        kind,
        title: title.to_owned(),
        body: body.to_owned(),
        scenes: dto.scenes,
        priority,
        proposed_by: format!("distill:{harness}"),
        created_at: Utc::now(),
        status: CandidateStatus::Pending,
        skill_name,
        is_vault_hint: false,
        source_quote: Some(evidence.into()),
        source_model: Some(cfg.model.clone()),
    })
}
