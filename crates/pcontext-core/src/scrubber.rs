use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionRecord {
    pub kind: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrubResult {
    pub scrubbed_text: String,
    pub redactions: Vec<RedactionRecord>,
}

impl ScrubResult {
    pub fn total_redactions(&self) -> usize {
        self.redactions.iter().map(|r| r.count).sum()
    }
}

struct Rule {
    kind: &'static str,
    regex: Regex,
    replacement: &'static str,
}

fn rules() -> &'static Vec<Rule> {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule {
                kind: "PRIVATE_KEY",
                regex: Regex::new(
                    r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                )
                .unwrap(),
                replacement: "<REDACTED:PRIVATE_KEY>",
            },
            Rule {
                kind: "ANTHROPIC_KEY",
                regex: Regex::new(r"(?-u:\b)sk-ant-[A-Za-z0-9_\-]{16,}(?-u:\b)").unwrap(),
                replacement: "<REDACTED:ANTHROPIC_KEY>",
            },
            Rule {
                kind: "API_KEY_SK",
                regex: Regex::new(r"(?-u:\b)sk-[A-Za-z0-9_\-]{20,}(?-u:\b)").unwrap(),
                replacement: "<REDACTED:API_KEY>",
            },
            Rule {
                kind: "GITHUB_TOKEN",
                regex: Regex::new(r"(?-u:\b)(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}(?-u:\b)").unwrap(),
                replacement: "<REDACTED:GITHUB_TOKEN>",
            },
            Rule {
                kind: "AWS_ACCESS_KEY",
                regex: Regex::new(r"(?-u:\b)AKIA[0-9A-Z]{16}(?-u:\b)").unwrap(),
                replacement: "<REDACTED:AWS_ACCESS_KEY>",
            },
            Rule {
                kind: "SLACK_TOKEN",
                regex: Regex::new(r"(?-u:\b)xox[baprs]-[A-Za-z0-9\-]{16,}(?-u:\b)").unwrap(),
                replacement: "<REDACTED:SLACK_TOKEN>",
            },
            Rule {
                kind: "BEARER_TOKEN",
                regex: Regex::new(r"(?i)(?-u:\b)Bearer\s+[A-Za-z0-9._\-]{20,}(?-u:\b)").unwrap(),
                replacement: "Bearer <REDACTED:TOKEN>",
            },
            Rule {
                kind: "SECRET_ASSIGNMENT",
                regex: Regex::new(
                    r#"(?i)(?-u:\b)(password|passwd|pwd|api_key|apikey|secret_key|access_token)\s*[:=]\s*["']?[^\s"',;]{6,}["']?"#,
                )
                .unwrap(),
                replacement: "$1=<REDACTED:SECRET>",
            },
            Rule {
                kind: "SECRET_CN",
                regex: Regex::new(r#"(密码|口令|验证码|密钥)\s*[=:：]\s*["']?[a-zA-Z0-9_@+./!#%$-]{4,}["']?"#).unwrap(),
                replacement: "$1=<REDACTED:SECRET>",
            },
            Rule {
                kind: "CN_ID_NUMBER",
                regex: Regex::new(
                    r"(?-u:\b)[1-9]\d{5}(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])\d{3}[\dXx](?-u:\b)",
                )
                .unwrap(),
                replacement: "<REDACTED:CN_ID_NUMBER>",
            },
        ]
    })
}

/// Deterministically scrub secrets, API keys, private keys, password assignments, and ID numbers
/// BEFORE any text is passed to an LLM distiller or persisted in plaintext memory.
pub fn scrub_secrets(input: &str) -> ScrubResult {
    let mut current = input.to_string();
    let mut redactions = Vec::new();

    for rule in rules() {
        let count = rule.regex.find_iter(&current).count();
        if count > 0 {
            current = rule
                .regex
                .replace_all(&current, rule.replacement)
                .into_owned();
            redactions.push(RedactionRecord {
                kind: rule.kind.to_string(),
                count,
            });
        }
    }

    ScrubResult {
        scrubbed_text: current,
        redactions,
    }
}

/// Reject likely raw secrets at plaintext write boundaries. Never echo the secret in errors.
pub fn validate_plaintext(parts: &[&str]) -> crate::Result<()> {
    if parts
        .iter()
        .any(|text| scrub_secrets(text).scrubbed_text != **text)
    {
        return Err(crate::CoreError::Conflict("Sensitive data detected. Remove credentials or use the vault. / 检测到敏感信息，请移除凭证或改用保险库。".into()));
    }
    Ok(())
}
