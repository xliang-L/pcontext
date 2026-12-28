mod agent_files_view;
mod api;
mod i18n;

use std::collections::{BTreeMap, HashMap};

use agent_files_view::AgentFilesView;
use api::*;
use gloo_net::http::Request;
use i18n::Lang;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{EventSource, FileReader, HtmlInputElement, MessageEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    AgentFiles,
    Inbox,
    Context,
    Skills,
    Scenes,
    Vault,
    Settings,
}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (lang, set_lang) = signal(Lang::Zh);
    let (active_tab, set_active_tab) = signal(Tab::Overview);
    let (toast, set_toast) = signal(Option::<String>::None);
    let (sse_connected, set_sse_connected) = signal(false);

    // Core hub state
    let (home_path, set_home_path) = signal(String::new());
    let (counts, set_counts) = signal(OverviewCounts::default());
    let (vault_initialized, set_vault_initialized) = signal(false);
    let (vault_unlocked, set_vault_unlocked) = signal(false);

    let (harnesses, set_harnesses) = signal(Vec::<HarnessDto>::new());
    let (bindings, set_bindings) = signal(Vec::<BindingDto>::new());
    let (approvals, set_approvals) = signal(Vec::<PendingApprovalDto>::new());
    let (inbox, set_inbox) = signal(Vec::<InboxCandidateDto>::new());
    let (scenes, set_scenes) = signal(Vec::<SceneDto>::new());
    let (items, set_items) = signal(Vec::<ContextItemDto>::new());
    let (skills, set_skills) = signal(Vec::<SkillMetaDto>::new());
    let (ext_skills, set_ext_skills) = signal(Vec::<DiscoveredExternalSkillDto>::new());
    let (adopt_scene, set_adopt_scene) = signal("coding".to_string());
    let (binding_budgets, set_binding_budgets) = signal(HashMap::<String, TokenBudgetDto>::new());
    let (route_harness, set_route_harness) = signal("claude-code".to_string());
    let (route_query, set_route_query) = signal(String::new());
    let (route_result, set_route_result) = signal(Option::<RouteCheckResultDto>::None);
    let (vault_items, set_vault_items) = signal(Vec::<VaultItemMetaDto>::new());
    let (audit_events, set_audit_events) = signal(Vec::<AuditEventDto>::new());

    // Per-harness draft mount selections: harness_id -> (scenes, vault_policy)
    let (harness_drafts, set_harness_drafts) =
        signal(HashMap::<String, (Vec<String>, String)>::new());

    // Modals: Compiled Context Preview / Add Custom Harness / Skill Body / Vault Reveal
    let (preview_modal, set_preview_modal) = signal(Option::<CompiledPreviewDto>::None);
    let (show_adapter_modal, set_show_adapter_modal) = signal(false);
    let (skill_modal, set_skill_modal) = signal(Option::<(String, String)>::None);
    let (vault_reveal_modal, set_vault_reveal_modal) = signal(Option::<VaultRevealDto>::None);
    let (revealed_keys, set_revealed_keys) = signal(Vec::<String>::new());

    // Settings state
    let (distill_cfg, set_distill_cfg) = signal(DistillSettingsDto::default());
    let (env_key_present, set_env_key_present) = signal(false);

    let refresh_all = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/overview").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(h) = v["home"].as_str() {
                        set_home_path.set(h.to_string());
                    }
                    if let Ok(c) = serde_json::from_value::<OverviewCounts>(v["counts"].clone()) {
                        set_counts.set(c);
                    }
                    set_vault_initialized.set(v["vault"]["initialized"].as_bool().unwrap_or(false));
                    set_vault_unlocked.set(v["vault"]["unlocked"].as_bool().unwrap_or(false));
                    if let Ok(hs) =
                        serde_json::from_value::<Vec<HarnessDto>>(v["harnesses"].clone())
                    {
                        set_harnesses.set(hs);
                    }
                    if let Ok(bs) = serde_json::from_value::<Vec<BindingDto>>(v["bindings"].clone())
                    {
                        set_harness_drafts.update(|map| {
                            for b in &bs {
                                map.entry(b.harness.clone())
                                    .or_insert_with(|| (b.scenes.clone(), b.vault.policy.clone()));
                            }
                        });
                        set_bindings.set(bs);
                    }
                    if let Ok(budgets) = serde_json::from_value::<HashMap<String, TokenBudgetDto>>(
                        v["binding_budgets"].clone(),
                    ) {
                        set_binding_budgets.set(budgets);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/approvals/pending").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(p) =
                        serde_json::from_value::<Vec<PendingApprovalDto>>(v["pending"].clone())
                    {
                        set_approvals.set(p);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/inbox").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(c) =
                        serde_json::from_value::<Vec<InboxCandidateDto>>(v["candidates"].clone())
                    {
                        set_inbox.set(c);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/scenes").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(s) = serde_json::from_value::<Vec<SceneDto>>(v["scenes"].clone()) {
                        set_scenes.set(s);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/items").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(it) =
                        serde_json::from_value::<Vec<ContextItemDto>>(v["items"].clone())
                    {
                        set_items.set(it);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/skills").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(sk) = serde_json::from_value::<Vec<SkillMetaDto>>(v["skills"].clone())
                    {
                        set_skills.set(sk);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/skills/discover").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(es) = serde_json::from_value::<Vec<DiscoveredExternalSkillDto>>(
                        v["skills"].clone(),
                    ) {
                        set_ext_skills.set(es);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/vault/items").send().await {
                if resp.ok() {
                    if let Ok(v) = resp.json::<Value>().await {
                        if let Ok(vi) =
                            serde_json::from_value::<Vec<VaultItemMetaDto>>(v["items"].clone())
                        {
                            set_vault_items.set(vi);
                        }
                    }
                } else {
                    set_vault_items.set(Vec::new());
                }
            }
            if let Ok(resp) = Request::get("/api/audit").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(ev) =
                        serde_json::from_value::<Vec<AuditEventDto>>(v["events"].clone())
                    {
                        set_audit_events.set(ev);
                    }
                }
            }
            if let Ok(resp) = Request::get("/api/settings").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(ds) =
                        serde_json::from_value::<DistillSettingsDto>(v["config"]["distill"].clone())
                    {
                        set_distill_cfg.set(ds);
                    }
                    set_env_key_present.set(v["env_key_present"].as_bool().unwrap_or(false));
                }
            }
        });
    };

    // Initial load + live SSE event stream
    Effect::new(move |_| {
        refresh_all();
        if let Ok(es) = EventSource::new("/api/events") {
            let on_open = Closure::<dyn FnMut()>::new(move || {
                set_sse_connected.set(true);
            });
            es.set_onopen(Some(on_open.as_ref().unchecked_ref()));
            on_open.forget();

            let on_err = Closure::<dyn FnMut()>::new(move || {
                set_sse_connected.set(false);
            });
            es.set_onerror(Some(on_err.as_ref().unchecked_ref()));
            on_err.forget();

            let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |_ev: MessageEvent| {
                set_sse_connected.set(true);
                refresh_all();
            });
            let _ =
                es.add_event_listener_with_callback("pcontext", on_msg.as_ref().unchecked_ref());
            on_msg.forget();
            std::mem::forget(es);
        }
    });

    // Search state in Context tab
    let (search_query, set_search_query) = signal(String::new());
    let (search_hits, set_search_hits) = signal(Option::<Vec<SearchHitDto>>::None);
    let (filter_scene, set_filter_scene) = signal(String::new());

    // Context item add form
    let (item_kind, set_item_kind) = signal("methodology".to_string());
    let (item_priority, set_item_priority) = signal("high".to_string());
    let (item_title, set_item_title) = signal(String::new());
    let (item_scenes, set_item_scenes) = signal(vec!["coding".to_string()]);
    let (item_body, set_item_body) = signal(String::new());

    // Skill add form
    let (sk_name, set_sk_name) = signal(String::new());
    let (sk_desc, set_sk_desc) = signal(String::new());
    let (sk_scenes, set_sk_scenes) = signal(vec!["coding".to_string()]);
    let (sk_body, set_sk_body) = signal(String::new());

    // Scene add form
    let (sc_id, set_sc_id) = signal(String::new());
    let (sc_name, set_sc_name) = signal(String::new());
    let (sc_desc, set_sc_desc) = signal(String::new());
    let (sc_inherits, set_sc_inherits) = signal("core".to_string());
    let (sc_budget, set_sc_budget) = signal("1800".to_string());

    // Custom adapter modal form
    let (ad_id, set_ad_id) = signal(String::new());
    let (ad_name, set_ad_name) = signal(String::new());
    let (ad_detect, set_ad_detect) = signal(String::new());
    let (ad_instr, set_ad_instr) = signal(String::new());
    let (ad_skills, set_ad_skills) = signal(String::new());
    let (ad_mcp, set_ad_mcp) = signal(String::new());
    let (ad_fmt, set_ad_fmt) = signal("json".to_string());
    let (ad_key, set_ad_key) = signal("mcpServers.pcontext".to_string());

    // Vault auth & multi-field record form
    let (vault_pass, set_vault_pass) = signal(String::new());
    let (rec_id, set_rec_id) = signal(String::new());
    let (rec_kind, set_rec_kind) = signal("identity".to_string());
    let (rec_label, set_rec_label) = signal(String::new());
    let (rec_scenes, set_rec_scenes) = signal("life-admin".to_string());
    let (rec_notes, set_rec_notes) = signal(String::new());
    let (rec_rows, set_rec_rows) = signal(vec![
        ("full_name".to_string(), String::new()),
        ("phone".to_string(), String::new()),
    ]);

    // Vault asset upload state
    let (asset_id, set_asset_id) = signal(String::new());
    let (asset_label, set_asset_label) = signal(String::new());
    let (asset_scenes, set_asset_scenes) = signal("life-admin".to_string());
    let (asset_filename, set_asset_filename) = signal(String::new());
    let (asset_b64, set_asset_b64) = signal(String::new());

    // Inbox inline edit overrides: candidate_id -> (title, body, scenes_csv, skill_slug)
    let (inbox_edits, set_inbox_edits) =
        signal(HashMap::<String, (String, String, String, String)>::new());

    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    view! {
        <div class="app-shell">
            <aside class="sidebar">
                <div class="brand">
                    <div class="brand-top">
                        <h1>
                            <span class="brand-mark">"P"</span>
                            "PContext"
                        </h1>
                        <button
                            class="lang-toggle"
                            on:click=move |_| set_lang.update(|l| {
                                *l = if *l == Lang::Zh { Lang::En } else { Lang::Zh };
                            })
                        >
                            {move || if lang.get() == Lang::Zh { "EN" } else { "中文" }}
                        </button>
                    </div>
                    <div class="sub">{move || t("跨 Harness 个人上下文中枢", "Cross-Harness Personal Context Hub")}</div>
                </div>

                <div class="nav-section">{move || t("核心工作台", "Workspace")}</div>

                <button
                    class=move || if active_tab.get() == Tab::Overview { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Overview)
                >
                    <span>{move || t("概览与 Harness", "Overview & Harnesses")}</span>
                    <span class="pill accent">{move || counts.get().bindings}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::AgentFiles { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::AgentFiles)
                >
                    <span>{move || t("指令文件中心", "Agent Files")}</span>
                    <span class="pill ok">"MD"</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Inbox { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Inbox)
                >
                    <span>{move || t("提炼收件箱", "Review Inbox")}</span>
                    <span class="pill warn">{move || counts.get().pending_inbox}</span>
                </button>

                <div class="nav-section">{move || t("个人资产", "Context Assets")}</div>

                <button
                    class=move || if active_tab.get() == Tab::Context { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Context)
                >
                    <span>{move || t("记忆与方法论", "Memories & Rules")}</span>
                    <span class="pill">{move || counts.get().memories + counts.get().methodologies}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Skills { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Skills)
                >
                    <span>{move || t("Skills 技能库", "Skills Studio")}</span>
                    <span class="pill">{move || counts.get().skills}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Scenes { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Scenes)
                >
                    <span>{move || t("场景隔离", "Scenes")}</span>
                    <span class="pill">{move || counts.get().scenes}</span>
                </button>

                <div class="nav-section">{move || t("安全与治理", "Security & Control")}</div>

                <button
                    class=move || if active_tab.get() == Tab::Vault { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Vault)
                >
                    <span>{move || t("L0 加密保险库", "L0 Encrypted Vault")}</span>
                    <span class=move || if vault_unlocked.get() { "pill ok" } else { "pill danger" }>
                        {move || if vault_unlocked.get() { t("已解锁", "Open") } else { t("已锁定", "Locked") }}
                    </span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Settings { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Settings)
                >
                    <span>{move || t("审计与设置", "Audit & Settings")}</span>
                    <span class="pill">{move || audit_events.get().len()}</span>
                </button>

                <div class="sidebar-footer">
                    <div class="live-indicator">
                        <span class=move || if sse_connected.get() { "dot" } else { "dot offline" }></span>
                        <span>
                            {move || if sse_connected.get() {
                                t("守护进程实时连接", "Daemon Live (SSE)")
                            } else {
                                t("重连中...", "Reconnecting...")
                            }}
                        </span>
                    </div>
                    <div class="muted mono" style="word-break:break-all; font-size:11px;">
                        {move || home_path.get()}
                    </div>
                </div>
            </aside>

            <main class="main">
                // Persistent Live JIT Vault Approval Banner
                <For
                    each=move || approvals.get()
                    key=|a| a.request_id.clone()
                    children=move |ap| {
                        let req_id_ok = ap.request_id.clone();
                        let req_id_deny = ap.request_id.clone();
                        view! {
                            <div class="approval-banner">
                                <h3>{move || t("实时敏感资产授权请求（JIT Approval）", "Just-in-Time Vault Approval Required")}</h3>
                                <div style="margin-bottom:6px;">
                                    <strong>{ap.harness.clone()}</strong>
                                    " ("<span class="mono">{ap.scene.clone()}</span>") → "
                                    <strong>{ap.item_label.clone()}</strong>
                                    " ("<span class="mono">{ap.item_id.clone()}</span>")"
                                </div>
                                <div class="muted" style="margin-bottom:11px;">
                                    {move || t("用途：", "Reason: ")} {ap.reason.clone()}
                                    " · " {move || t("申请字段：", "Fields: ")}
                                    {if ap.fields.is_empty() { "-".to_string() } else { ap.fields.join(", ") }}
                                    {if ap.include_blob { " · + 临时证件图（60秒后自动覆零销毁）" } else { "" }}
                                </div>
                                <div class="row-start">
                                    <button class="btn ok" on:click=move |_| {
                                        let id = req_id_ok.clone();
                                        spawn_local(async move {
                                            let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                .json(&json!({"approved": true, "ttl_seconds": 60}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            set_toast.set(Some("已批准本次访问（60s 限时租约）".into()));
                                            refresh_all();
                                        });
                                    }>{move || t("仅允许本次 (60s)", "Allow Once (60s)")}</button>
                                    <button class="btn danger" on:click=move |_| {
                                        let id = req_id_deny.clone();
                                        spawn_local(async move {
                                            let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                .json(&json!({"approved": false}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            set_toast.set(Some("已拒绝此次敏感数据访问请求".into()));
                                            refresh_all();
                                        });
                                    }>{move || t("拒绝", "Deny")}</button>
                                </div>
                            </div>
                        }
                    }
                />

                <Show when=move || toast.get().is_some()>
                    <div class="toast row">
                        <span>{move || toast.get().unwrap_or_default()}</span>
                        <button class="btn secondary sm" on:click=move |_| set_toast.set(None)>"×"</button>
                    </div>
                </Show>

                // ==========================================================
                // TAB 1: Overview & Per-Harness Scene Mounting
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Overview>
                    <div class="section-header">
                        <h2>{move || t("概览与 Harness 场景挂载", "Overview & Harness Bindings")}</h2>
                        <div class="row-start">
                            <button class="btn" on:click=move |_| set_show_adapter_modal.set(true)>
                                {move || t("+ 接入新 Harness", "+ Add New Harness")}
                            </button>
                            <button class="btn secondary" on:click=move |_| {
                                spawn_local(async move {
                                    let _ = Request::post("/api/approvals/simulate").json(&EmptyJson {}).unwrap().send().await;
                                });
                            }>{move || t("测试 JIT 授权弹窗", "Test JIT Popup")}</button>
                            <button class="btn secondary" on:click=move |_| refresh_all()>
                                {move || t("刷新", "Refresh")}
                            </button>
                        </div>
                    </div>

                    <div class="stats-grid">
                        <div class="stat-card"><div class="label">{move || t("已挂载 Harness", "Bound Harnesses")}</div><div class="value">{move || counts.get().bindings}</div></div>
                        <div class="stat-card"><div class="label">{move || t("场景", "Scenes")}</div><div class="value">{move || counts.get().scenes}</div></div>
                        <div class="stat-card"><div class="label">{move || t("方法论规则", "Methodologies")}</div><div class="value">{move || counts.get().methodologies}</div></div>
                        <div class="stat-card"><div class="label">{move || t("长期记忆", "Memories")}</div><div class="value">{move || counts.get().memories}</div></div>
                        <div class="stat-card"><div class="label">{move || t("Skills", "Skills")}</div><div class="value">{move || counts.get().skills}</div></div>
                        <div class="stat-card"><div class="label">{move || t("待审提炼", "Pending Inbox")}</div><div class="value">{move || counts.get().pending_inbox}</div></div>
                        <div class="stat-card"><div class="label">{move || t("加密保险库", "Vault Items")}</div><div class="value">{move || counts.get().vault_items}</div></div>
                    </div>

                    <div class="harness-grid">
                        <For
                            each=move || harnesses.get()
                            key=|h| h.id.clone()
                            children=move |h| {
                                let hid = h.id.clone();
                                let hid_chip = hid.clone();
                                let hid_vault = hid.clone();
                                let hid_preview = hid.clone();
                                let hid_attach = hid.clone();
                                let hid_detach = hid.clone();
                                let hid_bound_cls = hid.clone();
                                let hid_bound_lbl = hid.clone();
                                let hid_del = hid.clone();
                                let is_custom = h.source == "declarative";

                                let get_draft = move |id: &str| -> (Vec<String>, String) {
                                    harness_drafts
                                        .get()
                                        .get(id)
                                        .cloned()
                                        .unwrap_or_else(|| (vec!["core".into(), "coding".into()], "deny".into()))
                                };

                                view! {
                                    <div class=move || {
                                        if bindings.get().iter().any(|b| b.harness == hid_bound_cls) {
                                            "harness-card attached"
                                        } else {
                                            "harness-card"
                                        }
                                    }>
                                        <div class="row">
                                            <div>
                                                <strong>{h.display_name.clone()}</strong>
                                                " "<span class="mono muted">{h.id.clone()}</span>
                                            </div>
                                            <div class="row-start">
                                                <span class=if h.installed { "pill ok" } else { "pill" }>
                                                    {if h.installed { t("已检测", "Detected") } else { t("未安装", "Not Found") }}
                                                </span>
                                                <Show when=move || bindings.get().iter().any(|b| b.harness == hid_bound_lbl)>
                                                    <span class="pill accent">{move || t("已挂载", "Bound")}</span>
                                                </Show>
                                            </div>
                                        </div>

                                        <div>
                                            <div class="muted" style="margin-bottom:5px;">
                                                {move || t("选择挂载场景（点击切换）：", "Mounted Scenes (click to toggle):")}
                                            </div>
                                            <div class="chips">
                                                <For
                                                    each=move || scenes.get()
                                                    key=|s| s.id.clone()
                                                    children=move |sc| {
                                                        let sc_id = sc.id.clone();
                                                        let sc_id_cls = sc_id.clone();
                                                        let hid_c1 = hid_chip.clone();
                                                        let hid_c2 = hid_chip.clone();
                                                        view! {
                                                            <button
                                                                class=move || {
                                                                    let (selected, _) = get_draft(&hid_c1);
                                                                    if selected.contains(&sc_id_cls) { "chip selected" } else { "chip" }
                                                                }
                                                                on:click=move |_| {
                                                                    let sid = sc_id.clone();
                                                                    let hkey = hid_c2.clone();
                                                                    set_harness_drafts.update(|map| {
                                                                        let entry = map.entry(hkey).or_insert_with(|| (vec!["core".into(), "coding".into()], "deny".into()));
                                                                        if let Some(pos) = entry.0.iter().position(|x| x == &sid) {
                                                                            if entry.0.len() > 1 {
                                                                                entry.0.remove(pos);
                                                                            }
                                                                        } else {
                                                                            entry.0.push(sid);
                                                                        }
                                                                    });
                                                                }
                                                            >{sc.id}</button>
                                                        }
                                                    }
                                                />
                                            </div>
                                        </div>

                                        <div class="row">
                                            <span class="muted">{move || t("L0 保险库权限：", "Vault Policy:")}</span>
                                            <select
                                                prop:value=move || get_draft(&hid_vault).1
                                                on:change=move |ev| {
                                                    let val = event_target_value(&ev);
                                                    let hkey = hid.clone();
                                                    set_harness_drafts.update(|map| {
                                                        let entry = map.entry(hkey).or_insert_with(|| (vec!["core".into(), "coding".into()], "deny".into()));
                                                        entry.1 = val;
                                                    });
                                                }
                                            >
                                                <option value="deny">"deny (完全隔离)"</option>
                                                <option value="metadata-only">"metadata-only (仅目录)"</option>
                                                <option value="ask-each-time">"ask-each-time (按次弹窗授权)"</option>
                                            </select>
                                        </div>

                                        {
                                            let hid_bud = hid_attach.clone();
                                            move || binding_budgets.get().get(&hid_bud).cloned().map(|bud| {
                                                let pct = (bud.used * 100).checked_div(bud.max).unwrap_or(0).min(100);
                                                let cls = if pct >= 90 { "budget-fill danger" } else if pct >= 70 { "budget-fill warn" } else { "budget-fill" };
                                                view! {
                                                    <div class="budget-wrap">
                                                        <div class="row muted" style="font-size:11.5px;">
                                                            <span>{format!("静态上下文预算：{} / {} tok ({}%)", bud.used, bud.max, pct)}</span>
                                                            <span>{format!("首屏 {} · MCP按需 {}", bud.included_items, bud.omitted_items)}</span>
                                                        </div>
                                                        <div class="budget-bar">
                                                            <div class=cls style=format!("width:{pct}%;")></div>
                                                        </div>
                                                    </div>
                                                }
                                            })
                                        }

                                        <div class="row-start" style="margin-top:4px;">
                                            <button class="btn sm" on:click=move |_| {
                                                let id = hid_attach.clone();
                                                let (scs, vp) = get_draft(&id);
                                                spawn_local(async move {
                                                    let resp = Request::post(&format!("/api/harnesses/{id}/attach"))
                                                        .json(&json!({"scenes": scs, "vault": vp}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    match resp {
                                                        Ok(r) if r.ok() => set_toast.set(Some(format!("已成功挂载并投影到 '{id}'"))),
                                                        Ok(r) => set_toast.set(Some(format!("挂载失败: HTTP {}", r.status()))),
                                                        Err(e) => set_toast.set(Some(format!("错误: {e}"))),
                                                    }
                                                    refresh_all();
                                                });
                                            }>{move || t("挂载 / 更新", "Attach / Update")}</button>

                                            <button class="btn secondary sm" on:click=move |_| {
                                                let id = hid_preview.clone();
                                                let (scs, vp) = get_draft(&id);
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::post(&format!("/api/harnesses/{id}/preview"))
                                                        .json(&json!({"scenes": scs, "vault": vp}))
                                                        .unwrap()
                                                        .send()
                                                        .await
                                                    {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            if let Ok(comp) = serde_json::from_value::<CompiledPreviewDto>(v["compiled"].clone()) {
                                                                set_preview_modal.set(Some(comp));
                                                            }
                                                        }
                                                    }
                                                });
                                            }>{move || t("预览编译结果", "Preview")}</button>

                                            <button class="btn secondary sm" on:click=move |_| {
                                                let id = hid_detach.clone();
                                                spawn_local(async move {
                                                    let _ = Request::post(&format!("/api/harnesses/{id}/detach"))
                                                        .json(&EmptyJson {})
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    set_toast.set(Some(format!("已从 '{id}' 干净卸载并回滚")));
                                                    refresh_all();
                                                });
                                            }>{move || t("卸载", "Detach")}</button>

                                            {is_custom.then(|| {
                                                let id_rm = hid_del.clone();
                                                view! {
                                                    <button class="btn danger sm" on:click=move |_| {
                                                        let id = id_rm.clone();
                                                        spawn_local(async move {
                                                            let _ = Request::delete(&format!("/api/adapters/{id}")).send().await;
                                                            set_toast.set(Some(format!("已删除自定义适配器 '{id}'")));
                                                            refresh_all();
                                                        });
                                                    }>{move || t("删适配器", "Remove")}</button>
                                                }
                                            })}
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>

                    // Context Health & Route Check Simulator
                    <div class="card">
                        <h3>{move || t("上下文路由诊断器（模拟真实任务命中情况）", "Context Route Check & Budget Diagnostic")}</h3>
                        <div class="row-start" style="margin-bottom:10px;">
                            <select
                                prop:value=move || route_harness.get()
                                on:change=move |ev| set_route_harness.set(event_target_value(&ev))
                            >
                                <For
                                    each=move || harnesses.get()
                                    key=|h| h.id.clone()
                                    children=move |h| view! { <option value=h.id.clone()>{h.display_name}</option> }
                                />
                            </select>
                            <input
                                type="text"
                                style="flex:1; min-width:240px;"
                                placeholder="输入一句模拟任务（如：帮我优化 Rust 错误处理 或 帮我填表）..."
                                prop:value=move || route_query.get()
                                on:input=move |ev| set_route_query.set(event_target_value(&ev))
                            />
                            <button class="btn sm" on:click=move |_| {
                                let h = route_harness.get();
                                let q = route_query.get();
                                spawn_local(async move {
                                    let resp = Request::post("/api/route-check")
                                        .json(&json!({"harness": h, "query": q}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    match resp {
                                        Ok(r) if r.ok() => {
                                            if let Ok(res) = r.json::<RouteCheckResultDto>().await {
                                                set_route_result.set(Some(res));
                                            }
                                        }
                                        _ => set_toast.set(Some("请先将所选 Harness 挂载到至少一个场景后再诊断".into())),
                                    }
                                });
                            }>{move || t("诊断命中", "Run Diagnostic")}</button>
                        </div>

                        <Show when=move || route_result.get().is_some()>
                            {move || route_result.get().map(|res| view! {
                                <div style="border-top:1px solid var(--border); padding-top:10px;">
                                    <div class="row-start" style="margin-bottom:8px;">
                                        <span class="pill accent">{format!("Scenes: {}", res.resolved_scenes.join(" → "))}</span>
                                        <span class="pill ok">{format!("Budget: {} / {} tok", res.token_budget.used, res.token_budget.max)}</span>
                                        <span class="pill warn">{format!("Vault: {}", res.vault_policy)}</span>
                                    </div>
                                    <div class="muted" style="margin-bottom:6px;">
                                        {format!("命中记忆/方法论 {} 条 · 可用 Skills {} 个", res.matched_items.len(), res.mounted_skills.len())}
                                    </div>
                                    {res.matched_items.into_iter().map(|hit| view! {
                                        <div class="list-item">
                                            <span class="pill">{hit.kind}</span>
                                            " "<strong>{hit.title}</strong>
                                            " "<span class="muted mono">{format!("[{}]", hit.scenes.join(","))}</span>
                                            <div class="muted">{hit.snippet}</div>
                                        </div>
                                    }).collect::<Vec<_>>()}
                                    {(!res.mounted_skills.is_empty()).then(|| view! {
                                        <div class="chips" style="margin-top:8px;">
                                            {res.mounted_skills.into_iter().map(|sk| {
                                                let cls = if sk.highlighted { "pill ok" } else { "pill" };
                                                view! { <span class=cls>{format!("skill: {}", sk.name)}</span> }
                                            }).collect::<Vec<_>>()}
                                        </div>
                                    })}
                                </div>
                            })}
                        </Show>
                    </div>
                </Show>

                // ==========================================================
                // TAB 1.5: Agent Files Radar & Visual Auto-Editor
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::AgentFiles>
                    <AgentFilesView
                        lang=lang
                        scenes=scenes
                        set_toast=set_toast
                        on_hub_changed=Callback::new(move |_| refresh_all())
                    />
                </Show>

                // ==========================================================
                // TAB 2: Review Inbox & Session Distillation
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Inbox>
                    <div class="section-header">
                        <h2>{move || t("跨 Harness 提炼收件箱", "Review Inbox & Session Distillation")}</h2>
                        <div class="row-start">
                            <button class="btn" on:click=move |_| {
                                spawn_local(async move {
                                    set_toast.set(Some("正在增量扫描所有 Harness 会话并脱敏提炼...".into()));
                                    if let Ok(r) = Request::post("/api/sync").json(&json!({"offline_only": true})).unwrap().send().await {
                                        if let Ok(v) = r.json::<Value>().await {
                                            let s = v["report"]["sessions_scanned"].as_u64().unwrap_or(0);
                                            let sc = v["report"]["secrets_scrubbed"].as_u64().unwrap_or(0);
                                            let q = v["report"]["candidates_queued"].as_u64().unwrap_or(0);
                                            set_toast.set(Some(format!("同步完成：扫描 {s} 个会话，脱敏 {sc} 处敏感信息，新增 {q} 条待审候选")));
                                        }
                                    }
                                    refresh_all();
                                });
                            }>{move || t("离线增量采集并脱敏", "Sync Sessions (Offline)")}</button>
                            <button class="btn secondary" on:click=move |_| {
                                spawn_local(async move {
                                    set_toast.set(Some("正在调用 LLM 提炼记忆、方法论与 Skill 草案...".into()));
                                    let _ = Request::post("/api/sync").json(&json!({"offline_only": false})).unwrap().send().await;
                                    set_toast.set(Some("LLM 提炼完成，请审阅收件箱".into()));
                                    refresh_all();
                                });
                            }>{move || t("LLM 智能提炼", "Sync with LLM")}</button>
                        </div>
                    </div>

                    <div class="card">
                        <h3>{move || t("待人工审阅候选项（支持行内编辑 / 归类场景 / 直接沉淀为 Skill）", "Pending Candidates (Inline Edit / Retag Scene / Promote to Skill)")}</h3>
                        <Show when=move || inbox.get().is_empty()>
                            <div class="muted">{move || t("收件箱为空。点击上方「离线增量采集」从 Claude Code / Codex / Antigravity / dsh 自动提取。", "Review Inbox is clear. Click Sync Sessions above to harvest across harnesses.")}</div>
                        </Show>
                        <For
                            each=move || inbox.get()
                            key=|c| c.id.clone()
                            children=move |c| {
                                let cid = c.id.clone();
                                let default_title = c.title.clone();
                                let default_body = c.body.clone();
                                let default_scenes = c.scenes.join(",");
                                let default_skill = c.skill_name.clone().unwrap_or_default();

                                let get_edit = move |id: &str, dt: &str, db: &str, ds: &str, dsk: &str| {
                                    inbox_edits.get().get(id).cloned().unwrap_or_else(|| {
                                        (dt.to_string(), db.to_string(), ds.to_string(), dsk.to_string())
                                    })
                                };

                                let c1 = cid.clone(); let t1 = default_title.clone(); let b1 = default_body.clone(); let s1 = default_scenes.clone(); let k1 = default_skill.clone();
                                let c2 = cid.clone(); let t2 = default_title.clone(); let b2 = default_body.clone(); let s2 = default_scenes.clone(); let k2 = default_skill.clone();
                                let c3 = cid.clone(); let t3 = default_title.clone(); let b3 = default_body.clone(); let s3 = default_scenes.clone(); let k3 = default_skill.clone();
                                let c4 = cid.clone(); let t4 = default_title.clone(); let b4 = default_body.clone(); let s4 = default_scenes.clone(); let k4 = default_skill.clone();
                                let c5 = cid.clone(); let t5 = default_title.clone(); let b5 = default_body.clone(); let s5 = default_scenes.clone(); let k5 = default_skill.clone();
                                let c_app = cid.clone(); let t_app = default_title.clone(); let b_app = default_body.clone(); let s_app = default_scenes.clone(); let k_app = default_skill.clone();
                                let c_sk = cid.clone(); let t_sk = default_title.clone(); let b_sk = default_body.clone(); let s_sk = default_scenes.clone(); let k_sk = default_skill.clone();
                                let c_dis = cid.clone();

                                view! {
                                    <div class="list-item">
                                        <div class="row" style="margin-bottom:8px;">
                                            <div class="row-start">
                                                <span class="pill warn">{c.kind.clone()}</span>
                                                <span class="pill">{c.priority.clone()}</span>
                                                <Show when=move || c.skill_name.is_some()>
                                                    <span class="pill accent">"Skill Candidate"</span>
                                                </Show>
                                                <span class="muted mono">{c.proposed_by.clone()}</span>
                                            </div>
                                            <div class="row-start">
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let (ti, bo, sc_csv, _) = get_edit(&c_app, &t_app, &b_app, &s_app, &k_app);
                                                    let scs: Vec<String> = sc_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                    let id = c_app.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                            .json(&json!({"title": ti, "body": bo, "scenes": scs}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        set_toast.set(Some(format!("已批准 '{id}' 写入长期上下文")));
                                                        refresh_all();
                                                    });
                                                }>{move || t("批准入库", "Approve")}</button>
                                                <button class="btn sm" on:click=move |_| {
                                                    let (ti, bo, sc_csv, sk_slug) = get_edit(&c_sk, &t_sk, &b_sk, &s_sk, &k_sk);
                                                    let scs: Vec<String> = sc_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                    let slug = if sk_slug.trim().is_empty() { ti.clone() } else { sk_slug };
                                                    let id = c_sk.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                            .json(&json!({"title": ti, "body": bo, "scenes": scs, "promote_as_skill": slug}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        set_toast.set(Some("已沉淀为 L3 Skill 技能包".into()));
                                                        refresh_all();
                                                    });
                                                }>{move || t("沉淀为 Skill", "Save as Skill")}</button>
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let id = c_dis.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/inbox/{id}/dismiss")).json(&EmptyJson {}).unwrap().send().await;
                                                        refresh_all();
                                                    });
                                                }>{move || t("忽略", "Dismiss")}</button>
                                            </div>
                                        </div>

                                        <div class="form-grid">
                                            <input
                                                type="text"
                                                prop:value=move || get_edit(&c1, &t1, &b1, &s1, &k1).0
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    let key = c2.clone();
                                                    let (dt, db, ds, dsk) = (t2.clone(), b2.clone(), s2.clone(), k2.clone());
                                                    set_inbox_edits.update(|m| {
                                                        let e = m.entry(key).or_insert((dt, db, ds, dsk));
                                                        e.0 = v;
                                                    });
                                                }
                                            />
                                            <input
                                                type="text"
                                                placeholder="scenes: coding,core"
                                                prop:value=move || get_edit(&c3, &t3, &b3, &s3, &k3).2
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    let key = cid.clone();
                                                    let (dt, db, ds, dsk) = (default_title.clone(), default_body.clone(), default_scenes.clone(), default_skill.clone());
                                                    set_inbox_edits.update(|m| {
                                                        let e = m.entry(key).or_insert((dt, db, ds, dsk));
                                                        e.2 = v;
                                                    });
                                                }
                                            />
                                        </div>
                                        <textarea
                                            rows="2"
                                            style="width:100%;"
                                            prop:value=move || get_edit(&c4, &t4, &b4, &s4, &k4).1
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                let key = c5.clone();
                                                let (dt, db, ds, dsk) = (t5.clone(), b5.clone(), s5.clone(), k5.clone());
                                                set_inbox_edits.update(|m| {
                                                    let e = m.entry(key).or_insert((dt, db, ds, dsk));
                                                    e.1 = v;
                                                });
                                            }
                                        ></textarea>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // ==========================================================
                // TAB 3: Memories & Methodologies + FTS5 Search
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Context>
                    <div class="section-header">
                        <h2>{move || t("长期记忆与个人方法论", "Memories & Methodologies")}</h2>
                    </div>

                    <div class="card">
                        <div class="row-start" style="margin-bottom:10px;">
                            <input
                                type="text"
                                style="flex:1; min-width:240px;"
                                placeholder="FTS5 全文检索（支持按关键词搜索记忆与方法论）..."
                                prop:value=move || search_query.get()
                                on:input=move |ev| set_search_query.set(event_target_value(&ev))
                            />
                            <button class="btn" on:click=move |_| {
                                let q = search_query.get();
                                if q.trim().is_empty() {
                                    set_search_hits.set(None);
                                    return;
                                }
                                spawn_local(async move {
                                    if let Ok(r) = Request::get(&format!("/api/search?q={}", q.replace(' ', "+"))).send().await {
                                        if let Ok(v) = r.json::<Value>().await {
                                            if let Ok(hits) = serde_json::from_value::<Vec<SearchHitDto>>(v["hits"].clone()) {
                                                set_search_hits.set(Some(hits));
                                            }
                                        }
                                    }
                                });
                            }>{move || t("检索", "Search")}</button>
                            <Show when=move || search_hits.get().is_some()>
                                <button class="btn secondary" on:click=move |_| {
                                    set_search_query.set(String::new());
                                    set_search_hits.set(None);
                                }>{move || t("清除", "Clear")}</button>
                            </Show>
                        </div>

                        <div class="chips">
                            <button
                                class=move || if filter_scene.get().is_empty() { "chip selected" } else { "chip" }
                                on:click=move |_| set_filter_scene.set(String::new())
                            >{move || t("全部场景", "All Scenes")}</button>
                            <For
                                each=move || scenes.get()
                                key=|s| s.id.clone()
                                children=move |s| {
                                    let sid = s.id.clone();
                                    let sid2 = sid.clone();
                                    view! {
                                        <button
                                            class=move || if filter_scene.get() == sid2 { "chip selected" } else { "chip" }
                                            on:click=move |_| set_filter_scene.set(sid.clone())
                                        >{s.id}</button>
                                    }
                                }
                            />
                        </div>
                    </div>

                    <Show when=move || search_hits.get().is_some()>
                        <div class="card">
                            <h3>{move || t("FTS5 检索结果", "FTS5 Search Results")}</h3>
                            <For
                                each=move || search_hits.get().unwrap_or_default()
                                key=|h| h.id.clone()
                                children=move |h| view! {
                                    <div class="list-item">
                                        <span class="pill accent">{h.kind}</span>
                                        " "<span class="pill warn">{h.priority}</span>
                                        " "<strong>{h.title}</strong>
                                        " "<span class="muted mono">{format!("[{}]", h.scenes.join(", "))}</span>
                                        <div style="margin-top:4px;">{h.snippet}</div>
                                    </div>
                                }
                            />
                        </div>
                    </Show>

                    <div class="card">
                        <h3>{move || t("新增记忆 / 方法论", "Add Memory or Methodology")}</h3>
                        <div class="form-grid">
                            <select prop:value=move || item_kind.get() on:change=move |ev| set_item_kind.set(event_target_value(&ev))>
                                <option value="methodology">"L2 个人方法论 / 行为准则"</option>
                                <option value="memory">"L1 个人画像 / 长期记忆"</option>
                            </select>
                            <select prop:value=move || item_priority.get() on:change=move |ev| set_item_priority.set(event_target_value(&ev))>
                                <option value="critical">"Critical (最高优先级)"</option>
                                <option value="high">"High (高)"</option>
                                <option value="normal">"Normal (普通)"</option>
                                <option value="low">"Low (低)"</option>
                            </select>
                            <input
                                type="text"
                                placeholder="标题（如：Rust 错误处理规范）"
                                prop:value=move || item_title.get()
                                on:input=move |ev| set_item_title.set(event_target_value(&ev))
                            />
                        </div>
                        <div class="chips" style="margin-bottom:9px;">
                            <For
                                each=move || scenes.get()
                                key=|s| s.id.clone()
                                children=move |s| {
                                    let sid = s.id.clone();
                                    let sid_c = sid.clone();
                                    view! {
                                        <button
                                            class=move || if item_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                            on:click=move |_| set_item_scenes.update(|v| {
                                                if let Some(p) = v.iter().position(|x| x == &sid) {
                                                    if v.len() > 1 { v.remove(p); }
                                                } else {
                                                    v.push(sid.clone());
                                                }
                                            })
                                        >{s.id}</button>
                                    }
                                }
                            />
                        </div>
                        <textarea
                            rows="3"
                            style="width:100%; margin-bottom:10px;"
                            placeholder="写下需要跨 Harness 长期复用的规则、经验或背景事实..."
                            prop:value=move || item_body.get()
                            on:input=move |ev| set_item_body.set(event_target_value(&ev))
                        ></textarea>
                        <button class="btn" on:click=move |_| {
                            let kind = item_kind.get();
                            let priority = item_priority.get();
                            let title = item_title.get();
                            let body = item_body.get();
                            let scs = item_scenes.get();
                            if title.trim().is_empty() || body.trim().is_empty() {
                                set_toast.set(Some("请填写标题和正文".into()));
                                return;
                            }
                            spawn_local(async move {
                                let _ = Request::post("/api/items")
                                    .json(&json!({"kind": kind, "priority": priority, "title": title, "body": body, "scenes": scs}))
                                    .unwrap()
                                    .send()
                                    .await;
                                set_item_title.set(String::new());
                                set_item_body.set(String::new());
                                set_toast.set(Some("已保存并更新 FTS5 索引".into()));
                                refresh_all();
                            });
                        }>{move || t("保存", "Save Item")}</button>
                    </div>

                    <div class="card">
                        <h3>{move || t("已生效上下文条目", "Active Context Items")}</h3>
                        <For
                            each={move || {
                                let f = filter_scene.get();
                                items.get().into_iter().filter(|i| f.is_empty() || i.scenes.contains(&f)).collect::<Vec<_>>()
                            }}
                            key=|i| format!("{}:{}", i.kind, i.id)
                            children=move |i| {
                                let del_kind = i.kind.clone();
                                let del_id = i.id.clone();
                                view! {
                                    <div class="list-item">
                                        <div class="row">
                                            <div class="row-start">
                                                <span class="pill">{i.kind}</span>
                                                <span class="pill warn">{i.priority}</span>
                                                <strong>{i.title}</strong>
                                                <span class="muted mono">{format!("[{}]", i.scenes.join(", "))}</span>
                                            </div>
                                            <button class="btn danger sm" on:click=move |_| {
                                                let k = del_kind.clone();
                                                let id = del_id.clone();
                                                spawn_local(async move {
                                                    let _ = Request::delete(&format!("/api/items/{k}/{id}")).send().await;
                                                    refresh_all();
                                                });
                                            }>{move || t("删除", "Delete")}</button>
                                        </div>
                                        <div style="margin-top:5px;">{i.body}</div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // ==========================================================
                // TAB 4: Skills Studio (L3) + External Skills Radar
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Skills>
                    <div class="section-header">
                        <h2>{move || t("L3 Skills 技能库与本机一键接管", "L3 Skills Studio & Radar")}</h2>
                    </div>

                    <div class="card">
                        <div class="row" style="margin-bottom:10px;">
                            <h3 style="margin:0;">{move || t("本机现有 Skills 雷达（零冷启动一键纳管）", "External Skills Radar (1-Click Adopt)")}</h3>
                            <div class="row-start">
                                <span class="muted">{move || t("纳管目标场景：", "Target Scene:")}</span>
                                <select
                                    prop:value=move || adopt_scene.get()
                                    on:change=move |ev| set_adopt_scene.set(event_target_value(&ev))
                                >
                                    <For
                                        each=move || scenes.get()
                                        key=|s| s.id.clone()
                                        children=move |s| {
                                            let val = s.id.clone();
                                            view! { <option value=val>{s.id}</option> }
                                        }
                                    />
                                </select>
                            </div>
                        </div>
                        <Show when=move || ext_skills.get().is_empty()>
                            <div class="muted">{move || t("未在各 Harness 目录发现外部 Skill。", "No external skills discovered across harness directories.")}</div>
                        </Show>
                        <For
                            each=move || ext_skills.get()
                            key=|s| s.source_dir.clone()
                            children=move |s| {
                                let src = s.source_dir.clone();
                                let already = s.already_in_pcontext;
                                view! {
                                    <div class="list-item row">
                                        <div>
                                            <strong>{s.name}</strong>
                                            " "<span class="pill">{s.source_harness}</span>
                                            " "<span class="muted mono">{s.display_path}</span>
                                            <div class="muted" style="margin-top:2px;">{s.description}</div>
                                        </div>
                                        {if already {
                                            view! { <span class="pill ok">{move || t("已纳管", "Adopted")}</span> }.into_any()
                                        } else {
                                            let src_btn = src.clone();
                                            view! {
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let dir = src_btn.clone();
                                                    let sc = adopt_scene.get();
                                                    spawn_local(async move {
                                                        let resp = Request::post("/api/skills/adopt")
                                                            .json(&json!({"selections": [{"source_dir": dir, "scenes": [sc]}]}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        if matches!(resp, Ok(r) if r.ok()) {
                                                            set_toast.set(Some("已安全复制并纳管进 PContext 技能库".into()));
                                                        }
                                                        refresh_all();
                                                    });
                                                }>{move || t("一键纳管", "Adopt")}</button>
                                            }.into_any()
                                        }}
                                    </div>
                                }
                            }
                        />
                    </div>

                    <div class="card">
                        <h3>{move || t("新建可跨 Harness 挂载的 Skill", "Create Portable SKILL.md Bundle")}</h3>
                        <div class="form-grid">
                            <input type="text" placeholder="Skill 名称（如 rust-release）" prop:value=move || sk_name.get() on:input=move |ev| set_sk_name.set(event_target_value(&ev)) />
                            <input type="text" placeholder="一句话触发描述" prop:value=move || sk_desc.get() on:input=move |ev| set_sk_desc.set(event_target_value(&ev)) />
                        </div>
                        <div class="chips" style="margin-bottom:9px;">
                            <For
                                each=move || scenes.get()
                                key=|s| s.id.clone()
                                children=move |s| {
                                    let sid = s.id.clone();
                                    let sid_c = sid.clone();
                                    view! {
                                        <button
                                            class=move || if sk_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                            on:click=move |_| set_sk_scenes.update(|v| {
                                                if let Some(p) = v.iter().position(|x| x == &sid) {
                                                    if v.len() > 1 { v.remove(p); }
                                                } else {
                                                    v.push(sid.clone());
                                                }
                                            })
                                        >{s.id}</button>
                                    }
                                }
                            />
                        </div>
                        <textarea
                            rows="4"
                            style="width:100%; margin-bottom:10px;"
                            placeholder="# Skill Instructions&#10;写下标准操作流程、命令或检查清单..."
                            prop:value=move || sk_body.get()
                            on:input=move |ev| set_sk_body.set(event_target_value(&ev))
                        ></textarea>
                        <button class="btn" on:click=move |_| {
                            let name = sk_name.get();
                            let desc = sk_desc.get();
                            let body = sk_body.get();
                            let scs = sk_scenes.get();
                            if name.trim().is_empty() || body.trim().is_empty() {
                                set_toast.set(Some("请填写小写英文 Skill 名与正文".into()));
                                return;
                            }
                            spawn_local(async move {
                                let resp = Request::post("/api/skills")
                                    .json(&json!({"name": name, "description": desc, "scenes": scs, "body": body}))
                                    .unwrap()
                                    .send()
                                    .await;
                                match resp {
                                    Ok(r) if r.ok() => {
                                        set_sk_name.set(String::new());
                                        set_sk_desc.set(String::new());
                                        set_sk_body.set(String::new());
                                        set_toast.set(Some("Skill 已创建，重新挂载对应场景即可软链同步到各 Harness".into()));
                                    }
                                    _ => set_toast.set(Some("创建失败，请检查名称格式（小写字母/数字/-）".into())),
                                }
                                refresh_all();
                            });
                        }>{move || t("创建 Skill", "Create Skill")}</button>
                    </div>

                    <div class="card">
                        <h3>{move || t("已收录 Skills", "Canonical Skills")}</h3>
                        <Show when=move || skills.get().is_empty()>
                            <div class="muted">{move || t("暂无 Skill，可在上方创建或从提炼收件箱沉淀。", "No skills yet.")}</div>
                        </Show>
                        <For
                            each=move || skills.get()
                            key=|s| s.name.clone()
                            children=move |s| {
                                let s_view = s.name.clone();
                                let s_del = s.name.clone();
                                view! {
                                    <div class="list-item row">
                                        <div>
                                            <strong>{s.name.clone()}</strong>
                                            " "<span class="pill accent">{s.scenes.join(", ")}</span>
                                            <div class="muted" style="margin-top:3px;">{s.description}</div>
                                        </div>
                                        <div class="row-start">
                                            <button class="btn secondary sm" on:click=move |_| {
                                                let nm = s_view.clone();
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::get(&format!("/api/skills/{nm}")).send().await {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            let body = v["content"].as_str().unwrap_or("").to_string();
                                                            set_skill_modal.set(Some((nm, body)));
                                                        }
                                                    }
                                                });
                                            }>{move || t("查看 SKILL.md", "Inspect")}</button>
                                            <button class="btn danger sm" on:click=move |_| {
                                                let nm = s_del.clone();
                                                spawn_local(async move {
                                                    let _ = Request::delete(&format!("/api/skills/{nm}")).send().await;
                                                    refresh_all();
                                                });
                                            }>{move || t("删除", "Delete")}</button>
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // ==========================================================
                // TAB 5: Scenes Management
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Scenes>
                    <div class="section-header">
                        <h2>{move || t("场景分类与继承隔离", "Scenes & Context Isolation")}</h2>
                    </div>

                    <div class="card">
                        <h3>{move || t("新建自定义场景（如 indie-dev / writing / finance）", "Create Custom Scene")}</h3>
                        <div class="form-grid">
                            <input type="text" placeholder="场景 ID（如 indie-dev）" prop:value=move || sc_id.get() on:input=move |ev| set_sc_id.set(event_target_value(&ev)) />
                            <input type="text" placeholder="显示名称（如 独立开发）" prop:value=move || sc_name.get() on:input=move |ev| set_sc_name.set(event_target_value(&ev)) />
                            <input type="text" placeholder="继承父场景（默认 core）" prop:value=move || sc_inherits.get() on:input=move |ev| set_sc_inherits.set(event_target_value(&ev)) />
                            <input type="number" placeholder="Token 预算" prop:value=move || sc_budget.get() on:input=move |ev| set_sc_budget.set(event_target_value(&ev)) />
                        </div>
                        <input
                            type="text"
                            style="width:100%; margin-bottom:10px;"
                            placeholder="场景描述（供自动提炼器做场景归类）"
                            prop:value=move || sc_desc.get()
                            on:input=move |ev| set_sc_desc.set(event_target_value(&ev))
                        />
                        <button class="btn" on:click=move |_| {
                            let id = sc_id.get();
                            let name = sc_name.get();
                            let desc = sc_desc.get();
                            let inh: Vec<String> = sc_inherits.get().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                            let budget: usize = sc_budget.get().parse().unwrap_or(1800);
                            spawn_local(async move {
                                let resp = Request::post("/api/scenes")
                                    .json(&json!({"id": id, "name": name, "description": desc, "inherits": inh, "token_budget": budget}))
                                    .unwrap()
                                    .send()
                                    .await;
                                if matches!(resp, Ok(r) if r.ok()) {
                                    set_sc_id.set(String::new());
                                    set_sc_name.set(String::new());
                                    set_sc_desc.set(String::new());
                                    set_toast.set(Some("新场景已保存".into()));
                                }
                                refresh_all();
                            });
                        }>{move || t("创建场景", "Create Scene")}</button>
                    </div>

                    <div class="card">
                        <h3>{move || t("全部场景", "All Scenes")}</h3>
                        <For
                            each=move || scenes.get()
                            key=|s| s.id.clone()
                            children=move |s| {
                                let sid_del = s.id.clone();
                                let is_core = s.id == "core";
                                view! {
                                    <div class="list-item row">
                                        <div>
                                            <strong>{s.name}</strong>
                                            " "<span class="pill accent">{s.id}</span>
                                            " "<span class="pill">{format!("{} tok", s.token_budget)}</span>
                                            {if !s.inherits.is_empty() { format!(" · inherits: {}", s.inherits.join(", ")) } else { String::new() }}
                                            <div class="muted" style="margin-top:3px;">{s.description}</div>
                                        </div>
                                        {(!is_core).then(|| {
                                            let id_rm = sid_del.clone();
                                            view! {
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let id = id_rm.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::delete(&format!("/api/scenes/{id}")).send().await;
                                                        refresh_all();
                                                    });
                                                }>{move || t("删除", "Delete")}</button>
                                            }
                                        })}
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // ==========================================================
                // TAB 6: L0 Encrypted Vault (Multi-field + Reveal + ID Photo Lightbox)
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Vault>
                    <div class="section-header">
                        <h2>{move || t("L0 加密保险库（账号密码 / 实名身份 / 证件照）", "L0 Encrypted Vault")}</h2>
                        <Show when=move || vault_unlocked.get()>
                            <button class="btn danger" on:click=move |_| {
                                spawn_local(async move {
                                    let _ = Request::post("/api/vault/lock").json(&EmptyJson {}).unwrap().send().await;
                                    set_vault_reveal_modal.set(None);
                                    set_toast.set(Some("保险库已锁定".into()));
                                    refresh_all();
                                });
                            }>{move || t("立即锁定", "Lock Vault")}</button>
                        </Show>
                    </div>

                    <Show when=move || !vault_unlocked.get()>
                        <div class="card">
                            <h3>{move || if vault_initialized.get() { t("解锁 L0 加密保险库", "Unlock Vault") } else { t("初始化 L0 加密保险库", "Initialize Encrypted Vault") }}</h3>
                            <p class="muted">{move || t("所有记录与证件图片均采用 XChaCha20-Poly1305 独立加密落盘，绝不写入系统提示词，仅在按次人工授权后临时提供。", "Encrypted at rest with XChaCha20-Poly1305. Never injected into LLM prompts; exposed only after explicit JIT approval.")}</p>
                            <div class="row-start" style="margin-bottom:10px;">
                                <input
                                    type="password"
                                    placeholder="输入主口令 / Passphrase"
                                    prop:value=move || vault_pass.get()
                                    on:input=move |ev| set_vault_pass.set(event_target_value(&ev))
                                />
                                <button class="btn" on:click=move |_| {
                                    let pass = vault_pass.get();
                                    let is_init = vault_initialized.get();
                                    spawn_local(async move {
                                        let url = if is_init { "/api/vault/unlock" } else { "/api/vault/init" };
                                        let resp = Request::post(url).json(&json!({"passphrase": pass})).unwrap().send().await;
                                        match resp {
                                            Ok(r) if r.ok() => {
                                                set_vault_pass.set(String::new());
                                                set_toast.set(Some("保险库已解锁".into()));
                                            }
                                            _ => set_toast.set(Some("口令错误或初始化失败".into())),
                                        }
                                        refresh_all();
                                    });
                                }>{move || if vault_initialized.get() { t("口令解锁", "Unlock") } else { t("口令初始化", "Init with Passphrase") }}</button>
                                <button class="btn secondary" on:click=move |_| {
                                    let is_init = vault_initialized.get();
                                    spawn_local(async move {
                                        let resp = if is_init {
                                            Request::post("/api/vault/unlock").json(&json!({})).unwrap().send().await
                                        } else {
                                            Request::post("/api/vault/init").json(&json!({"use_keychain": true})).unwrap().send().await
                                        };
                                        match resp {
                                            Ok(r) if r.ok() => set_toast.set(Some("已通过系统钥匙串解锁".into())),
                                            _ => set_toast.set(Some("系统钥匙串解锁未就绪，请使用主口令".into())),
                                        }
                                        refresh_all();
                                    });
                                }>{move || if vault_initialized.get() { t("系统钥匙串解锁", "Unlock via Keychain") } else { t("系统钥匙串初始化", "Init via OS Keychain") }}</button>
                            </div>
                        </div>
                    </Show>

                    <Show when=move || vault_unlocked.get()>
                        <div class="card">
                            <div class="row" style="margin-bottom:10px;">
                                <h3 style="margin:0;">{move || t("加密录入结构化资料（支持多字段与模板）", "Add Multi-Field Encrypted Record")}</h3>
                                <div class="row-start">
                                    <button class="btn secondary sm" on:click=move |_| {
                                        set_rec_kind.set("identity".into());
                                        set_rec_rows.set(vec![
                                            ("full_name".into(), String::new()),
                                            ("id_number".into(), String::new()),
                                            ("phone".into(), String::new()),
                                            ("email".into(), String::new()),
                                            ("address".into(), String::new()),
                                        ]);
                                    }>{move || t("实名身份模板", "Identity Template")}</button>
                                    <button class="btn secondary sm" on:click=move |_| {
                                        set_rec_kind.set("account".into());
                                        set_rec_rows.set(vec![
                                            ("service".into(), String::new()),
                                            ("username".into(), String::new()),
                                            ("password".into(), String::new()),
                                            ("url".into(), String::new()),
                                        ]);
                                    }>{move || t("账号密码模板", "Account Template")}</button>
                                    <button class="btn secondary sm" on:click=move |_| {
                                        set_rec_kind.set("secret".into());
                                        set_rec_rows.set(vec![
                                            ("provider".into(), String::new()),
                                            ("api_key".into(), String::new()),
                                        ]);
                                    }>{move || t("API 密钥模板", "Secret Template")}</button>
                                </div>
                            </div>

                            <div class="form-grid">
                                <input type="text" placeholder="条目 ID（如 cn-identity / github-acct）" prop:value=move || rec_id.get() on:input=move |ev| set_rec_id.set(event_target_value(&ev)) />
                                <select prop:value=move || rec_kind.get() on:change=move |ev| set_rec_kind.set(event_target_value(&ev))>
                                    <option value="identity">"实名身份 (Identity)"</option>
                                    <option value="account">"账号密码 (Account)"</option>
                                    <option value="secret">"API Key / 秘钥 (Secret)"</option>
                                </select>
                                <input type="text" placeholder="名称标签" prop:value=move || rec_label.get() on:input=move |ev| set_rec_label.set(event_target_value(&ev)) />
                                <input type="text" placeholder="归属场景（默认 life-admin）" prop:value=move || rec_scenes.get() on:input=move |ev| set_rec_scenes.set(event_target_value(&ev)) />
                            </div>

                            <For
                                each={move || rec_rows.get().into_iter().enumerate().collect::<Vec<_>>()}
                                key=|(idx, _)| *idx
                                children=move |(idx, (k, v))| view! {
                                    <div class="kv-row">
                                        <input
                                            type="text"
                                            placeholder="字段名 (如 phone)"
                                            prop:value=k
                                            on:input=move |ev| {
                                                let nv = event_target_value(&ev);
                                                set_rec_rows.update(|rows| if let Some(r) = rows.get_mut(idx) { r.0 = nv; });
                                            }
                                        />
                                        <input
                                            type="password"
                                            placeholder="敏感值（加密存储）"
                                            prop:value=v
                                            on:input=move |ev| {
                                                let nv = event_target_value(&ev);
                                                set_rec_rows.update(|rows| if let Some(r) = rows.get_mut(idx) { r.1 = nv; });
                                            }
                                        />
                                        <button class="btn danger sm" on:click=move |_| {
                                            set_rec_rows.update(|rows| if rows.len() > 1 && idx < rows.len() { rows.remove(idx); });
                                        }>"×"</button>
                                    </div>
                                }
                            />

                            <div class="row" style="margin-top:8px;">
                                <div class="row-start">
                                    <button class="btn secondary sm" on:click=move |_| {
                                        set_rec_rows.update(|rows| rows.push((String::new(), String::new())));
                                    }>{move || t("+ 添加字段", "+ Add Field")}</button>
                                    <input type="text" placeholder="备注（可选）" prop:value=move || rec_notes.get() on:input=move |ev| set_rec_notes.set(event_target_value(&ev)) />
                                </div>
                                <button class="btn" on:click=move |_| {
                                    let id = rec_id.get();
                                    let kind = rec_kind.get();
                                    let label = rec_label.get();
                                    let scs: Vec<String> = rec_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                    let mut fields = BTreeMap::new();
                                    for (k, v) in rec_rows.get() {
                                        if !k.trim().is_empty() {
                                            fields.insert(k.trim().to_string(), v);
                                        }
                                    }
                                    let notes = Some(rec_notes.get()).filter(|s| !s.trim().is_empty());
                                    spawn_local(async move {
                                        let resp = Request::post("/api/vault/items")
                                            .json(&json!({"id": id, "kind": kind, "label": label, "scenes": scs, "policy": "ask-each-time", "fields": fields, "notes": notes}))
                                            .unwrap()
                                            .send()
                                            .await;
                                        if matches!(resp, Ok(r) if r.ok()) {
                                            set_rec_id.set(String::new());
                                            set_rec_label.set(String::new());
                                            set_rec_notes.set(String::new());
                                            set_rec_rows.set(vec![("full_name".into(), String::new()), ("phone".into(), String::new())]);
                                            set_toast.set(Some("已加密写入 L0 保险库".into()));
                                        } else {
                                            set_toast.set(Some("保存失败，请检查小写英文 ID 与必填项".into()));
                                        }
                                        refresh_all();
                                    });
                                }>{move || t("加密保存", "Encrypt & Save")}</button>
                            </div>
                        </div>

                        <div class="card">
                            <h3>{move || t("加密上传关键证件照 / 文档（身份证、护照、签名图）", "Upload Encrypted ID Photo / Document")}</h3>
                            <div class="form-grid">
                                <input type="text" placeholder="资产 ID（如 cn-id-front）" prop:value=move || asset_id.get() on:input=move |ev| set_asset_id.set(event_target_value(&ev)) />
                                <input type="text" placeholder="名称（如 身份证人像面）" prop:value=move || asset_label.get() on:input=move |ev| set_asset_label.set(event_target_value(&ev)) />
                                <input type="text" placeholder="场景（life-admin）" prop:value=move || asset_scenes.get() on:input=move |ev| set_asset_scenes.set(event_target_value(&ev)) />
                                <input type="file" on:change=move |ev| {
                                    if let Some(input) = ev.target().and_then(|t| t.dyn_into::<HtmlInputElement>().ok()) {
                                        if let Some(files) = input.files() {
                                            if let Some(file) = files.get(0) {
                                                set_asset_filename.set(file.name());
                                                if let Ok(reader) = FileReader::new() {
                                                    let reader_clone = reader.clone();
                                                    let onload = Closure::<dyn FnMut()>::new(move || {
                                                        if let Ok(res) = reader_clone.result() {
                                                            if let Some(data_url) = res.as_string() {
                                                                let b64 = data_url.split(',').nth(1).unwrap_or(&data_url).to_string();
                                                                set_asset_b64.set(b64);
                                                            }
                                                        }
                                                    });
                                                    reader.set_onload(Some(onload.as_ref().unchecked_ref()));
                                                    onload.forget();
                                                    let _ = reader.read_as_data_url(&file);
                                                }
                                            }
                                        }
                                    }
                                } />
                            </div>
                            <button class="btn" on:click=move |_| {
                                let id = asset_id.get();
                                let label = asset_label.get();
                                let scs: Vec<String> = asset_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                let fname = asset_filename.get();
                                let b64 = asset_b64.get();
                                if id.trim().is_empty() || b64.is_empty() {
                                    set_toast.set(Some("请选择本地文件并输入小写资产 ID".into()));
                                    return;
                                }
                                spawn_local(async move {
                                    let resp = Request::post("/api/vault/assets")
                                        .json(&json!({"id": id, "label": label, "scenes": scs, "policy": "ask-each-time", "filename": fname, "content_base64": b64}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    if matches!(resp, Ok(r) if r.ok()) {
                                        set_asset_id.set(String::new());
                                        set_asset_label.set(String::new());
                                        set_asset_b64.set(String::new());
                                        set_toast.set(Some("证件文件已加密入库（原文件未明文留存）".into()));
                                    } else {
                                        set_toast.set(Some("上传失败，请检查 ID 格式".into()));
                                    }
                                    refresh_all();
                                });
                            }>{move || t("加密入库", "Encrypt & Store")}</button>
                        </div>

                        <div class="card">
                            <h3>{move || t("保险库资产目录（列表仅展示元数据，点击可解密查看）", "Encrypted Vault Catalog (Metadata Only)")}</h3>
                            <Show when=move || vault_items.get().is_empty()>
                                <div class="muted">{move || t("保险库暂无条目。", "No items in L0 Vault yet.")}</div>
                            </Show>
                            <For
                                each=move || vault_items.get()
                                key=|v| v.id.clone()
                                children=move |v| {
                                    let vid_open = v.id.clone();
                                    let vid_del = v.id.clone();
                                    view! {
                                        <div class="list-item row">
                                            <div>
                                                <span class="pill warn">{v.kind}</span>
                                                " "<strong>{v.label}</strong>
                                                " "<span class="mono muted">{v.id}</span>
                                                <div class="muted mono" style="margin-top:4px;">
                                                    "Scenes: [" {v.scenes.join(", ")} "] · Policy: " {v.policy} " · Fields: [" {v.field_names.join(", ")} "]"
                                                    {if v.has_blob {
                                                        format!(
                                                            " · Blob: {} ({} B)",
                                                            v.blob_filename.unwrap_or_default(),
                                                            v.blob_size.unwrap_or(0)
                                                        )
                                                    } else {
                                                        String::new()
                                                    }}
                                                </div>
                                            </div>
                                            <div class="row-start">
                                                <button class="btn secondary sm" on:click=move |_| {
                                                    let id = vid_open.clone();
                                                    set_revealed_keys.set(Vec::new());
                                                    spawn_local(async move {
                                                        if let Ok(r) = Request::get(&format!("/api/vault/items/{id}/secret")).send().await {
                                                            if let Ok(dto) = r.json::<VaultRevealDto>().await {
                                                                set_vault_reveal_modal.set(Some(dto));
                                                            }
                                                        }
                                                    });
                                                }>{move || t("查看 / 预览", "Reveal")}</button>
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let id = vid_del.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::delete(&format!("/api/vault/items/{id}")).send().await;
                                                        set_toast.set(Some(format!("已覆零销毁 '{id}'")));
                                                        refresh_all();
                                                    });
                                                }>{move || t("销毁", "Delete")}</button>
                                            </div>
                                        </div>
                                    }
                                }
                            />
                        </div>
                    </Show>
                </Show>

                // ==========================================================
                // TAB 7: Audit Trail & Distiller Settings
                // ==========================================================
                <Show when=move || active_tab.get() == Tab::Settings>
                    <div class="section-header">
                        <h2>{move || t("提炼模型设置与安全审计日志", "Distiller Settings & Audit Trail")}</h2>
                    </div>

                    <div class="card">
                        <div class="row" style="margin-bottom:10px;">
                            <h3 style="margin:0;">{move || t("LLM 自动提炼引擎配置（支持 DeepSeek / OpenAI / Magpie / Ollama）", "LLM Distiller Provider Settings")}</h3>
                            <div class="row-start">
                                <button class="btn secondary sm" on:click=move |_| {
                                    set_distill_cfg.set(DistillSettingsDto {
                                        enabled: true,
                                        base_url: "https://api.deepseek.com/v1".into(),
                                        model: "deepseek-chat".into(),
                                        api_key_env: "DEEPSEEK_API_KEY".into(),
                                        auto_sync_interval_minutes: 0,
                                    });
                                }>"DeepSeek"</button>
                                <button class="btn secondary sm" on:click=move |_| {
                                    set_distill_cfg.set(DistillSettingsDto {
                                        enabled: true,
                                        base_url: "http://127.0.0.1:3425/v1".into(),
                                        model: "deepseek-chat".into(),
                                        api_key_env: String::new(),
                                        auto_sync_interval_minutes: 0,
                                    });
                                }>"Magpie Gateway"</button>
                                <button class="btn secondary sm" on:click=move |_| {
                                    set_distill_cfg.set(DistillSettingsDto {
                                        enabled: true,
                                        base_url: "http://127.0.0.1:11434/v1".into(),
                                        model: "qwen2.5:7b".into(),
                                        api_key_env: String::new(),
                                        auto_sync_interval_minutes: 0,
                                    });
                                }>"Ollama Local"</button>
                            </div>
                        </div>

                        <div class="form-grid">
                            <input
                                type="text"
                                placeholder="Base URL (OpenAI 兼容)"
                                prop:value=move || distill_cfg.get().base_url
                                on:input=move |ev| {
                                    let v = event_target_value(&ev);
                                    set_distill_cfg.update(|c| c.base_url = v);
                                }
                            />
                            <input
                                type="text"
                                placeholder="Model (如 deepseek-chat)"
                                prop:value=move || distill_cfg.get().model
                                on:input=move |ev| {
                                    let v = event_target_value(&ev);
                                    set_distill_cfg.update(|c| c.model = v);
                                }
                            />
                            <input
                                type="text"
                                placeholder="API Key 环境变量名（本地网关可留空）"
                                prop:value=move || distill_cfg.get().api_key_env
                                on:input=move |ev| {
                                    let v = event_target_value(&ev);
                                    set_distill_cfg.update(|c| c.api_key_env = v);
                                }
                            />
                            <select
                                prop:value=move || distill_cfg.get().auto_sync_interval_minutes.to_string()
                                on:change=move |ev| {
                                    let mins: u64 = event_target_value(&ev).parse().unwrap_or(0);
                                    set_distill_cfg.update(|c| c.auto_sync_interval_minutes = mins);
                                }
                            >
                                <option value="0">"后台自动采集：关闭（仅手动触发）"</option>
                                <option value="15">"后台自动采集：每 15 分钟增量扫描"</option>
                                <option value="30">"后台自动采集：每 30 分钟增量扫描"</option>
                                <option value="60">"后台自动采集：每 60 分钟增量扫描"</option>
                            </select>
                        </div>

                        <div class="row">
                            <div class="row-start">
                                <label class="row-start" style="cursor:pointer;">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || distill_cfg.get().enabled
                                        on:change=move |_| set_distill_cfg.update(|c| c.enabled = !c.enabled)
                                    />
                                    <span>{move || t("启用 LLM 提炼（调用前始终先在本地完成敏感信息脱敏）", "Enable LLM distillation (always scrubbed locally first)")}</span>
                                </label>
                                <span class=move || if env_key_present.get() { "pill ok" } else { "pill" }>
                                    {move || if env_key_present.get() { t("环境变量密钥已就绪", "Env Key Ready") } else { t("未检测到环境变量密钥", "No Env Key") }}
                                </span>
                            </div>
                            <button class="btn" on:click=move |_| {
                                let cfg = distill_cfg.get();
                                spawn_local(async move {
                                    let _ = Request::post("/api/settings").json(&json!({"distill": cfg})).unwrap().send().await;
                                    set_toast.set(Some("提炼设置已保存到 pcontext.toml".into()));
                                    refresh_all();
                                });
                            }>{move || t("保存设置", "Save Settings")}</button>
                        </div>
                    </div>

                    <div class="card">
                        <div class="row" style="margin-bottom:10px;">
                            <h3 style="margin:0;">{move || t("不可篡改 L0 保险库访问审计记录", "Immutable Vault Audit Log")}</h3>
                            <button class="btn secondary sm" on:click=move |_| refresh_all()>{move || t("刷新", "Refresh")}</button>
                        </div>
                        <table>
                            <thead>
                                <tr>
                                    <th>"UTC"</th>
                                    <th>"Harness"</th>
                                    <th>"Scene"</th>
                                    <th>"Item"</th>
                                    <th>"Fields"</th>
                                    <th>"Reason"</th>
                                    <th>"Outcome"</th>
                                </tr>
                            </thead>
                            <tbody>
                                <For
                                    each=move || audit_events.get()
                                    key=|e| e.id.clone()
                                    children=move |e| {
                                        let cls = if e.outcome == "approved" { "pill ok" } else { "pill danger" };
                                        view! {
                                            <tr>
                                                <td class="mono">{e.timestamp}</td>
                                                <td class="mono">{e.harness}</td>
                                                <td class="mono">{e.scene}</td>
                                                <td class="mono">{e.item_id}</td>
                                                <td class="mono">{e.fields.join(", ")}</td>
                                                <td>{e.reason}</td>
                                                <td><span class=cls>{e.outcome}</span></td>
                                            </tr>
                                        }
                                    }
                                />
                            </tbody>
                        </table>
                    </div>
                </Show>
            </main>

            // ==========================================================
            // MODAL 1: Live Compiled Context Dry-Run Preview
            // ==========================================================
            <Show when=move || preview_modal.get().is_some()>
                {move || preview_modal.get().map(|pv| view! {
                    <div class="modal-backdrop" on:click=move |_| set_preview_modal.set(None)>
                        <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                            <div class="row" style="margin-bottom:10px;">
                                <h3 style="margin:0;">{format!("编译预览 · {}", pv.harness)}</h3>
                                <button class="btn secondary sm" on:click=move |_| set_preview_modal.set(None)>"×"</button>
                            </div>
                            <div class="row-start" style="margin-bottom:12px;">
                                <span class="pill accent">{format!("Scenes: {}", pv.resolved_scenes.join(" → "))}</span>
                                <span class="pill ok">{format!("~{} tokens", pv.estimated_tokens)}</span>
                                <span class="pill">{format!("Included: {} · Deferred to MCP: {}", pv.included_items, pv.omitted_items)}</span>
                            </div>
                            <div class="code-block">{pv.static_markdown}</div>
                        </div>
                    </div>
                })}
            </Show>

            // ==========================================================
            // MODAL 2: Add Custom Harness (`adapter.toml`) Wizard
            // ==========================================================
            <Show when=move || show_adapter_modal.get()>
                <div class="modal-backdrop" on:click=move |_| set_show_adapter_modal.set(false)>
                    <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                        <div class="row" style="margin-bottom:12px;">
                            <h3 style="margin:0;">{move || t("接入全新 AI Harness（生成声明式 adapter.toml）", "Onboard Any New Harness (adapter.toml)")}</h3>
                            <button class="btn secondary sm" on:click=move |_| set_show_adapter_modal.set(false)>"×"</button>
                        </div>
                        <div class="form-grid">
                            <input type="text" placeholder="Harness ID（如 cursor / windsurf）" prop:value=move || ad_id.get() on:input=move |ev| set_ad_id.set(event_target_value(&ev)) />
                            <input type="text" placeholder="显示名称（如 Cursor Agent）" prop:value=move || ad_name.get() on:input=move |ev| set_ad_name.set(event_target_value(&ev)) />
                            <input type="text" placeholder="检测目录（如 ~/.cursor）" prop:value=move || ad_detect.get() on:input=move |ev| set_ad_detect.set(event_target_value(&ev)) />
                            <input type="text" placeholder="指令文件（如 ~/.cursor/AGENTS.md）" prop:value=move || ad_instr.get() on:input=move |ev| set_ad_instr.set(event_target_value(&ev)) />
                            <input type="text" placeholder="Skills 目录（如 ~/.cursor/skills）" prop:value=move || ad_skills.get() on:input=move |ev| set_ad_skills.set(event_target_value(&ev)) />
                            <input type="text" placeholder="MCP 配置文件（如 ~/.cursor/mcp.json）" prop:value=move || ad_mcp.get() on:input=move |ev| set_ad_mcp.set(event_target_value(&ev)) />
                            <select prop:value=move || ad_fmt.get() on:change=move |ev| set_ad_fmt.set(event_target_value(&ev))>
                                <option value="json">"MCP 格式: JSON"</option>
                                <option value="toml">"MCP 格式: TOML"</option>
                                <option value="yaml">"MCP 格式: YAML"</option>
                            </select>
                            <input type="text" placeholder="MCP 键路径（如 mcpServers.pcontext）" prop:value=move || ad_key.get() on:input=move |ev| set_ad_key.set(event_target_value(&ev)) />
                        </div>
                        <div class="row" style="margin-top:12px;">
                            <span class="muted">{move || t("保存后将立即出现在首页卡片中，可自由勾选场景一键接入。", "Saved to ~/.pcontext/adapters/<id>.toml and immediately mountable by scene.")}</span>
                            <button class="btn" on:click=move |_| {
                                let id = ad_id.get();
                                let name = ad_name.get();
                                let detect = ad_detect.get();
                                let instr = ad_instr.get();
                                let skills = ad_skills.get();
                                let mcp = ad_mcp.get();
                                let fmt = ad_fmt.get();
                                let key = ad_key.get();
                                spawn_local(async move {
                                    let detect_paths: Vec<String> = detect.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                    let resp = Request::post("/api/adapters")
                                        .json(&json!({
                                            "id": id,
                                            "display_name": name,
                                            "detect_paths": detect_paths,
                                            "instructions_path": instr,
                                            "skills_dir": skills,
                                            "mcp_path": mcp,
                                            "mcp_format": fmt,
                                            "mcp_key_path": key
                                        }))
                                        .unwrap()
                                        .send()
                                        .await;
                                    if matches!(resp, Ok(r) if r.ok()) {
                                        set_show_adapter_modal.set(false);
                                        set_ad_id.set(String::new());
                                        set_ad_name.set(String::new());
                                        set_toast.set(Some("新 Harness 适配器已添加，现在可以选择场景挂载".into()));
                                    } else {
                                        set_toast.set(Some("保存失败，请检查小写 ID".into()));
                                    }
                                    refresh_all();
                                });
                            }>{move || t("保存适配器", "Save Adapter")}</button>
                        </div>
                    </div>
                </div>
            </Show>

            // ==========================================================
            // MODAL 3: Skill Inspector
            // ==========================================================
            <Show when=move || skill_modal.get().is_some()>
                {move || skill_modal.get().map(|(nm, body)| view! {
                    <div class="modal-backdrop" on:click=move |_| set_skill_modal.set(None)>
                        <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                            <div class="row" style="margin-bottom:10px;">
                                <h3 style="margin:0;">{format!("SKILL.md · {nm}")}</h3>
                                <button class="btn secondary sm" on:click=move |_| set_skill_modal.set(None)>"×"</button>
                            </div>
                            <div class="code-block">{body}</div>
                        </div>
                    </div>
                })}
            </Show>

            // ==========================================================
            // MODAL 4: L0 Vault Secret Reveal & Encrypted ID Image Lightbox
            // ==========================================================
            <Show when=move || vault_reveal_modal.get().is_some()>
                {move || vault_reveal_modal.get().map(|dto| {
                    let item_id = dto.meta.id.clone();
                    let has_blob = dto.meta.has_blob;
                    let is_img = dto.meta.blob_mime.as_deref().unwrap_or("").starts_with("image/");
                    let fields_vec: Vec<(String, String)> = dto.secret.fields.into_iter().collect();
                    let has_fields = !fields_vec.is_empty();
                    view! {
                        <div class="modal-backdrop" on:click=move |_| set_vault_reveal_modal.set(None)>
                            <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                <div class="row" style="margin-bottom:10px;">
                                    <div>
                                        <span class="pill warn">{dto.meta.kind}</span>
                                        " "<strong>{dto.meta.label}</strong>
                                        " "<span class="mono muted">{dto.meta.id}</span>
                                    </div>
                                    <button class="btn secondary sm" on:click=move |_| set_vault_reveal_modal.set(None)>"×"</button>
                                </div>

                                {has_fields.then(|| view! {
                                    <div style="margin-bottom:12px;">
                                        {fields_vec.clone().into_iter().map(|(k, v)| {
                                            let k_toggle = k.clone();
                                            let k_check = k.clone();
                                            let v_show = v.clone();
                                            view! {
                                                <div class="list-item row">
                                                    <div>
                                                        <span class="muted mono">{k.clone()}</span>
                                                        <div class="mono" style="margin-top:2px;">
                                                            {move || if revealed_keys.get().contains(&k_check) {
                                                                v_show.clone()
                                                            } else {
                                                                "••••••••••••".to_string()
                                                            }}
                                                        </div>
                                                    </div>
                                                    <button class="btn secondary sm" on:click=move |_| {
                                                        let key = k_toggle.clone();
                                                        set_revealed_keys.update(|list| {
                                                            if let Some(p) = list.iter().position(|x| x == &key) {
                                                                list.remove(p);
                                                            } else {
                                                                list.push(key);
                                                            }
                                                        });
                                                    }>{move || t("显示/隐藏", "Toggle")}</button>
                                                </div>
                                            }
                                        }).collect::<Vec<_>>()}
                                    </div>
                                })}

                                {dto.secret.notes.map(|n| view! {
                                    <div class="muted" style="margin-bottom:10px;">"Notes: " {n}</div>
                                })}

                                {has_blob.then(|| {
                                    let img_src = format!("/api/vault/items/{item_id}/blob");
                                    view! {
                                        <div style="border-top:1px solid var(--border); padding-top:10px;">
                                            <div class="muted">
                                                {move || t("内存实时解密预览（Cache-Control: no-store，绝不明文写盘）：", "Decrypted in-memory preview (no-store, never written to disk):")}
                                            </div>
                                            {is_img.then(|| view! {
                                                <img class="vault-img-preview" src=img_src />
                                            })}
                                        </div>
                                    }
                                })}
                            </div>
                        </div>
                    }
                })}
            </Show>
        </div>
    }
}
