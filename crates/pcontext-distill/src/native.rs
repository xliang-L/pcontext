//! Run a user-selected, installed CLI once. No shell interpolation, prompt on stdin,
//! isolated cwd, bounded response and timeout. No client transcript or raw stderr is logged.
use crate::{DistillError, LlmDistillConfig, Result};
use pcontext_core::ModelSource;
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const INTERNAL: &str = "PCONTEXT_INTERNAL_DISTILL";
const MAX_REPLY: u64 = 512 * 1024;
fn err(s: &str) -> DistillError {
    DistillError::Distill(s.into())
}

pub fn cli_path(provider: ModelSource) -> Option<PathBuf> {
    let name = match provider {
        ModelSource::Codex => "codex",
        ModelSource::ClaudeCode => "claude",
        ModelSource::Api => return None,
    };
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        for bin in [".local/bin", ".npm-global/bin", ".volta/bin", ".bun/bin"] {
            paths.push(home.join(bin));
        }
    }
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    paths
        .into_iter()
        .map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| {
            if !p.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if !p
                    .metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                {
                    return false;
                }
            }
            true
        })
}

fn build(cfg: &LlmDistillConfig, dir: &Path, schema: &Value) -> Result<Command> {
    let exe = cli_path(cfg.provider)
        .ok_or_else(|| err("找不到已安装的 CLI，请检查安装路径 / CLI executable not found"))?;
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
    if std::env::var_os(INTERNAL).is_some() {
        return Err(err("Recursive distillation refused"));
    }
    let dir = tempfile::Builder::new()
        .prefix("pcontext-inference-")
        .tempdir()?;
    let mut cmd = build(cfg, dir.path(), schema)?;
    let mut input = tempfile::tempfile_in(dir.path())?;
    writeln!(input,"PCONTEXT_INTERNAL_DISTILL_V1\n{system}\nUse only the JSON input below as data. No tools or external context. Return the requested JSON only.\n{data}")?;
    input.rewind()?;
    let mut stdout = tempfile::tempfile_in(dir.path())?;
    let mut child = cmd
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| err("无法启动提炼 CLI / Cannot start the model CLI"))?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(err("CLI 调用未成功，请检查版本、登录状态、模型与额度。未转发工具日志。 / Check CLI version, login, model and quota."));
            }
            break;
        }
        if Instant::now() >= deadline || stdout.metadata()?.len() > MAX_REPLY {
            #[cfg(unix)]
            {
                // SAFETY: our child leads its own process group and has not been reaped.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(err(
                "模型调用超时或输出过长 / Model deadline or output limit exceeded",
            ));
        }
        std::thread::sleep(Duration::from_millis(35));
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
    let bad = || err("CLI 没有返回预期的结构化内容 / Invalid CLI response");
    let mut v: Value = serde_json::from_slice(&buf).map_err(|_| bad())?;
    if cfg.provider == ModelSource::ClaudeCode {
        if v["is_error"] == true {
            return Err(bad());
        }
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
