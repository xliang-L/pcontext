//! Run a user-selected, installed CLI once. No shell interpolation, prompt on stdin,
//! isolated cwd, bounded response and timeout. No client transcript or raw stderr is logged.
use crate::{DistillError, LlmDistillConfig, Result};
use pcontext_core::{resolve_scenes, ModelSource, PContextStore, VaultAccess, VaultScope};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

pub const INTERNAL: &str = "PCONTEXT_INTERNAL_DISTILL";
const MAX_REPLY: u64 = 512 * 1024;
fn err(s: &str) -> DistillError {
    DistillError::Distill(s.into())
}

/// Only the phase and counters cross the daemon/UI boundary. No source material,
/// provider replies or account data are copied into the progress registry.
#[derive(Default)]
pub struct Progress {
    stage: AtomicU8,
    cancelled: AtomicBool,
    current: AtomicUsize,
    total: AtomicUsize,
    completed: AtomicUsize,
    failed: AtomicUsize,
}
impl Progress {
    pub(crate) fn position(
        &self,
        current: usize,
        total: usize,
        completed: usize,
        failed: usize,
    ) -> Result<()> {
        self.check()?;
        self.stage.store(0, Ordering::Relaxed);
        self.current.store(current, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.completed.store(completed, Ordering::Relaxed);
        self.failed.store(failed, Ordering::Relaxed);
        Ok(())
    }

    pub fn counts(&self) -> Value {
        json!({"current":self.current.load(Ordering::Relaxed), "total":self.total.load(Ordering::Relaxed),
            "completed":self.completed.load(Ordering::Relaxed), "failed":self.failed.load(Ordering::Relaxed)})
    }

    pub fn phase(&self) -> &'static str {
        if self.cancelled.load(Ordering::Relaxed) {
            return "cancelled";
        }
        match self.stage.load(Ordering::Relaxed) {
            1 => "extracting",
            2 => "verifying",
            _ => "preparing",
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub(crate) fn start(&self, review: bool) -> Result<()> {
        self.stage
            .store(if review { 2 } else { 1 }, Ordering::Relaxed);
        self.check()
    }
    pub fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(err(
                "已停止本次提炼，已完成的会话保留 / Stopped. Completed sessions are retained.",
            ));
        }
        Ok(())
    }
}

/// Snapshot of the route selected in the console. No client configuration or
/// credentials are copied into it. A detach or rebind invalidates in-flight work.
#[derive(Clone)]
pub struct Mount {
    store: PContextStore,
    provider: ModelSource,
    profile: String,
    projected: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) scenes: Vec<String>,
    // Only set for an owner-initiated recap of stored memories. An inherited
    // working scene does not grant access to its private records.
    required_private_scenes: Vec<String>,
}

impl Mount {
    pub fn load(store: &PContextStore, provider: ModelSource) -> Result<Self> {
        if provider == ModelSource::Api {
            return Err(err("请选择支持提炼的工具 / Select a supported tool"));
        }
        let invalid =
            || err("挂载已断开或不可用，请重新接入 / Tool disconnected. Reconnect it first.");
        let binding = store.get_binding(provider.id()).map_err(|_| invalid())?;
        if !binding.enabled || binding.harness != provider.id() || binding.scenes.is_empty() {
            return Err(invalid());
        }
        let scenes = resolve_scenes(store, &binding.scenes)?;
        Ok(Self {
            store: store.clone(),
            provider,
            profile: binding.profile,
            projected: binding.last_projected_at,
            scenes,
            required_private_scenes: vec![],
        })
    }

    pub fn require_private_scenes(&mut self, scenes: Vec<String>) -> Result<()> {
        self.required_private_scenes = scenes;
        self.check_current()
    }

    pub fn projected_at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        self.projected
    }

    pub fn check_current(&self) -> Result<()> {
        self.check(self.provider)
    }

    pub fn check(&self, provider: ModelSource) -> Result<()> {
        let current = Self::load(&self.store, provider)?;
        if self.provider != provider
            || self.profile != current.profile
            || self.projected != current.projected
            || self.scenes != current.scenes
        {
            return Err(err(
                "工具挂载已变更，请重新确认 / Connection changed. Review and try again.",
            ));
        }
        if !self.required_private_scenes.is_empty() {
            let binding = self.store.get_binding(provider.id())?;
            let scope = VaultScope::load(&self.store, &binding)?;
            if self
                .required_private_scenes
                .iter()
                .any(|scene| scope.access(scene) != VaultAccess::AskEachTime)
            {
                return Err(err("请为此工具和所选记忆的每个场景开启逐次申请，或改选已授权的工具 / Allow requests for this tool and every selected scene, or choose an authorized tool."));
            }
        }
        Ok(())
    }
}

fn executable(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

// T3 installs its headless Antigravity CLI outside PATH. Honor only the active
// installation for this platform. Never treat a GUI launcher or Apache Ant as agy.
fn t3_antigravity(home: &Path) -> Option<PathBuf> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "win32",
        _ => return None,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => return None,
    };
    let folder = home
        .join(".t3/tools/antigravity-acp")
        .join(format!("{os}-{arch}"));
    let manifest = folder.join("active.json");
    if !manifest.is_file() || manifest.is_symlink() || manifest.metadata().ok()?.len() > 4096 {
        return None;
    }
    let active: Value = serde_json::from_slice(&fs::read(manifest).ok()?).ok()?;
    let release = active["releaseId"].as_str()?;
    if release.len() != 64 || !release.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let exe = folder
        .join("versions")
        .join(release)
        .join(format!("antigravity{}", std::env::consts::EXE_SUFFIX));
    (executable(&exe)
        && !exe.is_symlink()
        && exe
            .canonicalize()
            .ok()?
            .starts_with(folder.canonicalize().ok()?))
    .then_some(exe)
}

pub fn cli_path(provider: ModelSource) -> Option<PathBuf> {
    let name = match provider {
        ModelSource::Codex => "codex",
        ModelSource::ClaudeCode => "claude",
        ModelSource::Antigravity => "agy",
        ModelSource::Api => return None,
    };
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    if let Some(home) = &home {
        for bin in [".local/bin", ".npm-global/bin", ".volta/bin", ".bun/bin"] {
            paths.push(home.join(bin));
        }
    }
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    paths
        .into_iter()
        .map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| executable(p))
        .or_else(|| match provider {
            ModelSource::Antigravity => t3_antigravity(&home?),
            _ => None,
        })
}

fn build(cfg: &LlmDistillConfig, dir: &Path, schema: &Value, seconds: u64) -> Result<Command> {
    let exe = cli_path(cfg.provider)
        .ok_or_else(|| err(match cfg.provider {
            ModelSource::Antigravity => "找不到 agy。请安装 Antigravity CLI 并登录 / Install and sign in to Antigravity CLI.",
            ModelSource::Codex => "找不到 codex。请安装 Codex CLI 并登录 / Install and sign in to Codex CLI.",
            _ => "找不到 claude。请安装 Claude Code 并登录 / Install and sign in to Claude Code.",
        }))?;
    if cfg.model.starts_with('-')
        || cfg.model.len() > 160
        || cfg.model.chars().any(char::is_control)
    {
        return Err(err("Invalid CLI model identifier"));
    }
    let mut cmd = Command::new(exe);
    let schema = serde_json::to_string(schema)?;
    match cfg.provider {
        ModelSource::Codex => {
            fs::write(dir.join("shape.json"), schema)?;
            cmd.args([
                "exec",
                "--ephemeral",
                "--skip-git-repo-check",
                "--ignore-rules",
                "--ignore-user-config",
                "--sandbox",
                "read-only",
                "--web-search",
                "disabled",
                "--no-read-memories",
                "--no-subagents",
                "--disable",
                "hooks",
                "--disable",
                "shell_tool",
                "--disable",
                "goals",
                "--output-schema",
                "shape.json",
                "--output-last-message",
                "answer.json",
                "--color",
                "never",
            ]);
        }
        ModelSource::ClaudeCode => {
            cmd.args([
                "-p",
                "--no-session-persistence",
                "--safe-mode",
                "--disable-slash-commands",
                "--tools",
                "",
                "--strict-mcp-config",
                "--output-format",
                "json",
                "--json-schema",
                &schema,
            ]);
        }
        ModelSource::Antigravity => {
            // One input event then EOF. Explicitly deny file, network, command
            // and MCP tool use. Do not reuse a shared server or conversation.
            let settings = json!({"permissions":{"deny":[
                "read_file(*)","write_file(*)","command(*)","read_url(*)","mcp(*)"
            ]}});
            cmd.args([
                "--no-server",
                "--disable-slash-commands",
                "--sandbox",
                "--settings",
                &settings.to_string(),
                "--print-timeout",
                &format!("{seconds}s"),
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--json-schema",
                &schema,
            ]);
        }
        ModelSource::Api => return Err(err("Invalid native provider")),
    }
    if !cfg.model.is_empty() {
        cmd.arg("--model").arg(&cfg.model);
    }
    if cfg.provider == ModelSource::Codex {
        cmd.arg("-");
    }
    cmd.current_dir(dir)
        .env("PWD", dir)
        .env(INTERNAL, "1")
        .env("NO_COLOR", "1")
        .env_remove("PCONTEXT_VAULT_PASSPHRASE")
        .env_remove("PCONTEXT_BACKUP_PASSPHRASE")
        .env_remove("PCONTEXT_LLM_API_KEY")
        .env_remove("PCONTEXT_DAEMON_URL")
        .env_remove("PCONTEXT_LLM_BASE_URL")
        .env_remove("PCONTEXT_LLM_MODEL")
        .env_remove("PCONTEXT_HOME")
        .env_remove("CLAUDECODE")
        .env_remove("CODEX_THREAD_ID");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    Ok(cmd)
}

pub fn request(
    cfg: &LlmDistillConfig,
    system: &str,
    data: &Value,
    schema: &Value,
    seconds: u64,
) -> Result<Value> {
    if let Some(job) = &cfg.progress {
        job.start(schema["properties"]["verdicts"].is_object())?;
    }
    if std::env::var_os(INTERNAL).is_some() {
        return Err(err("Recursive distillation refused"));
    }
    let dir = tempfile::Builder::new()
        .prefix("pcontext-inference-")
        .tempdir()?;
    if let Some(binding) = &cfg.binding {
        binding.check(cfg.provider)?;
    }
    let mut cmd = build(cfg, dir.path(), schema, seconds)?;
    let mut input = tempfile::tempfile_in(dir.path())?;
    let prompt=format!("PCONTEXT_INTERNAL_DISTILL_V1\n{system}\nUse only the JSON input below as data. No tools or external context. Return the requested JSON only.\n{data}");
    if cfg.provider == ModelSource::Antigravity {
        serde_json::to_writer(
            &mut input,
            &json!({"event":"user","message":{"content":prompt}}),
        )?;
        writeln!(input)?;
    } else {
        writeln!(input, "{prompt}")?;
    }
    input.rewind()?;
    let mut stdout = tempfile::tempfile_in(dir.path())?;
    let mut child = cmd
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| err("无法启动提炼 CLI / Cannot start the model CLI"))?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut checked = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let permission = if checked.elapsed() >= Duration::from_millis(450) {
            checked = Instant::now();
            cfg.binding
                .as_ref()
                .map(|b| b.check(cfg.provider))
                .transpose()
        } else {
            Ok(None)
        };
        let limit = Instant::now() >= deadline
            || stdout.metadata()?.len() > MAX_REPLY
            || (cfg.provider == ModelSource::Codex
                && dir
                    .path()
                    .join("answer.json")
                    .metadata()
                    .is_ok_and(|m| m.len() > MAX_REPLY));
        let active = cfg.progress.as_ref().map(|p| p.check()).transpose();
        if limit || permission.is_err() || active.is_err() {
            #[cfg(unix)]
            {
                // SAFETY: our child leads its own process group and has not been reaped.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            active?;
            permission?;
            return Err(err(
                "模型调用超时或输出过长 / Model deadline or output limit exceeded",
            ));
        }
        std::thread::sleep(Duration::from_millis(35));
    };
    if let Some(binding) = &cfg.binding {
        binding.check(cfg.provider)?;
    }
    if let Some(job) = &cfg.progress {
        job.check()?;
    }
    if stdout.metadata()?.len() > MAX_REPLY {
        return Err(err("CLI response too large"));
    }
    if !status.success() && cfg.provider == ModelSource::Codex {
        return Err(provider_error(cfg.provider, None));
    }
    let mut buf = Vec::new();
    if cfg.provider == ModelSource::Codex {
        let path = dir.path().join("answer.json");
        if path.is_symlink() || !path.is_file() {
            return Err(err("Codex 未返回结果 / No final Codex response"));
        }
        fs::File::open(path)?
            .take(MAX_REPLY + 1)
            .read_to_end(&mut buf)?;
    } else {
        stdout.rewind()?;
        stdout.take(MAX_REPLY + 1).read_to_end(&mut buf)?;
    }
    if buf.len() as u64 > MAX_REPLY {
        return Err(err("CLI response too large"));
    }
    decode(cfg.provider, &buf, status.success())
}

// Classify a small set of errors without returning raw output, a transcript,
// provider diagnostics, account details or token values to the UI.
fn provider_error(provider: ModelSource, envelope: Option<&Value>) -> DistillError {
    let info = envelope.and_then(|v| v["api_error_status"].as_u64());
    let message = match info {
        Some(401) => "请重新登录该工具 / Sign in again.",
        Some(403) if envelope.is_some_and(|v| {
            ["api_error_code","api_error_type","result"].iter()
                .filter_map(|k|v[*k].as_str()).any(|s|s.to_ascii_lowercase().contains("billing"))
        }) => "服务端拒绝请求（403），请检查账户计费与可用额度 / Provider billing or quota restriction (403).",
        Some(403) => "账户无权调用该模型（403）/ Model access denied (403).",
        Some(429) => "已达到调用或额度限制，请稍后重试（429）/ Usage limit reached (429).",
        _ => "调用未成功，请检查版本、登录状态、模型与额度 / Check CLI version, login, model and quota.",
    };
    err(&format!("{} · {message}", provider.name()))
}

fn decode(provider: ModelSource, buf: &[u8], success: bool) -> Result<Value> {
    let bad = || err("CLI 没有返回预期的结构化内容 / Invalid CLI response");
    if provider == ModelSource::Antigravity {
        let mut result = None;
        for line in buf
            .split(|b| *b == b'\n')
            .filter(|l| !l.iter().all(u8::is_ascii_whitespace))
        {
            let mut event: Value = serde_json::from_slice(line).map_err(|_| bad())?;
            match event["event"].as_str() {
                Some("error") => return Err(provider_error(provider, None)),
                Some("result") if result.is_none() => {
                    let row = &mut event["result"];
                    if !success
                        || !row["status"]
                            .as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case("success"))
                    {
                        return Err(provider_error(provider, None));
                    }
                    result = Some(row["structured_output"].take());
                }
                Some("result") | None => return Err(bad()),
                _ => {}
            }
        }
        if !success {
            return Err(provider_error(provider, None));
        }
        return result.filter(Value::is_object).ok_or_else(bad);
    }
    let mut v: Value = serde_json::from_slice(buf).map_err(|_| {
        if success {
            bad()
        } else {
            provider_error(provider, None)
        }
    })?;
    if !success || v["is_error"] == true {
        return Err(provider_error(provider, Some(&v)));
    }
    if provider == ModelSource::ClaudeCode {
        if v["structured_output"].is_object() {
            v = v["structured_output"].take();
        } else if let Some(s) = v["result"].as_str() {
            v = serde_json::from_str(s).map_err(|_| bad())?;
        } else {
            return Err(bad());
        }
    }
    if !v.is_object() {
        return Err(bad());
    }
    Ok(v)
}

pub fn object(props: Value) -> Value {
    let keys: Vec<_> = props
        .as_object()
        .expect("fixed schema properties")
        .keys()
        .collect();
    json!({"type":"object","additionalProperties":false,"properties":props,"required":keys})
}
