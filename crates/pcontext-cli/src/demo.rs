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

fn memory_trial(home: &Path, local: Option<(&str, &str)>) -> Result<AppState> {
    use pcontext_vault::{
        moments::{Moment, MomentBody, MomentKind, MomentOrigin, PreparedPhoto},
        RecordWrite, VaultItemKind, VaultStore,
    };
    let store = PContextStore::new(home.join(".pcontext"));
    store.init()?;
    let mut cfg = store.load_config()?;
    cfg.daemon_port = 0;
    cfg.distill.enabled = false;
    cfg.distill.auto_sync_interval_minutes = 0;
    cfg.distill.api_key_env.clear();
    if let Some((name, url)) = local {
        anyhow::ensure!(
            pcontext_distill::LlmDistillConfig::validate_url(url)?,
            "This trial accepts a loopback model only"
        );
        let name = name.trim();
        anyhow::ensure!(
            !name.is_empty() && name.len() <= 180 && !name.chars().any(char::is_control),
            "Provide a short local model name"
        );
        cfg.distill.model = name.to_owned();
        cfg.distill.base_url = url.trim().trim_end_matches('/').to_owned();
        cfg.distill.provider = pcontext_core::ModelSource::Api;
        cfg.distill.keychain_id = None;
        cfg.distill.via_binding = false;
        cfg.distill.semantic_review = true;
        cfg.distill.enabled = true;
    }
    cfg.vault_auto_lock_minutes = 0;
    store.save_config(&cfg)?;
    let exe = super::current_bin_str();
    let mut state = AppState::new(store.clone(), home.to_path_buf(), exe.clone());
    let one_time = zeroize::Zeroizing::new(uuid::Uuid::new_v4().to_string());
    let vault = VaultStore::init_with_passphrase(&store, &one_time)?;
    let examples = [
        (
            MomentKind::Travel,
            "2026-10-12",
            "铁轨尽头的海",
            "镰仓",
            "阿岚",
            "沿七里滨的坡道走到路口，等了两班电车。最后留下的这张照片里，只有海和一排白帆。",
            vec!["旅行", "秋天"],
            Some(include_bytes!("../assets/album/coast.jpg").as_slice()),
        ),
        (
            MomentKind::Everyday,
            "2026-06-07",
            "雨停之前，分了一块蛋糕",
            "上海",
            "小满",
            "和小满在梧桐树下的咖啡店躲雨。我们点了两杯咖啡，一块芝士蛋糕，一直聊到雨停。",
            vec!["朋友", "咖啡"],
            Some(include_bytes!("../assets/album/cafe.jpg").as_slice()),
        ),
        (
            MomentKind::Milestone,
            "2026-04-19",
            "第一次跑完十公里",
            "杭州",
            "",
            "沿着钱塘江慢慢跑，到桥下刚好十公里。第一次没有中途停下来走。",
            vec!["跑步", "第一次"],
            None,
        ),
        (
            MomentKind::Photo,
            "2025-10-23",
            "等到雪山亮起来",
            "德钦",
            "爸爸",
            "早上六点和爸爸一起等日出，山尖先亮了一小块。我用相机拍下了那几分钟的粉色。",
            vec!["旅行", "家人"],
            Some(include_bytes!("../assets/album/mountain.jpg").as_slice()),
        ),
        (
            MomentKind::Everyday,
            "2025-03",
            "窗台上的第一片新叶",
            "上海",
            "",
            "搬家时带来的那盆绿萝，在新家的窗台上长出了第一片叶子。",
            vec!["日常"],
            None,
        ),
    ];
    for (i, (kind, date, title, place, people, story, tags, image)) in
        examples.into_iter().enumerate()
    {
        let body = MomentBody {
            kind,
            date: date.into(),
            title: title.into(),
            place: place.into(),
            people: people.into(),
            tags: tags.into_iter().map(str::to_string).collect(),
            story: story.into(),
        };
        let mut m = Moment::new(
            "life-admin".into(),
            body,
            MomentOrigin {
                source: "example".into(),
                ..Default::default()
            },
        );
        if matches!(i, 0 | 3) {
            m.policy = VaultAccess::AskEachTime;
        }
        vault.save_moment(
            m,
            image
                .map(|p| PreparedPhoto::from_bytes(p.to_vec()))
                .transpose()?
                .into_iter()
                .collect(),
        )?;
    }
    // An explicitly fictional proposal demonstrates review without simulating
    // a model call or pretending that a real client sent any information.
    let mut suggestion = Moment::new(
        "life-admin".into(),
        MomentBody {
            title: "跟外婆学包馄饨".into(),
            date: "2025-11".into(),
            place: "扬州".into(),
            people: "外婆".into(),
            story: "我在扬州跟外婆学包馄饨，第一碗全煮破了。".into(),
            ..Default::default()
        },
        MomentOrigin {
            source: "example".into(),
            quote: "2025年11月，我在扬州跟外婆学包馄饨，第一碗全煮破了。".into(),
            ..Default::default()
        },
    );
    suggestion.pending = true;
    vault.save_moment(suggestion, vec![])?;
    let life = ["life-admin".into()];
    vault.write_record(
        "example-trip",
        VaultItemKind::Preference,
        "示例 · 旅行座位",
        &life,
        VaultAccess::MetadataOnly,
        [("preference".into(), "坐火车喜欢靠窗".into())].into(),
        None,
        RecordWrite::Create,
    )?;
    vault.put_asset_bytes(
        "example-album",
        "示例 · 山间日出",
        &life,
        VaultAccess::AskEachTime,
        "example.jpg",
        include_bytes!("../assets/album/mountain.jpg"),
        Default::default(),
        None,
    )?;
    let registry = AdapterRegistry::load(&store, home.to_path_buf(), exe)?;
    for (id, policy) in [
        ("codex", VaultAccess::AskEachTime),
        ("claude-code", VaultAccess::MetadataOnly),
        ("antigravity", VaultAccess::AskEachTime),
    ] {
        let mut binding = HarnessBinding::new(id, vec!["life-admin".into()], policy);
        let compiled = compile_for_binding(&store, &binding)?;
        registry.attach_and_save(&store, &mut binding, &compiled)?;
    }
    *state.vault.lock().unwrap() = Some(vault);
    state.demo_memories = true;
    state.demo_end = Some(Arc::new(Notify::new()));
    Ok(state)
}

pub fn launch(
    no_open: bool,
    with_tools: bool,
    memories: bool,
    local: Option<(&str, &str)>,
) -> Result<()> {
    let temp = tempfile::Builder::new()
        .prefix("pcontext-demo-")
        .tempdir()?;
    let home = temp.path().canonicalize()?;
    let state = if memories {
        memory_trial(&home, local)?
    } else if with_tools {
        tool_trial(&home)?
    } else {
        seed(&home)?
    };
    let cancel = state.clone();
    let store = state.store.clone();
    let end = state.demo_end.clone().context("Demo session unavailable")?;
    let server = LocalDaemon::bind(state, "127.0.0.1:0".parse()?)?;
    let url = launch_url(&store)?;
    if local.is_some() {
        println!("个人记忆体验 · 已选择本机模型。仅在确认后发送文字。\nPersonal memories · Local model selected. Confirm each send.");
    } else if memories {
        println!("个人记忆体验 · 仅含虚构示例。确认发送文字才会调用你选择的模型，可能消耗额度。\nPersonal memories · Fictional samples. Sending text to your chosen model may use quota.");
    } else if with_tools {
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
