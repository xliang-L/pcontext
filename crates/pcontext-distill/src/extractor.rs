use crate::native;
use chrono::Utc;
use pcontext_core::{slugify, CandidateStatus, ContextKind, InboxCandidate, Priority, Scene};
use pcontext_core::{Guidance, ModelSource, ProjectScope};
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{DistillError, Result};
use crate::harvest::{HarvestedSession, SessionTurn};

#[derive(Clone)]
pub struct LlmDistillConfig {
    pub provider: ModelSource,
    pub binding: Option<native::Mount>,
    pub progress: Option<std::sync::Arc<native::Progress>>,
    pub semantic_review: bool,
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
    pub fn cli(provider: ModelSource, model: &str) -> Self {
        Self {
            provider,
            binding: None,
            progress: None,
            semantic_review: true,
            model: model.trim().to_owned(),
            base_url: String::new(),
            api_key: String::new(),
        }
    }
    pub fn mounted(
        store: &pcontext_core::PContextStore,
        provider: ModelSource,
        model: &str,
    ) -> Result<Self> {
        let mut cfg = Self::cli(provider, model);
        cfg.binding = Some(native::Mount::load(store, provider)?);
        Ok(cfg)
    }

    pub fn configured(
        store: &pcontext_core::PContextStore,
        settings: &pcontext_core::DistillSettings,
    ) -> Result<Self> {
        if settings.via_binding && settings.enabled {
            let mut cfg = Self::mounted(store, settings.provider, &settings.cli_model)?;
            cfg.semantic_review = settings.semantic_review;
            return Ok(cfg);
        }
        Self::from_hub_or_env(settings).ok_or_else(|| DistillError::Distill(
            "请先在设置启用模型或选择已挂载工具 / Configure a model in Settings or select a connected tool.".into()
        ))
    }

    pub fn scenes(&self, store: &pcontext_core::PContextStore) -> Result<Vec<Scene>> {
        let mut scenes = store.list_scenes()?;
        if let Some(mount) = &self.binding {
            mount.check(self.provider)?;
            scenes.retain(|s| mount.scenes.contains(&s.id));
        }
        Ok(scenes)
    }

    pub fn label(&self) -> String {
        if self.provider == ModelSource::Api {
            return self.model.clone();
        }
        if self.model.is_empty() {
            self.provider.id().to_owned()
        } else {
            format!("{}/{}", self.provider.id(), self.model)
        }
    }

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
        if !settings.enabled || settings.via_binding {
            return None;
        }
        if settings.provider != ModelSource::Api {
            let mut native = Self::cli(settings.provider, &settings.cli_model);
            native.semantic_review = settings.semantic_review;
            return Some(native);
        }
        if settings.model.trim().is_empty() {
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
            provider: ModelSource::Api,
            binding: None,
            progress: None,
            semantic_review: settings.semantic_review,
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
                provider: ModelSource::Api,
                binding: None,
                progress: None,
                semantic_review: false,
                base_url,
                api_key,
                model,
            });
        }
        if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
            if !key.trim().is_empty() {
                return Some(Self {
                    provider: ModelSource::Api,
                    binding: None,
                    progress: None,
                    semantic_review: false,
                    base_url: "https://api.deepseek.com/v1".into(),
                    api_key: key,
                    model: "deepseek-chat".into(),
                });
            }
        }
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            if !key.trim().is_empty() {
                return Some(Self {
                    provider: ModelSource::Api,
                    binding: None,
                    progress: None,
                    semantic_review: false,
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
    trigger: String,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    except: String,
    #[serde(default)]
    cues: Vec<String>,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    skill_name: Option<String>,
}

/// Quick connectivity & credential verification for configured OpenAI-compatible distiller endpoint.
pub fn test_llm_connection(cfg: &LlmDistillConfig) -> Result<String> {
    if cfg.provider != ModelSource::Api {
        let check = native::request(
            cfg,
            "Reply with an object containing reply set to OK.",
            &json!({}),
            &native::object(json!({"reply":{"type":"string","enum":["OK"]}})),
            45,
        )?;
        return if check["reply"] == "OK" {
            Ok("OK".into())
        } else {
            Err(DistillError::Distill("Unexpected CLI test reply".into()))
        };
    }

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
    pub filtered: usize,
    pub omitted: usize,
    pub sent: usize,
}

const MAX_TEXT: usize = 14_000;

// A narrow postcondition, never an extractor. The model must still select
// the evidence, kind, action and scope. Do not turn a waived requirement
// into a new ban even when the quote is exact and the verifier would agree.
fn has_optional_terms(text: &str) -> bool {
    let text = text.to_ascii_lowercase().replace('’', "'");
    [
        "不必",
        "无需",
        "无须",
        "不要求",
        "可选",
        "可以不",
        "不强求",
        "可有可无",
        "有无均可",
        "有无皆可",
        "不作要求",
        "非必需",
        "不是必须",
        "非强制",
        "不限",
        "不需要",
        "不用特意",
        "optional",
        "not required",
        "not necessary",
        "not mandatory",
        "not a requirement",
        "isn't required",
        "no need to",
        "don't need",
        "do not need",
        "need not",
        "needn't",
        "don't have to",
        "do not have to",
        "doesn't have to",
        "does not have to",
    ]
    .iter()
    .any(|t| text.contains(t))
}

fn changes_optional_condition(c: &InboxCandidate) -> bool {
    fn prohibits(s: &str) -> bool {
        let s = s
            .to_ascii_lowercase()
            .replace('’', "'")
            .replace("不得不", "")
            .replace("不能不", "");
        [
            "禁止",
            "不得",
            "不许",
            "不准",
            "不允许",
            "严禁",
            "切勿",
            "一律不",
            "绝不能",
            "必须避免",
            "must not",
            "mustn't",
            "not allowed",
            "prohibited",
            "forbidden",
            "never ",
            "cannot ",
            "can't ",
        ]
        .iter()
        .any(|w| s.contains(w))
    }
    c.source_quote.as_deref().is_some_and(|quote| {
        if !has_optional_terms(quote) {
            return false;
        }
        let introduces_ban = !prohibits(quote)
            && [&c.title, &c.body, &c.guidance.trigger, &c.guidance.except]
                .iter()
                .any(|part| prohibits(part));
        // A changed assertion of fact can also reverse a waiver without an
        // explicit ban. Retain optionality or an entire, separately quoted clause.
        let exact_clause = quote
            .split(['，', '。', '；', '！', '？', ',', ';', '\n'])
            .any(|clause| {
                clause.trim().trim_end_matches('.') == c.body.trim().trim_end_matches(['。', '.'])
            });
        introduces_ban || !(has_optional_terms(&c.body) || exact_clause)
    })
}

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
    extract_messages(&[turn], "preview", scenes, cfg, None)
}

pub fn extract_via_llm(
    session: &HarvestedSession,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
) -> Result<Extraction> {
    let mut extracted = extract_messages(
        &session.turns,
        &session.harness,
        scenes,
        cfg,
        session.project.as_ref(),
    )?;
    for c in &mut extracted.candidates {
        c.guidance.session = pcontext_core::guidance::fingerprint(session.session_id.as_bytes());
    }
    Ok(extracted)
}

fn extract_messages(
    turns: &[SessionTurn],
    harness: &str,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
    project: Option<&ProjectScope>,
) -> Result<Extraction> {
    let mut result = Extraction::default();
    let mut messages = Vec::new();
    let mut bytes = 0;
    let mut at_limit = false;
    for turn in turns.iter().rev().filter(|t| t.role == "user") {
        let text = turn.text.trim();
        if text.is_empty()
            || text.starts_with("PCONTEXT_INTERNAL_DISTILL_V1")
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
    let mut input = json!({"available_scenes":catalog,"user_messages":messages});
    // Keep the lightweight API prompt focused on evidence. Small local models
    // follow it more reliably when annotation is a separate (opt-in) step.
    // Adapt the examples for non-CJK input. The model still selects all
    // evidence, fact boundaries and scenes, including for bilingual records.
    let cjk = messages.iter().any(|s| {
        s.chars()
            .any(|c| matches!(c as u32,0x3040..=0x30ff|0x3400..=0x9fff|0xac00..=0xd7af))
    });
    let mut system = include_str!("distill-prompt.txt").replace(
        "{{language_example}}",
        if cjk {
            ""
        } else {
            include_str!("distill-example-en.txt")
        },
    );
    if project.is_some() {
        system.push_str(include_str!("project-prompt.txt"));
    }
    if messages.len() > 1 && (cfg.semantic_review || project.is_some()) {
        system.push_str(include_str!("changes-prompt.txt"));
    }
    if cfg.provider != ModelSource::Api {
        input["has_project"] = json!(project.is_some());
        system.push_str(include_str!("native-fields.txt"));
        if cfg.binding.is_some() {
            system.push_str("\nOnly use scenes in available_scenes. Omit a suggestion if its appropriate scene is unavailable. Never move unrelated personal details into shared or coding scenes. 只使用提供的场景。缺少匹配场景时跳过该条，不要扩大可见范围。\n");
        }
    }
    if messages.iter().any(|m| has_optional_terms(m)) {
        system.push_str("\n可选条件容易误读。对于包含“不必”、“无需”、“可以不”、“可选”、optional 等词的稳定偏好，务必在 body 中原样保留同样的情态词。可选不是拒绝，也不是事实描述。最安全的做法是将表达该条件的完整证据原句复制到 body，包括并列的硬性条件，原话中不相关的临时请求要排除。示例：用户说‘寄件不必加急，必须能追踪。’，body 直接写‘寄件不必加急，必须能追踪。’。Preserve the original modality, including the exact word optional in English.\n");
    }
    let parsed = call_model(cfg, &system, &input, &candidate_schema())?;
    let rows = parsed["candidates"]
        .as_array()
        .filter(|rows| rows.len() <= 6)
        .ok_or_else(|| DistillError::Distill("Expected up to six candidates".into()))?;
    for row in rows {
        if let Some(candidate) = validated_candidate(row, &messages, harness, scenes, cfg, project)
        {
            if changes_optional_condition(&candidate) {
                result.filtered += 1;
                continue;
            }
            result.candidates.push(candidate);
        } else {
            result.rejected += 1;
        }
    }
    if cfg.semantic_review && !result.candidates.is_empty() {
        input["has_project"] = json!(project.is_some());
        let keep = verify_proposals(cfg, &input, &mut result.candidates, project)?;
        result.filtered += keep.iter().filter(|ok| !**ok).count();
        result.candidates = result
            .candidates
            .into_iter()
            .zip(keep)
            .filter_map(|(mut c, pass)| {
                c.guidance.reviewed = pass;
                pass.then_some(c)
            })
            .collect();
    }
    Ok(result)
}

pub(crate) fn candidate_schema() -> Value {
    let item = native::object(json!({
        "kind":{"type":"string","enum":["memory","methodology","skill"]},
        "title":{"type":"string"},"body":{"type":"string"},"evidence":{"type":"string"},
        "scenes":{"type":"array","items":{"type":"string"}},
        "priority":{"type":"string","enum":["normal","low","high"]},
        "skill_name":{"type":"string"},"trigger":{"type":"string"},"except":{"type":"string"},
        "rationale":{"type":"string"},"cues":{"type":"array","items":{"type":"string"}},
        "scope":{"type":"string","enum":["project","scene"]}
    }));
    native::object(json!({"candidates":{"type":"array","items":item}}))
}

pub(crate) fn call_model(
    cfg: &LlmDistillConfig,
    system: &str,
    input: &Value,
    schema: &Value,
) -> Result<Value> {
    if cfg.provider != ModelSource::Api {
        return native::request(cfg, system, input, schema, 100);
    }
    if let Some(job) = &cfg.progress {
        job.start(schema["properties"]["verdicts"].is_object())?;
    }
    LlmDistillConfig::validate_url(&cfg.base_url)?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = model_client(cfg, 90)?;
    let mut request = client.post(&url).json(&json!({
        "model":cfg.model,
        "temperature":0.0,
        "max_tokens":1800,
        "response_format":{"type":"json_object"},
        "messages":[
           {"role":"system","content":system},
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
    let parsed: Value = serde_json::from_str(json)
        .map_err(|_| DistillError::Distill("模型没有返回有效 JSON / Invalid model JSON".into()))?;
    Ok(parsed)
}

/// Independent, all-or-nothing mapping. A malformed or incomplete review is retryable.
/// A negative semantic verdict is a valid omission, never promoted to durable memory.
pub(crate) fn verify_proposals(
    cfg: &LlmDistillConfig,
    input: &Value,
    candidates: &mut [InboxCandidate],
    project: Option<&ProjectScope>,
) -> Result<Vec<bool>> {
    let proposals: Vec<_> = candidates.iter().enumerate().map(|(index,c)| {
        // Put later user turns next to the claim as well as preserving the full
        // source. A short quote may have been rescinded in the next message.
        let mut proposal = json!({
            "index":index, "kind":if c.skill_name.is_some(){"skill".into()}else{c.kind.to_string()},
            "title":c.title, "body":c.body, "evidence":c.source_quote, "scenes":c.scenes,
            "project_only":c.guidance.project.is_some(), "trigger":c.guidance.trigger,
            "exceptions":c.guidance.except, "rationale":c.guidance.rationale, "cues":c.guidance.cues
        });
        if let (Some(messages),Some(quote)) = (input["user_messages"].as_array(), c.source_quote.as_deref()) {
            if let Some(i) = messages.iter().rposition(|m| m.as_str().is_some_and(|s|complete_quote(s,quote))) {
                if i + 1 < messages.len() {
                    let later: Vec<_> = messages[i+1..].iter().rev().take(4)
                        .rev().filter_map(Value::as_str)
                        .map(|s|s.chars().take(240).collect::<String>()).collect();
                    proposal["later_user_messages"] = json!(later);
                }
            }
        }
        proposal
    }).collect();
    let row = native::object(json!({
        "index":{"type":"integer"},"supported":{"type":"boolean"},
        "classification":{"type":"string","enum":["temporary","withdrawn","unsupported","durable","observed"]},
        "trigger":{"type":"string"},"except":{"type":"string"},"rationale":{"type":"string"},
        "cues":{"type":"array","items":{"type":"string"}},"project_only":{"type":"boolean"}
    }));
    let schema = native::object(json!({"verdicts":{"type":"array","items":row}}));
    let body = json!({"source":input,"proposals":proposals});
    let mut system = include_str!("review-prompt.txt").to_owned();
    if proposals.len() > 1 {
        // A fixed three-row example can cause a small model to invent an
        // extra verdict for a later clarification. Match the output skeleton
        // to these proposal indexes, including for providers without schemas.
        let shape = (0..proposals.len()).map(|index|json!({"index":index,"classification":"...","supported":false,"trigger":"","except":"","rationale":"","cues":[],"project_only":false})).collect::<Vec<_>>();
        system.push_str(&format!(
            "按此结构逐条判定，每个字段都按真实证据填写。{}\n",
            json!({"verdicts":shape})
        ));
        let required: Vec<_> = (0..proposals.len()).collect();
        system.push_str(&format!("本轮只有 {} 个待审提案，verdicts 的 index 必须恰好是 {required:?}。不要为原始消息、示例或后续说明另行生成裁决。",proposals.len()));
    } else {
        system.push_str(include_str!("review-example.txt"));
    }
    let response = call_model(cfg, &system, &body, &schema)?;
    let invalid =
        || DistillError::Distill("Incomplete model review / 模型复核不完整，未保存，可重试".into());
    let verdicts = response["verdicts"]
        .as_array()
        .filter(|a| a.len() == candidates.len())
        .ok_or_else(invalid)?;
    let mut verified = vec![None; proposals.len()];
    for v in verdicts {
        let index = v["index"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        let slot = verified
            .get_mut(index)
            .filter(|s| s.is_none())
            .ok_or_else(invalid)?;
        let supported = v["supported"].as_bool().ok_or_else(invalid)?;
        let pass = match v["classification"].as_str() {
            Some("observed") => supported && candidates[index].guidance.origin == "workflow",
            Some("durable") => supported && candidates[index].guidance.origin == "user",
            Some("temporary" | "withdrawn" | "unsupported") => false,
            _ => return Err(invalid()),
        };
        *slot = Some(pass);
        // A reviewer cannot rewrite a candidate. Hints for searching can be new
        // phrasings. Any new visible condition must be copied from the source.
        let candidate = &mut candidates[index];
        if pass && candidate.guidance.origin == "user" {
            annotate(candidate, v, cfg, project);
        }
    }
    verified
        .into_iter()
        .map(|x| x.ok_or_else(invalid))
        .collect()
}

fn unassigned_project(evidence: &str) -> ProjectScope {
    ProjectScope {
        id: pcontext_core::guidance::fingerprint(format!("unresolved:{evidence}").as_bytes()),
        name: pcontext_core::guidance::UNASSIGNED.into(),
    }
}

/// Keep verbatim matches from taking a prefix or suffix of a different
/// identifier (e.g. "pnp" or "npm" within "pnpm"). Chinese phrases may
/// legitimately start or end without spaces.
pub(crate) fn complete_quote(source: &str, text: &str) -> bool {
    fn partial(a: Option<char>, b: Option<char>) -> bool {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        a.is_some_and(word) && b.is_some_and(word)
    }
    !text.is_empty()
        && source.match_indices(text).any(|(i, _)| {
            !partial(source[..i].chars().next_back(), text.chars().next())
                && !partial(
                    text.chars().next_back(),
                    source[i + text.len()..].chars().next(),
                )
        })
}

fn annotate(
    candidate: &mut InboxCandidate,
    hints: &Value,
    cfg: &LlmDistillConfig,
    project: Option<&ProjectScope>,
) {
    let source = candidate.source_quote.as_deref().unwrap_or_default();
    let mut g = candidate.guidance.clone();
    if hints["project_only"] == true && g.project.is_none() {
        // Never widen scope on the basis of a model answer.
        g.project = Some(
            project
                .cloned()
                .unwrap_or_else(|| unassigned_project(source)),
        );
        candidate.guidance.project.clone_from(&g.project);
    }
    for (key, field) in [
        ("trigger", &mut g.trigger),
        ("except", &mut g.except),
        ("rationale", &mut g.rationale),
    ] {
        if let Some(span) = hints[key].as_str().map(str::trim).filter(|s| {
            field.is_empty()
                && complete_quote(source, s)
                && s.chars().count() <= 72
                && s.trim_end_matches(['。', '.', '！', '!'])
                    != source.trim_end_matches(['。', '.', '！', '!'])
                && (key != "trigger" || !s.contains(['，', ',', '。', '；', ';', '\n']))
        }) {
            *field = span.to_owned();
        }
    }
    if g.trigger.is_empty() {
        g.except.clear();
    }
    if let Some(cues) = hints["cues"].as_array() {
        for cue in cues.iter().filter_map(Value::as_str).map(str::trim).take(6) {
            if (2..=64).contains(&cue.chars().count())
                && g.cues.len() < 6
                && !g.cues.iter().any(|s| s == cue)
            {
                g.cues.push(cue.into());
            }
        }
    }
    if g.validate().is_ok()
        && (cfg.api_key.is_empty()
            || serde_json::to_string(&g).is_ok_and(|v| !v.contains(&cfg.api_key)))
    {
        candidate.guidance = g;
    }
}

fn validated_candidate(
    row: &serde_json::Value,
    messages: &[&str],
    harness: &str,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
    project: Option<&ProjectScope>,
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
        || !messages.iter().any(|t| complete_quote(t, evidence))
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
    if !matches!(dto.scope.as_str(), "" | "project" | "scene") {
        return None;
    }
    // A connected coding client must not make a repository rule global just
    // because a pasted passage carries no working directory. Reviewers can
    // assign it or explicitly share it, even if the model suggested "scene".
    let scoped = dto.scope == "project"
        || (dto.scenes[0] == "coding" && (project.is_some() || cfg.binding.is_some()));
    let clean_span = |text: &str| {
        let span = text.trim();
        if !span.is_empty() && evidence.contains(span) && !complete_quote(evidence, span) {
            String::new()
        } else {
            span.to_owned()
        }
    };
    let guidance = Guidance {
        trigger: clean_span(&dto.trigger),
        rationale: clean_span(&dto.rationale),
        except: clean_span(&dto.except),
        cues: dto.cues,
        origin: "user".into(),
        project: if scoped {
            Some(
                project
                    .cloned()
                    .unwrap_or_else(|| unassigned_project(evidence)),
            )
        } else {
            None
        },
        ..Default::default()
    };
    if guidance.validate().is_err()
        || (!guidance.except.is_empty() && guidance.trigger.is_empty())
        || (!cfg.api_key.is_empty()
            && serde_json::to_string(&guidance)
                .ok()?
                .contains(&cfg.api_key))
    {
        return None;
    }
    Some(InboxCandidate {
        guidance,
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
        source_model: Some(cfg.label()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_identifiers_survive_multilingual_quotes_and_review_hints() {
        assert!(!complete_quote("用 pnpm test", "用 pnp"));
        assert!(!complete_quote("用 pnpm test", "npm test"));
        assert!(!complete_quote("code review_tool", "review"));
        assert!(complete_quote("pnpm test，不用 npm test", "npm test"));
        assert!(complete_quote("我在这个项目用pnpm跑测试。", "项目用pnpm"));
        assert!(complete_quote("Run tests. Check logs.", "Run tests."));
        let source = "之前说用 npm 的规定作废，现在只用 pnpm。";
        let cfg = LlmDistillConfig::cli(ModelSource::Codex, "");
        let root = tempfile::tempdir().unwrap();
        let store = pcontext_core::PContextStore::new(root.path().join("test"));
        store.init().unwrap();
        let mut candidate = validated_candidate(
            &json!({"evidence":source,"body":"只使用 pnpm。","title":"包管理器","kind":"methodology","scenes":["coding"],"trigger":"使用 pnpm"}),
            &[source], "codex", &store.list_scenes().unwrap(), &cfg, None
        ).unwrap();
        assert_eq!(candidate.guidance.trigger, "使用 pnpm");
        candidate.guidance.trigger.clear();
        annotate(
            &mut candidate,
            &json!({"trigger":"之前说用 npm 的规定作废，现在只用 pnp",
            "rationale":"现在只用 pnp","cues":["安装依赖"]}),
            &cfg,
            None,
        );
        assert!(candidate.guidance.trigger.is_empty());
        assert!(candidate.guidance.rationale.is_empty());
        assert_eq!(candidate.guidance.cues, ["安装依赖"]);
        assert_eq!(candidate.body, "只使用 pnpm。");
    }
}
