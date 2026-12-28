use chrono::Utc;
use pcontext_core::{slugify, CandidateStatus, ContextKind, InboxCandidate, Priority, Scene};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{DistillError, Result};
use crate::harvest::HarvestedSession;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmDistillConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl LlmDistillConfig {
    /// Resolve LLM config from `HubConfig.distill` settings first, falling back to environment variables.
    pub fn from_hub_or_env(settings: &pcontext_core::DistillSettings) -> Option<Self> {
        if settings.enabled
            && !settings.base_url.trim().is_empty()
            && !settings.model.trim().is_empty()
        {
            let api_key = if settings.api_key_env.trim().is_empty() {
                String::new() // Local keyless gateway (e.g. Ollama / Magpie loopback)
            } else {
                std::env::var(&settings.api_key_env).unwrap_or_default()
            };
            let is_local =
                settings.base_url.contains("127.0.0.1") || settings.base_url.contains("localhost");
            if is_local || !api_key.trim().is_empty() {
                return Some(Self {
                    base_url: settings.base_url.clone(),
                    api_key,
                    model: settings.model.clone(),
                });
            }
        }
        Self::from_env()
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
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = Client::builder()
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
        let body_txt = resp.text().unwrap_or_default();
        let snippet: String = body_txt.chars().take(180).collect();
        return Err(DistillError::Distill(format!("HTTP {status}: {snippet}")));
    }
    let body: serde_json::Value = resp.json()?;
    let reply = body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("OK")
        .trim()
        .to_string();
    Ok(reply)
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

    let mut transcript = String::new();
    for turn in &session.turns {
        let snippet: String = turn.text.chars().take(600).collect();
        transcript.push_str(&format!("[{}]: {}\n", turn.role, snippet));
        if transcript.len() > 14_000 {
            break;
        }
    }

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

    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let client = Client::builder()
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
    let arr = parsed["candidates"].as_array().cloned().unwrap_or_default();

    let mut out = Vec::new();
    for item_val in arr {
        let Ok(dto) = serde_json::from_value::<LlmCandidateDto>(item_val) else {
            continue;
        };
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
            _ => (ContextKind::Memory, None),
        };
        let priority = match dto.priority.as_deref() {
            Some("critical") => Priority::Critical,
            Some("high") => Priority::High,
            Some("low") => Priority::Low,
            _ => Priority::Normal,
        };
        let assigned_scenes = if dto.scenes.is_empty() {
            classify_scenes(&format!("{} {}", dto.title, dto.body), scenes)
        } else {
            dto.scenes
        };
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
        for raw_line in turn.text.lines() {
            let line = raw_line.trim();
            if line.chars().count() < 12 || line.chars().count() > 400 {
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
    let zh_cues = [
        "以后永远",
        "以后统一",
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
        "rust", "cargo", "clippy", "git", "code", "crate", "api", "mcp", "sql", "test", "toml",
        "代码", "编译", "测试", "架构", "提交", "仓库",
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
    let slug = slugify(raw);
    let mut full = format!("{prefix}-{slug}");
    if full.len() > 60 {
        full.truncate(60);
        while full.ends_with('-') {
            full.pop();
        }
    }
    full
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
