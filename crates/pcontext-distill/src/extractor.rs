use chrono::Utc;
use pcontext_core::{slugify, CandidateStatus, ContextKind, InboxCandidate, Priority, Scene};
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::json;

use crate::error::{DistillError, Result};
use crate::harvest::HarvestedSession;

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
        if let Ok(key) = std::env::var("PCONTEXT_LLM_API_KEY") {
            if !key.trim().is_empty() {
                return Some(Self {
                    base_url: std::env::var("PCONTEXT_LLM_BASE_URL")
                        .unwrap_or_else(|_| "https://api.deepseek.com/v1".into()),
                    api_key: key,
                    model: std::env::var("PCONTEXT_LLM_MODEL")
                        .unwrap_or_else(|_| "deepseek-chat".into()),
                });
            }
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
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    skill_name: Option<String>,
}

/// Quick connectivity & credential verification for configured OpenAI-compatible distiller endpoint.
pub fn test_llm_connection(cfg: &LlmDistillConfig) -> Result<String> {
    LlmDistillConfig::validate_url(&cfg.base_url)?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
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

/// Extract typed InboxCandidates from a scrubbed session using an OpenAI-compatible LLM API.
pub fn extract_via_llm(
    session: &HarvestedSession,
    scenes: &[Scene],
    cfg: &LlmDistillConfig,
) -> Result<Vec<InboxCandidate>> {
    let scene_catalog = scenes
        .iter()
        .map(|s| format!("- {}: {} ({})", s.id, s.name, s.description))
        .collect::<Vec<_>>()
        .join("\n");

    // Keep the latest context, restore chronology, and avoid sending an empty
    // request for sessions that consist entirely of redacted messages.
    let mut recent = Vec::new();
    let mut bytes = 0;
    for turn in session.turns.iter().rev() {
        if turn.text.contains("<REDACTED:") {
            continue;
        }
        let snippet: String = turn.text.chars().take(600).collect();
        let line = format!("[{}]: {}\n", turn.role, snippet);
        if bytes + line.len() > 14_000 {
            break;
        }
        bytes += line.len();
        recent.push(line);
    }
    if recent.is_empty() {
        return Ok(vec![]);
    }
    let transcript = recent.into_iter().rev().collect::<String>();

    let system_prompt = format!(
        "You are PContext Distiller. Given a scrubbed AI coding/assistant session transcript, extract ONLY durable, high-value personal context candidates worth remembering across future sessions.\n\
         Available scenes:\n{scene_catalog}\n\n\
         Output strictly a JSON object `{{\"candidates\": [ ... ]}}` where each item has:\n\
         - kind: \"memory\" (durable personal fact/preference/project), \"methodology\" (reusable rule/principle/lesson), or \"skill\" (repeatable multi-step workflow worth turning into a SKILL.md)\n\
         - title: concise title (<= 70 chars)\n\
         - body: crisp actionable description or SKILL.md instructions (NO secrets)\n\
         - scenes: array of 1-2 scene IDs from the available scenes\n\
         - priority: \"critical\" | \"high\" | \"normal\" | \"low\"\n\
         - skill_name: optional lowercase kebab-case slug if kind == \"skill\"\n\
         If nothing is durably reusable, return `{{\"candidates\": []}}`."
    );

    LlmDistillConfig::validate_url(&cfg.base_url)?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(45))
        .build()?;
    let mut req = client.post(&url).json(&json!({
        "model": cfg.model,
        "temperature": 0.1,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": transcript }
        ]
    }));
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send()?;

    if !resp.status().is_success() {
        return Err(DistillError::Distill(format!(
            "LLM distiller returned HTTP {}",
            resp.status()
        )));
    }

    let body: serde_json::Value = resp.json()?;
    let content = body["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| DistillError::Distill("missing LLM response content".into()))?;

    let parsed: serde_json::Value = serde_json::from_str(content)?;
    let arr = parsed["candidates"]
        .as_array()
        .cloned()
        .ok_or_else(|| DistillError::Distill("Missing candidates array".into()))?;

    let had_items = !arr.is_empty();
    let mut out = Vec::new();
    for item_val in arr {
        let Ok(dto) = serde_json::from_value::<LlmCandidateDto>(item_val) else {
            continue;
        };
        if dto.title.trim().is_empty()
            || dto.body.trim().is_empty()
            || dto.title.contains("<REDACTED:")
            || dto.body.contains("<REDACTED:")
            || pcontext_core::scrubber::validate_plaintext(&[
                &dto.title,
                &dto.body,
                dto.skill_name.as_deref().unwrap_or(""),
            ])
            .is_err()
        {
            continue;
        }
        let (kind, skill_name) = match dto.kind.as_str() {
            "skill" => (
                ContextKind::Methodology,
                Some(
                    dto.skill_name
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| slugify(&dto.title)),
                ),
            ),
            "methodology" => (ContextKind::Methodology, None),
            "memory" => (ContextKind::Memory, None),
            _ => continue,
        };
        let priority = match dto.priority.as_deref() {
            Some("critical") => Priority::Critical,
            Some("high") => Priority::High,
            Some("low") => Priority::Low,
            _ => Priority::Normal,
        };
        let mut assigned_scenes: Vec<_> = dto
            .scenes
            .into_iter()
            .filter(|id| scenes.iter().any(|s| &s.id == id))
            .collect();
        if assigned_scenes.is_empty() {
            assigned_scenes = classify_scenes(&format!("{} {}", dto.title, dto.body), scenes);
        }
        out.push(InboxCandidate {
            id: make_candidate_id("dist", &dto.title),
            kind,
            title: dto.title,
            body: dto.body,
            scenes: assigned_scenes,
            priority,
            proposed_by: format!("distill:{}", session.harness),
            created_at: Utc::now(),
            status: CandidateStatus::Pending,
            skill_name,
            is_vault_hint: false,
        });
    }

    if had_items && out.is_empty() {
        return Err(DistillError::Distill(
            "No valid suggestions in response".into(),
        ));
    }
    Ok(out)
}

/// Offline deterministic heuristic extractor — works with zero external API keys,
/// extracts explicit user rules/methodologies/preferences, and emits Vault hints for scrubbed secrets.
pub fn extract_heuristic(session: &HarvestedSession, scenes: &[Scene]) -> Vec<InboxCandidate> {
    let mut out = Vec::new();

    for turn in &session.turns {
        // Prioritize user-authored directives & preferences
        if turn.role != "user" {
            continue;
        }
        let mut within_code = false;
        for raw_line in turn.text.lines() {
            let line = raw_line.trim();
            if line.starts_with("```") || line.starts_with("~~~") {
                within_code = !within_code;
                continue;
            }
            if within_code
                || line.starts_with(['“', '「', '"', '>'])
                || line.contains("<REDACTED:")
                || line.ends_with('?')
                || line.ends_with('？')
                || line.starts_with("> ")
                || line.chars().count() < 8
                || line.chars().count() > 400
            {
                continue;
            }
            let lower = line.to_ascii_lowercase();

            if is_skill_cue(line, &lower) {
                let title = summarize_title(line, 64);
                let assigned = classify_scenes(line, scenes);
                let sname = slugify(&title);
                out.push(InboxCandidate {
                    id: make_candidate_id("skill", &title),
                    kind: ContextKind::Methodology,
                    title,
                    body: format!("# Workflow\n\n{line}"),
                    scenes: assigned,
                    priority: Priority::High,
                    proposed_by: format!("distill:{}", session.harness),
                    created_at: Utc::now(),
                    status: CandidateStatus::Pending,
                    skill_name: Some(sname),
                    is_vault_hint: false,
                });
            } else if is_methodology_cue(line, &lower) {
                let title = summarize_title(line, 64);
                let assigned = classify_scenes(line, scenes);
                out.push(InboxCandidate {
                    id: make_candidate_id("dist", &title),
                    kind: ContextKind::Methodology,
                    title,
                    body: line.to_string(),
                    scenes: assigned,
                    priority: Priority::High,
                    proposed_by: format!("distill:{}", session.harness),
                    created_at: Utc::now(),
                    status: CandidateStatus::Pending,
                    skill_name: None,
                    is_vault_hint: false,
                });
            } else if is_memory_cue(line, &lower) {
                let title = summarize_title(line, 64);
                let assigned = classify_scenes(line, scenes);
                out.push(InboxCandidate {
                    id: make_candidate_id("dist", &title),
                    kind: ContextKind::Memory,
                    title,
                    body: line.to_string(),
                    scenes: assigned,
                    priority: Priority::Normal,
                    proposed_by: format!("distill:{}", session.harness),
                    created_at: Utc::now(),
                    status: CandidateStatus::Pending,
                    skill_name: None,
                    is_vault_hint: false,
                });
            }
        }
    }

    // If secrets were detected & scrubbed, emit a safe Vault Hint reminder (with NO secret values!)
    if !session.redactions.is_empty() {
        let kinds = session
            .redactions
            .iter()
            .map(|r| format!("{} (x{})", r.kind, r.count))
            .collect::<Vec<_>>()
            .join(", ");
        let title = format!("Vault hint from {} session", session.harness);
        out.push(InboxCandidate {
            id: make_candidate_id("hint", &format!("{}-{}", session.harness, session.session_id)),
            kind: ContextKind::Memory,
            title,
            body: format!(
                "Detected and scrubbed sensitive values [{kinds}] in session '{}'. Store them safely in L0 Vault (`pcontext vault add-record`) instead of pasting into prompts.",
                session.session_id
            ),
            scenes: vec!["life-admin".to_string()],
            priority: Priority::Low,
            proposed_by: format!("scrubber:{}", session.harness),
            created_at: Utc::now(),
            status: CandidateStatus::Pending,
            skill_name: None,
            is_vault_hint: true,
        });
    }

    out
}

fn is_skill_cue(line: &str, lower: &str) -> bool {
    let zh_cues = [
        "做成 skill",
        "沉淀成 skill",
        "标准流程：",
        "工作流：",
        "sop：",
    ];
    let en_cues = [
        "turn this into a skill",
        "workflow:",
        "skill:",
        "checklist:",
    ];
    zh_cues.iter().any(|c| line.contains(c)) || en_cues.iter().any(|c| lower.contains(c))
}

fn is_methodology_cue(line: &str, lower: &str) -> bool {
    if line
        .trim_start_matches(['-', '*', ' ', '请'])
        .strip_prefix("每次")
        .is_some_and(|rest| {
            ["必须", "都要", "都先", "务必", "一定要", "都需要"]
                .iter()
                .any(|cue| rest.contains(cue))
        })
    {
        return true;
    }
    let zh_cues = [
        "以后永远",
        "以后统一",
        "以后每次",
        "每次都要",
        "每次都先",
        "每次都必须",
        "以后都要",
        "请始终",
        "务必先",
        "不要再",
        "统一使用",
        "下次记得",
        "永远不要",
        "切记不要",
        "记住以后",
        "方法论",
        "原则：",
        "规则：",
    ];
    let en_cues = [
        "always use ",
        "always run ",
        "never commit ",
        "never use ",
        "remember to always",
        "from now on ",
        "methodology:",
        "rule:",
        "prefer ",
    ];
    zh_cues.iter().any(|c| line.contains(c)) || en_cues.iter().any(|c| lower.contains(c))
}

fn is_memory_cue(line: &str, lower: &str) -> bool {
    let zh_cues = [
        "我常用",
        "我平时",
        "我的偏好",
        "我的主力",
        "记住我",
        "我习惯",
    ];
    let en_cues = [
        "remember that i ",
        "my preference is",
        "i prefer ",
        "my setup is",
        "i usually use",
    ];
    zh_cues.iter().any(|c| line.contains(c)) || en_cues.iter().any(|c| lower.contains(c))
}

pub fn classify_scenes(text: &str, available_scenes: &[Scene]) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let coding_kw = [
        "rust",
        "cargo",
        "clippy",
        "git",
        "code",
        "crate",
        "api",
        "mcp",
        "sql",
        "test",
        "toml",
        "代码",
        "编译",
        "测试",
        "架构",
        "提交",
        "仓库",
        "迁移",
        "数据库",
        "回滚",
        "生产部署",
        "部署前",
        "发布前",
        "生产环境",
        "单元测试",
        "上线前",
        "接口",
        "deploy",
        "production environment",
        "pull request",
        "rollback",
    ];
    let life_kw = [
        "passport",
        "id card",
        "identity",
        "bank",
        "flight",
        "kyc",
        "account",
        "password",
        "证件",
        "身份证",
        "实名",
        "账号",
        "密码",
        "护照",
        "注册",
    ];

    let mut matched = Vec::new();
    let has_scene = |id: &str| available_scenes.iter().any(|s| s.id == id);

    if has_scene("coding")
        && coding_kw
            .iter()
            .any(|k| lower.contains(k) || text.contains(k))
    {
        matched.push("coding".to_string());
    }
    if has_scene("life-admin")
        && life_kw
            .iter()
            .any(|k| lower.contains(k) || text.contains(k))
    {
        matched.push("life-admin".to_string());
    }

    // Also match custom user-defined scene IDs directly mentioned in text
    for sc in available_scenes {
        if matches!(sc.id.as_str(), "core" | "coding" | "life-admin") {
            continue;
        }
        if lower.contains(&sc.id) || lower.contains(&sc.name.to_ascii_lowercase()) {
            matched.push(sc.id.clone());
        }
    }

    if matched.is_empty() {
        matched.push("core".to_string());
    }
    matched
}

fn make_candidate_id(prefix: &str, raw: &str) -> String {
    pcontext_core::review::candidate_id(prefix, raw)
}

fn summarize_title(line: &str, max_chars: usize) -> String {
    let cleaned: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = cleaned.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}
