//! Disposable onboarding. The hub AND the adapter home point at a new private
//! directory. Never initialize or discover the caller's normal profile.
use std::{fs, path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use pcontext_adapters::AdapterRegistry;
use pcontext_core::{
    compile_for_binding, new_context_item, ContextKind, HarnessBinding, PContextStore, Priority,
    VaultAccess,
};
use pcontext_core::{CandidateStatus, InboxCandidate};
use pcontext_daemon::{
    launch::{launch_url, LocalDaemon},
    AppState,
};
use tokio::sync::Notify;

fn seed(home: &Path) -> Result<AppState> {
    let store = PContextStore::new(home.join(".pcontext"));
    store.init()?;
    for path in [
        ".codex",
        ".claude/projects/example",
        "Projects/Atlas",
        "Projects/Orchid",
    ] {
        fs::create_dir_all(home.join(path))?;
    }
    fs::write(
        home.join(".codex/AGENTS.md"),
        "# 本机偏好\n\n报告修改结果时，请附上验证命令。\n",
    )?;
    fs::write(
        home.join(".claude/CLAUDE.md"),
        "# 项目习惯\n\n提交前先检查本次变更范围。\n",
    )?;
    fs::write(home.join("Projects/Atlas/AGENTS.md"),"# Atlas · 订单系统\n\n- 所有数据库迁移都要先在测试环境验证回滚。\n- 涉及金额的测试请覆盖退款和舍入边界。\n")?;
    fs::write(
        home.join("Projects/Orchid/CLAUDE.md"),
        "# Orchid · 文档站\n\n- 示例文案请使用虚构的产品名和数据。\n",
    )?;
    fs::write(
        home.join(".claude/projects/example/notes.jsonl"),
        r#"{"role":"user","content":"以后每次发布之前都必须先验证数据库备份，记录回滚路径，并安排一名复核人。"}
{"role":"user","content":"我习惯先看一段中文总结，再看需要手工复查的项目。"}"#,
    )?;
    let mut cfg = store.load_config()?;
    cfg.workspace_roots = vec!["~/Projects".to_owned()];
    cfg.daemon_port = 0;
    cfg.distill.enabled = false;
    cfg.distill.auto_sync_interval_minutes = 0;
    cfg.distill.api_key_env.clear();
    store.save_config(&cfg)?;
    for (id, kind, scene, title, body) in [
        (
            "release-check",
            ContextKind::Methodology,
            "coding",
            "发布检查",
            "每次发布之前都必须先验证数据库备份，记录回滚路径。",
        ),
        (
            "answer-style",
            ContextKind::Memory,
            "core",
            "沟通偏好",
            "结论放在最前面，说明已验证的结果和需要复查的部分。",
        ),
        (
            "travel",
            ContextKind::Memory,
            "life-admin",
            "出行偏好",
            "优先考虑直达列车，行程之间至少预留四十分钟。",
        ),
    ] {
        let mut example = new_context_item(
            id.into(),
            kind,
            title.into(),
            vec![scene.into()],
            Priority::High,
            body.into(),
        );
        if id == "release-check" {
            example.guidance.trigger = "准备发布服务".into();
            example.guidance.cues = vec![
                "准备上线".into(),
                "上线前".into(),
                "部署到生产".into(),
                "production release".into(),
            ];
            example.guidance.except = "仅做本地演示".into();
        }
        store.create_context_item(&example)?;
    }
    store.create_skill(
        "release-review",
        "发布前核对变更、测试和回滚计划",
        &["coding".into()],
        "# 发布前检查\n\n1. 检查改动范围。\n2. 核对自动化测试。\n3. 验证回滚计划。",
    )?;
    let exe = super::current_bin_str();
    let registry = AdapterRegistry::load(&store, home.to_path_buf(), exe.clone())?;
    for id in ["codex", "claude-code"] {
        let mut binding = HarnessBinding::new(id, vec!["coding".into()], VaultAccess::Deny);
        let compiled = compile_for_binding(&store, &binding)?;
        registry.attach_and_save(&store, &mut binding, &compiled)?;
    }
    // A fixed walkthrough works without a key and never reads a real conversation.
    for (id, title, body, scene, kind) in [
        (
            "release-suggestion",
            "发布前增加复核人",
            "以后每次发布之前都必须先验证数据库备份，记录回滚路径，并安排一名复核人。",
            "coding",
            ContextKind::Methodology,
        ),
        (
            "answer-suggestion",
            "汇报格式",
            "我习惯先看一段中文总结，再看需要手工复查的项目。",
            "core",
            ContextKind::Memory,
        ),
    ] {
        store.add_inbox_candidate(&InboxCandidate {
            guidance: Default::default(),
            id: id.into(),
            kind,
            title: title.into(),
            body: body.into(),
            scenes: vec![scene.into()],
            priority: Priority::High,
            proposed_by: "demo:claude-code".into(),
            created_at: std::time::SystemTime::now().into(),
            status: CandidateStatus::Pending,
            skill_name: None,
            is_vault_hint: false,
            source_quote: Some(body.into()),
            source_model: None,
        })?;
    }
    let mut state = AppState::new(store, home.to_path_buf(), exe);
    state.demo_end = Some(Arc::new(Notify::new()));
    Ok(state)
}

/// The interactive trial uses real clients but disposable mounts. No sample
/// candidates or sessions are seeded, so every suggestion came from the model.
fn tool_trial(home: &Path) -> Result<AppState> {
    let store = PContextStore::new(home.join(".pcontext"));
    store.init()?;
    let mut cfg = store.load_config()?;
    cfg.daemon_port = 0;
    cfg.distill.enabled = false;
    cfg.distill.auto_sync_interval_minutes = 0;
    cfg.distill.api_key_env.clear();
    store.save_config(&cfg)?;
    let exe = super::current_bin_str();
    let registry = AdapterRegistry::load(&store, home.to_path_buf(), exe.clone())?;
    for id in ["codex", "claude-code", "antigravity"] {
        let mut binding = HarnessBinding::new(id, vec!["coding".into()], VaultAccess::Deny);
        let compiled = compile_for_binding(&store, &binding)?;
        registry.attach_and_save(&store, &mut binding, &compiled)?;
    }
    let mut state = AppState::new(store, home.to_path_buf(), exe);
    state.demo_end = Some(Arc::new(Notify::new()));
    state.demo_tools = true;
    Ok(state)
}

pub fn launch(no_open: bool, with_tools: bool) -> Result<()> {
    let temp = tempfile::Builder::new()
        .prefix("pcontext-demo-")
        .tempdir()?;
    let home = temp.path().canonicalize()?;
    let state = if with_tools {
        tool_trial(&home)?
    } else {
        seed(&home)?
    };
    let cancel = state.clone();
    let store = state.store.clone();
    let end = state.demo_end.clone().context("Demo session unavailable")?;
    let server = LocalDaemon::bind(state, "127.0.0.1:0".parse()?)?;
    let url = launch_url(&store)?;
    if with_tools {
        println!("工具提炼体验 · 点击发送后会调用已登录的工具，可能消耗额度。\nTool trial · sending a passage uses the selected client and may consume quota.");
    }
    println!("PContext Demo · 临时体验，退出后清理示例。Press Ctrl+C or choose End demo to stop.");
    if no_open {
        println!("One-time login URL (90 seconds): {url}");
    } else {
        super::open_in_browser(&url);
    }
    tokio::runtime::Runtime::new()?.block_on(async {
        #[cfg(unix)]
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        #[cfg(unix)]
        let mut hangup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
        let stop = async {
            #[cfg(unix)]
            {
                tokio::select! {_=terminate.recv()=>{},_=hangup.recv()=>{}}
            }
            #[cfg(not(unix))]
            std::future::pending::<()>().await
        };
        tokio::select! {
            result=server.serve()=>result?,
            result=tokio::signal::ctrl_c()=>result?,
            _=stop=>{},
            _=end.notified()=>tokio::time::sleep(Duration::from_millis(250)).await,
        }
        cancel.stop_distillation();
        Ok::<_, anyhow::Error>(())
    })?;
    temp.close()?;
    println!("Demo closed. Temporary files removed.");
    Ok(())
}
