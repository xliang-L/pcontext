mod agent_files_view;
mod api;
mod assets_view;
mod i18n;
mod vault_view;

use std::collections::{HashMap, HashSet};

use agent_files_view::AgentFilesView;
use api::*;
use assets_view::{AssetsSubTab, AssetsView};
use gloo_net::http::Request;
use i18n::Lang;
use leptos::prelude::*;
use serde_json::{json, Value};
use vault_view::{VaultSubTab, VaultView};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{EventSource, MessageEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Inbox,
    Assets,
    AgentFiles,
    Vault,
    Settings,
}

#[derive(Debug, Clone)]
struct HarnessDraft {
    scenes: Vec<String>,
    vault_policy: String,
    max_tokens: usize,
    write_policy: String,
    allowed_scenes_csv: String,
    ephemeral_ttl_seconds: u64,
}

impl Default for HarnessDraft {
    fn default() -> Self {
        Self {
            scenes: vec!["core".into(), "coding".into()],
            vault_policy: "deny".into(),
            max_tokens: 2400,
            write_policy: "propose".into(),
            allowed_scenes_csv: String::new(),
            ephemeral_ttl_seconds: 60,
        }
    }
}

#[derive(Debug, Clone)]
struct InboxEditDraft {
    title: String,
    body: String,
    scenes_csv: String,
    kind: String,
    priority: String,
    skill_slug: String,
}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (lang, set_lang) = signal(Lang::Zh);
    let (auth_checked, set_auth_checked) = signal(false);
    let (authenticated, set_authenticated) = signal(false);
    let (session_token_input, set_session_token_input) = signal(String::new());
    let (auth_error, set_auth_error) = signal(Option::<String>::None);

    let (active_tab, set_active_tab) = signal(Tab::Overview);
    let (assets_subtab, set_assets_subtab) = signal(AssetsSubTab::Context);
    let (vault_subtab, set_vault_subtab) = signal(VaultSubTab::Items);
    let (toast, set_toast) = signal(Option::<String>::None);
    let (sse_connected, set_sse_connected) = signal(false);
    let (sse_started, set_sse_started) = signal(false);
    let (unlock_alert, set_unlock_alert) = signal(Option::<(String, String, String)>::None);

    // Core hub state
    let (home_path, set_home_path) = signal(String::new());
    let (counts, set_counts) = signal(OverviewCounts::default());
    let (vault_initialized, set_vault_initialized) = signal(false);
    let (vault_unlocked, set_vault_unlocked) = signal(false);
    let (vault_auto_lock_mins, set_vault_auto_lock_mins) = signal(15u64);
    let (auto_reproject, set_auto_reproject) = signal(false);
    let (out_of_sync, set_out_of_sync) = signal(Vec::<String>::new());

    let (harnesses, set_harnesses) = signal(Vec::<HarnessDto>::new());
    let (bindings, set_bindings) = signal(Vec::<BindingDto>::new());
    let (custom_adapters, set_custom_adapters) = signal(Vec::<AdapterSpecDto>::new());
    let (harness_templates, set_harness_templates) = signal(Vec::<AdapterSpecDto>::new());
    let (binding_budgets, set_binding_budgets) = signal(HashMap::<String, TokenBudgetDto>::new());
    let (approvals, set_approvals) = signal(Vec::<PendingApprovalDto>::new());

    // Inbox state
    let (inbox, set_inbox) = signal(Vec::<InboxCandidateDto>::new());
    let (inbox_show_all, set_inbox_show_all) = signal(false);
    let (inbox_selected, set_inbox_selected) = signal(HashSet::<String>::new());
    let (inbox_edits, set_inbox_edits) = signal(HashMap::<String, InboxEditDraft>::new());

    // Assets & Vault state
    let (scenes, set_scenes) = signal(Vec::<SceneDto>::new());
    let (items, set_items) = signal(Vec::<ContextItemDto>::new());
    let (include_archived, set_include_archived) = signal(false);
    let (skills, set_skills) = signal(Vec::<SkillMetaDto>::new());
    let (ext_skills, set_ext_skills) = signal(Vec::<DiscoveredExternalSkillDto>::new());
    let (vault_items, set_vault_items) = signal(Vec::<VaultItemMetaDto>::new());
    let (audit_events, set_audit_events) = signal(Vec::<AuditEventDto>::new());
    let (vault_prefill_hint, set_vault_prefill_hint) = signal(Option::<String>::None);

    // Overview UX controls
    let (onboarding_dismissed, set_onboarding_dismissed) = signal(false);
    let (show_route_diag, set_show_route_diag) = signal(false);
    let (expanded_advanced, set_expanded_advanced) = signal(HashSet::<String>::new());
    let (confirm_harness_action, set_confirm_harness_action) = signal(Option::<String>::None);

    let (route_harness, set_route_harness) = signal("claude-code".to_string());
    let (route_query, set_route_query) = signal(String::new());
    let (route_result, set_route_result) = signal(Option::<RouteCheckResultDto>::None);

    // Per-harness draft mount selections
    let (harness_drafts, set_harness_drafts) = signal(HashMap::<String, HarnessDraft>::new());

    // Modals: Compiled Context Preview / Add or Edit Custom Harness
    let (preview_modal, set_preview_modal) = signal(Option::<CompiledPreviewDto>::None);
    let (show_adapter_modal, set_show_adapter_modal) = signal(false);
    let (editing_adapter_id, set_editing_adapter_id) = signal(Option::<String>::None);

    // Custom adapter modal form
    let (ad_id, set_ad_id) = signal(String::new());
    let (ad_name, set_ad_name) = signal(String::new());
    let (ad_detect, set_ad_detect) = signal(String::new());
    let (ad_instr, set_ad_instr) = signal(String::new());
    let (ad_skills, set_ad_skills) = signal(String::new());
    let (ad_mcp, set_ad_mcp) = signal(String::new());
    let (ad_fmt, set_ad_fmt) = signal("json".to_string());
    let (ad_key, set_ad_key) = signal("mcpServers.pcontext".to_string());
    let (ad_harvest, set_ad_harvest) = signal(String::new());

    // Settings state
    let (distill_cfg, set_distill_cfg) = signal(DistillSettingsDto::default());
    let (env_key_present, set_env_key_present) = signal(false);

    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    // Parallel, non-waterfall data fetchers
    let fetch_overview = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/overview").send().await {
                if resp.status() == 401 {
                    set_authenticated.set(false);
                    return;
                }
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(h) = v["home"].as_str() {
                        set_home_path.set(h.to_string());
                    }
                    if let Ok(c) = serde_json::from_value::<OverviewCounts>(v["counts"].clone()) {
                        set_counts.set(c);
                    }
                    set_vault_initialized.set(v["vault"]["initialized"].as_bool().unwrap_or(false));
                    let unlocked = v["vault"]["unlocked"].as_bool().unwrap_or(false);
                    set_vault_unlocked.set(unlocked);
                    if unlocked {
                        set_unlock_alert.set(None);
                    }
                    if let Some(m) = v["vault"]["auto_lock_minutes"].as_u64() {
                        set_vault_auto_lock_mins.set(m);
                    }
                    set_auto_reproject.set(v["auto_reproject"].as_bool().unwrap_or(false));
                    if let Ok(oos) =
                        serde_json::from_value::<Vec<String>>(v["out_of_sync_harnesses"].clone())
                    {
                        set_out_of_sync.set(oos);
                    }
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
                                    .or_insert_with(|| HarnessDraft {
                                        scenes: b.scenes.clone(),
                                        vault_policy: b.vault.policy.clone(),
                                        max_tokens: b.projection.max_static_tokens,
                                        write_policy: b.write_policy.clone(),
                                        allowed_scenes_csv: b.vault.allowed_scenes.join(","),
                                        ephemeral_ttl_seconds: b.vault.ephemeral_ttl_seconds,
                                    });
                            }
                        });
                        set_bindings.set(bs);
                    }
                    if let Ok(budgets) = serde_json::from_value::<HashMap<String, TokenBudgetDto>>(
                        v["binding_budgets"].clone(),
                    ) {
                        set_binding_budgets.set(budgets);
                    }
                    if let Ok(ca) =
                        serde_json::from_value::<Vec<AdapterSpecDto>>(v["custom_adapters"].clone())
                    {
                        set_custom_adapters.set(ca);
                    }
                    if let Ok(tpls) = serde_json::from_value::<Vec<AdapterSpecDto>>(
                        v["harness_templates"].clone(),
                    ) {
                        set_harness_templates.set(tpls);
                    }
                }
            }
        });
    };

    let fetch_approvals = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/approvals/pending").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(p) =
                        serde_json::from_value::<Vec<PendingApprovalDto>>(v["pending"].clone())
                    {
                        set_approvals.set(p);
                    }
                }
            }
        });
    };

    let fetch_inbox = move || {
        let show_all = inbox_show_all.get_untracked();
        spawn_local(async move {
            let url = if show_all {
                "/api/inbox?all=true"
            } else {
                "/api/inbox"
            };
            if let Ok(resp) = Request::get(url).send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(c) =
                        serde_json::from_value::<Vec<InboxCandidateDto>>(v["candidates"].clone())
                    {
                        set_inbox.set(c);
                    }
                }
            }
        });
    };

    let fetch_scenes = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/scenes").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(s) = serde_json::from_value::<Vec<SceneDto>>(v["scenes"].clone()) {
                        set_scenes.set(s);
                    }
                }
            }
        });
    };

    let fetch_items = move || {
        let arch = include_archived.get_untracked();
        spawn_local(async move {
            let url = if arch {
                "/api/items?include_archived=true"
            } else {
                "/api/items"
            };
            if let Ok(resp) = Request::get(url).send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(it) =
                        serde_json::from_value::<Vec<ContextItemDto>>(v["items"].clone())
                    {
                        set_items.set(it);
                    }
                }
            }
        });
    };

    let fetch_skills = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/skills").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(sk) = serde_json::from_value::<Vec<SkillMetaDto>>(v["skills"].clone())
                    {
                        set_skills.set(sk);
                    }
                }
            }
        });
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/skills/discover").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(es) = serde_json::from_value::<Vec<DiscoveredExternalSkillDto>>(
                        v["skills"].clone(),
                    ) {
                        set_ext_skills.set(es);
                    }
                }
            }
        });
    };

    let fetch_vault_and_audit = move || {
        spawn_local(async move {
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
        });
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/audit").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(ev) =
                        serde_json::from_value::<Vec<AuditEventDto>>(v["events"].clone())
                    {
                        set_audit_events.set(ev);
                    }
                }
            }
        });
    };

    let fetch_settings = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/settings").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(ds) =
                        serde_json::from_value::<DistillSettingsDto>(v["config"]["distill"].clone())
                    {
                        set_distill_cfg.set(ds);
                    }
                    if let Some(m) = v["config"]["vault_auto_lock_minutes"].as_u64() {
                        set_vault_auto_lock_mins.set(m);
                    }
                    set_auto_reproject
                        .set(v["config"]["auto_reproject"].as_bool().unwrap_or(false));
                    set_env_key_present.set(v["env_key_present"].as_bool().unwrap_or(false));
                }
            }
        });
    };

    // Fast parallel tab-scoped refresh
    let refresh_active = move || {
        fetch_overview();
        fetch_approvals();
        fetch_scenes();
        match active_tab.get_untracked() {
            Tab::Overview => {}
            Tab::Inbox => fetch_inbox(),
            Tab::Assets => {
                fetch_items();
                fetch_skills();
            }
            Tab::AgentFiles => {}
            Tab::Vault => fetch_vault_and_audit(),
            Tab::Settings => fetch_settings(),
        }
    };

    let start_sse_once = move || {
        if sse_started.get_untracked() {
            return;
        }
        set_sse_started.set(true);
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

            let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
                set_sse_connected.set(true);
                if let Some(txt) = ev.data().as_string() {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                        if v["type"].as_str() == Some("vault-unlock-required") {
                            let h = v["harness"].as_str().unwrap_or("agent").to_string();
                            let it = v["item_id"].as_str().unwrap_or("").to_string();
                            let rs = v["reason"].as_str().unwrap_or("").to_string();
                            set_unlock_alert.set(Some((h, it, rs)));
                        }
                    }
                }
                refresh_active();
            });
            let _ =
                es.add_event_listener_with_callback("pcontext", on_msg.as_ref().unchecked_ref());
            on_msg.forget();
            std::mem::forget(es);
        }
    };

    // Check auth on startup
    Effect::new(move |_| {
        spawn_local(async move {
            let ok = match Request::get("/api/auth/status").send().await {
                Ok(resp) => resp
                    .json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v["authenticated"].as_bool())
                    .unwrap_or(false),
                Err(_) => false,
            };
            set_authenticated.set(ok);
            set_auth_checked.set(true);
            if ok {
                start_sse_once();
                fetch_overview();
                fetch_approvals();
                fetch_scenes();
                fetch_inbox();
                fetch_items();
                fetch_skills();
                fetch_vault_and_audit();
                fetch_settings();
            }
        });
    });

    // Lazy load tab data when switching tabs
    Effect::new(move |_| {
        let tab = active_tab.get();
        if !authenticated.get_untracked() {
            return;
        }
        match tab {
            Tab::Overview => fetch_overview(),
            Tab::Inbox => fetch_inbox(),
            Tab::Assets => {
                fetch_scenes();
                fetch_items();
                fetch_skills();
            }
            Tab::AgentFiles => fetch_scenes(),
            Tab::Vault => fetch_vault_and_audit(),
            Tab::Settings => fetch_settings(),
        }
    });

    let open_adapter_modal_for_create = move || {
        set_editing_adapter_id.set(None);
        set_ad_id.set(String::new());
        set_ad_name.set(String::new());
        set_ad_detect.set(String::new());
        set_ad_instr.set(String::new());
        set_ad_skills.set(String::new());
        set_ad_mcp.set(String::new());
        set_ad_fmt.set("json".into());
        set_ad_key.set("mcpServers.pcontext".into());
        set_ad_harvest.set(String::new());
        set_show_adapter_modal.set(true);
    };

    let apply_adapter_spec_to_form = move |spec: AdapterSpecDto, is_edit: bool| {
        set_editing_adapter_id.set(if is_edit { Some(spec.id.clone()) } else { None });
        set_ad_id.set(spec.id);
        set_ad_name.set(spec.display_name);
        set_ad_detect.set(spec.detect_paths.join(", "));
        set_ad_instr.set(spec.instructions.map(|i| i.path).unwrap_or_default());
        set_ad_skills.set(spec.skills.map(|s| s.dir).unwrap_or_default());
        if let Some(mcp) = spec.mcp {
            set_ad_mcp.set(mcp.path);
            set_ad_fmt.set(if mcp.format.is_empty() {
                "json".into()
            } else {
                mcp.format
            });
            set_ad_key.set(if mcp.key_path.is_empty() {
                "mcpServers.pcontext".into()
            } else {
                mcp.key_path
            });
        } else {
            set_ad_mcp.set(String::new());
            set_ad_fmt.set("json".into());
            set_ad_key.set("mcpServers.pcontext".into());
        }
        set_ad_harvest.set(spec.harvest.map(|h| h.globs.join(", ")).unwrap_or_default());
    };

    view! {
        <div>
            // =================================================================
            // SESSION AUTH GATE (Blocks unauthenticated localhost access)
            // =================================================================
            <Show when=move || auth_checked.get() && !authenticated.get()>
                <div class="auth-gate">
                    <div class="row" style="margin-bottom:12px;">
                        <h2 style="margin:0; display:flex; align-items:center; gap:9px;">
                            <span class="brand-mark">"P"</span>
                            {move || t("验证本地控制台会话", "Authenticate PContext Session")}
                        </h2>
                        <button
                            class="lang-toggle"
                            on:click=move |_| set_lang.update(|l| {
                                *l = if *l == Lang::Zh { Lang::En } else { Lang::Zh };
                            })
                        >
                            {move || if lang.get() == Lang::Zh { "EN" } else { "中文" }}
                        </button>
                    </div>
                    <p class="muted" style="margin-bottom:14px;">
                        {move || t(
                            "为防止本机其他进程或 Agent 通过 localhost 直接读取 L0 加密保险库与审批接口，控制台需要一次性会话令牌。",
                            "To prevent local processes or shell agents from accessing your L0 Vault or self-approving JIT requests, PContext requires a per-boot session token."
                        )}
                    </p>
                    <div class="list-item muted" style="font-size:12px; margin-bottom:12px;">
                        {move || t(
                            "推荐方式：运行 `pcontext web` 或从桌面菜单栏点击「Open Web UI in Browser」将自动完成登录；或粘贴 `pcontext daemon` 终端打印的 Session Token：",
                            "Recommended: run `pcontext web` or click 'Open Web UI in Browser' from PContext Desktop tray, or paste the session token printed by `pcontext daemon`:"
                        )}
                    </div>
                    <div class="row-start" style="margin-bottom:10px;">
                        <input
                            type="password"
                            style="flex:1;"
                            placeholder=move || t("粘贴 64 位会话令牌...", "Paste 64-char session token...")
                            prop:value=move || session_token_input.get()
                            on:input=move |ev| set_session_token_input.set(event_target_value(&ev))
                        />
                        <button class="btn" on:click=move |_| {
                            let tok = session_token_input.get();
                            let bad_msg = t("会话令牌无效或已过期，请检查终端输出", "Invalid or expired session token").to_string();
                            spawn_local(async move {
                                let resp = Request::post("/api/auth/session")
                                    .json(&json!({ "token": tok }))
                                    .unwrap()
                                    .send()
                                    .await;
                                if matches!(resp, Ok(r) if r.ok()) {
                                    set_auth_error.set(None);
                                    set_session_token_input.set(String::new());
                                    set_authenticated.set(true);
                                    start_sse_once();
                                    fetch_overview();
                                    fetch_approvals();
                                    fetch_scenes();
                                    fetch_inbox();
                                    fetch_items();
                                    fetch_skills();
                                    fetch_vault_and_audit();
                                    fetch_settings();
                                } else {
                                    set_auth_error.set(Some(bad_msg));
                                }
                            });
                        }>{move || t("进入控制台", "Unlock Console")}</button>
                    </div>
                    <Show when=move || auth_error.get().is_some()>
                        <div class="pill danger">{move || auth_error.get().unwrap_or_default()}</div>
                    </Show>
                </div>
            </Show>

            // =================================================================
            // AUTHENTICATED 6-TAB CONSOLE SHELL
            // =================================================================
            <Show when=move || authenticated.get()>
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
                            <span>{move || t("工作台", "Workspace")}</span>
                            <div class="row-start" style="gap:4px;">
                                <Show when=move || { counts.get().out_of_sync > 0 }>
                                    <span class="pill warn">{move || counts.get().out_of_sync}</span>
                                </Show>
                                <span class="pill accent">{move || counts.get().bindings}</span>
                            </div>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::Inbox { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Inbox)
                        >
                            <span>{move || t("提炼收件箱", "Review Inbox")}</span>
                            <span class=move || { if counts.get().pending_inbox > 0 { "pill warn" } else { "pill" } }>
                                {move || counts.get().pending_inbox}
                            </span>
                        </button>

                        <div class="nav-section">{move || t("个人资产", "Assets")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Assets { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Assets)
                        >
                            <span>{move || t("知识与技能", "Context & Skills")}</span>
                            <span class="pill">{move || counts.get().memories + counts.get().methodologies + counts.get().skills}</span>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::AgentFiles { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::AgentFiles)
                        >
                            <span>{move || t("指令文件", "Agent Files")}</span>
                            <span class="pill ok">"MD"</span>
                        </button>

                        <div class="nav-section">{move || t("安全与系统", "Security & System")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Vault { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Vault)
                        >
                            <span>{move || t("L0 保险库", "L0 Vault")}</span>
                            <span class=move || if vault_unlocked.get() { "pill ok" } else { "pill danger" }>
                                {move || if vault_unlocked.get() { t("已解锁", "Open") } else { t("已锁定", "Locked") }}
                            </span>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::Settings { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Settings)
                        >
                            <span>{move || t("设置", "Settings")}</span>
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
                        // Alert when a Harness requests L0 Vault while it is locked
                        <Show when=move || unlock_alert.get().is_some()>
                            {move || unlock_alert.get().map(|(h, it, rs)| view! {
                                <div class="unlock-alert row">
                                    <div>
                                        <strong>{move || t("有 Agent 正在等待访问 L0 加密保险库（当前已锁定）", "An AI agent requested L0 Vault while locked")}</strong>
                                        <div class="muted" style="margin-top:3px;">
                                            {format!("{h} → {it} ({rs})")}
                                        </div>
                                    </div>
                                    <div class="row-start">
                                        <button class="btn sm" on:click=move |_| {
                                            set_vault_subtab.set(VaultSubTab::Items);
                                            set_active_tab.set(Tab::Vault);
                                        }>{move || t("前往解锁保险库", "Unlock Vault")}</button>
                                        <button class="btn secondary sm" on:click=move |_| set_unlock_alert.set(None)>"×"</button>
                                    </div>
                                </div>
                            })}
                        </Show>

                        // Persistent Live JIT Vault Approval Banner
                        <For
                            each=move || approvals.get()
                            key=|a| a.request_id.clone()
                            children=move |ap| {
                                let req_id_ok = ap.request_id.clone();
                                let req_id_deny = ap.request_id.clone();
                                let has_blob = ap.include_blob;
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
                                            {move || if has_blob {
                                                t(" · + 临时证件图（60秒后自动覆零销毁）", " · + Ephemeral ID file (auto-zeroized in 60s)")
                                            } else {
                                                ""
                                            }}
                                        </div>
                                        <div class="row-start">
                                            <button class="btn ok" on:click=move |_| {
                                                let id = req_id_ok.clone();
                                                let msg = t("已批准本次访问（60s 限时租约）", "Approved once (60s lease)").to_string();
                                                spawn_local(async move {
                                                    let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                        .json(&json!({"approved": true, "ttl_seconds": 60}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    set_toast.set(Some(msg));
                                                    refresh_active();
                                                });
                                            }>{move || t("仅允许本次 (60s)", "Allow Once (60s)")}</button>
                                            <button class="btn danger" on:click=move |_| {
                                                let id = req_id_deny.clone();
                                                let msg = t("已拒绝此次敏感数据访问请求", "Denied vault access request").to_string();
                                                spawn_local(async move {
                                                    let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                        .json(&json!({"approved": false}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    set_toast.set(Some(msg));
                                                    refresh_active();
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

                        // =====================================================
                        // TAB 1: Workspace (Overview & Harnesses)
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::Overview>
                            <div class="section-header">
                                <h2>{move || t("工作台 · Harness 场景挂载", "Workspace · Harness Bindings")}</h2>
                                <div class="row-start">
                                    <button class="btn" on:click=move |_| open_adapter_modal_for_create()>
                                        {move || t("+ 接入新 Harness", "+ Add Harness")}
                                    </button>
                                    <button class="btn secondary" on:click=move |_| set_show_route_diag.update(|v| *v = !*v)>
                                        {move || if show_route_diag.get() { t("收起路由诊断", "Hide Route Check") } else { t("上下文路由诊断", "Route Check") }}
                                    </button>
                                    <button class="btn secondary" on:click=move |_| refresh_active()>
                                        {move || t("刷新", "Refresh")}
                                    </button>
                                </div>
                            </div>

                            // Out-of-Sync Reproject All Banner
                            <Show when=move || !out_of_sync.get().is_empty()>
                                <div class="sync-banner row">
                                    <div>
                                        <strong>
                                            {move || {
                                                let list = out_of_sync.get();
                                                if lang.get() == Lang::Zh {
                                                    format!("检测到 {} 个已挂载 Harness 需要同步最新上下文与 Skills：{}", list.len(), list.join(", "))
                                                } else {
                                                    format!("{} bound harness(es) out of sync with latest context/skills: {}", list.len(), list.join(", "))
                                                }
                                            }}
                                        </strong>
                                        <div class="muted" style="font-size:12px;">
                                            {move || t("可在「设置」中开启变更后自动同步，或点击右侧一键全量重投影。", "Enable auto-reproject in Settings or sync all bound harnesses now.")}
                                        </div>
                                    </div>
                                    <button class="btn ok sm" on:click=move |_| {
                                        let is_zh = lang.get() == Lang::Zh;
                                        spawn_local(async move {
                                            if let Ok(r) = Request::post("/api/harnesses/reproject-all")
                                                .json(&EmptyJson {})
                                                .unwrap()
                                                .send()
                                                .await
                                            {
                                                if let Ok(v) = r.json::<Value>().await {
                                                    let n = v["reprojected"].as_array().map(|a| a.len()).unwrap_or(0);
                                                    let msg = if is_zh {
                                                        format!("已一键同步 {n} 个已挂载 Harness 的指令块与 Skills 软链")
                                                    } else {
                                                        format!("Re-projected {n} bound harness(es)")
                                                    };
                                                    set_toast.set(Some(msg));
                                                }
                                            }
                                            refresh_active();
                                        });
                                    }>{move || t("一键同步全部已挂载 Harness", "Sync All Harnesses")}</button>
                                </div>
                            </Show>

                            // 3-Step Zero-Friction Onboarding Card (shown when no harness is bound yet)
                            <Show when=move || counts.get().bindings == 0 && !onboarding_dismissed.get()>
                                <div class="onboarding-card">
                                    <div class="row">
                                        <div>
                                            <strong style="font-size:15px;">{move || t("3 步快速冷启动 PContext", "Get Started in 3 Steps")}</strong>
                                            <div class="muted">{move || t("无需从零手写规则，直接复用你本机已有的配置与 Skills。", "Reuse your existing rules and skills with zero cold start.")}</div>
                                        </div>
                                        <button class="btn secondary sm" on:click=move |_| set_onboarding_dismissed.set(true)>
                                            {move || t("暂时收起", "Dismiss")}
                                        </button>
                                    </div>
                                    <div class="step-grid">
                                        <div class="step-item">
                                            <div class="row-start"><span class="step-num">"1"</span><strong>{move || t("导入已有规则与 Skills", "Absorb Rules & Skills")}</strong></div>
                                            <div class="muted">{move || t("反向吸收已有 CLAUDE.md / AGENTS.md，并一键批量纳管本机 Skills。", "Absorb existing CLAUDE.md/AGENTS.md and batch-adopt local skills.")}</div>
                                            <div class="row-start">
                                                <button class="btn secondary sm" on:click=move |_| set_active_tab.set(Tab::AgentFiles)>
                                                    {move || t("扫描指令文件", "Scan Agent Files")}
                                                </button>
                                                <button class="btn secondary sm" on:click=move |_| {
                                                    set_assets_subtab.set(AssetsSubTab::Skills);
                                                    set_active_tab.set(Tab::Assets);
                                                }>{move || t("纳管本机 Skills", "Skills Radar")}</button>
                                            </div>
                                        </div>
                                        <div class="step-item">
                                            <div class="row-start"><span class="step-num">"2"</span><strong>{move || t("为 Harness 挂载场景", "Mount Your First Harness")}</strong></div>
                                            <div class="muted">{move || t("在下方卡片勾选场景（如 core + coding），点「预览」确认后点击「挂载」。", "Toggle scenes on any card below, preview the compiled output, then click Attach.")}</div>
                                        </div>
                                        <div class="step-item">
                                            <div class="row-start"><span class="step-num">"3"</span><strong>{move || t("提炼记忆与安全授权", "Distill & Protect Secrets")}</strong></div>
                                            <div class="muted">{move || t("从历史会话自动沉淀方法论，或在 L0 保险库加密保管证件照。", "Harvest lessons into Review Inbox or lock ID docs in L0 Vault.")}</div>
                                            <div class="row-start">
                                                <button class="btn secondary sm" on:click=move |_| set_active_tab.set(Tab::Inbox)>
                                                    {move || t("去提炼收件箱", "Open Inbox")}
                                                </button>
                                                <button class="btn secondary sm" on:click=move |_| set_active_tab.set(Tab::Vault)>
                                                    {move || t("初始化保险库", "Setup Vault")}
                                                </button>
                                            </div>
                                        </div>
                                    </div>
                                </div>
                            </Show>

                            // Clickable Stat Cards
                            <div class="stats-grid">
                                <button class="stat-card clickable" on:click=move |_| set_active_tab.set(Tab::Overview)>
                                    <div class="label">{move || t("已挂载 Harness", "Bound Harnesses")}</div>
                                    <div class="value">{move || counts.get().bindings}</div>
                                </button>
                                <button class="stat-card clickable" on:click=move |_| {
                                    set_assets_subtab.set(AssetsSubTab::Context);
                                    set_active_tab.set(Tab::Assets);
                                }>
                                    <div class="label">{move || t("方法论与记忆", "Rules & Memories")}</div>
                                    <div class="value">{move || counts.get().methodologies + counts.get().memories}</div>
                                </button>
                                <button class="stat-card clickable" on:click=move |_| {
                                    set_assets_subtab.set(AssetsSubTab::Skills);
                                    set_active_tab.set(Tab::Assets);
                                }>
                                    <div class="label">{move || t("Skills 技能", "Skills")}</div>
                                    <div class="value">{move || counts.get().skills}</div>
                                </button>
                                <button class="stat-card clickable" on:click=move |_| {
                                    set_assets_subtab.set(AssetsSubTab::Scenes);
                                    set_active_tab.set(Tab::Assets);
                                }>
                                    <div class="label">{move || t("隔离场景", "Scenes")}</div>
                                    <div class="value">{move || counts.get().scenes}</div>
                                </button>
                                <button class="stat-card clickable" on:click=move |_| set_active_tab.set(Tab::Inbox)>
                                    <div class="label">{move || t("待审提炼", "Pending Inbox")}</div>
                                    <div class="value">{move || counts.get().pending_inbox}</div>
                                </button>
                                <button class="stat-card clickable" on:click=move |_| set_active_tab.set(Tab::Vault)>
                                    <div class="label">{move || t("保险库资产", "Vault Items")}</div>
                                    <div class="value">{move || counts.get().vault_items}</div>
                                </button>
                            </div>

                            // Collapsible Context Route Check Diagnostic
                            <Show when=move || show_route_diag.get()>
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
                                            placeholder=move || t("输入一句模拟任务（如：帮我优化 Rust 错误处理 或 帮我填表）...", "Enter a sample task (e.g. refactor Rust error handling)...")
                                            prop:value=move || route_query.get()
                                            on:input=move |ev| set_route_query.set(event_target_value(&ev))
                                        />
                                        <button class="btn sm" on:click=move |_| {
                                            let h = route_harness.get();
                                            let q = route_query.get();
                                            let err_msg = t("请先将所选 Harness 挂载到至少一个场景后再诊断", "Attach the selected harness to a scene before diagnosing").to_string();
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
                                                    _ => set_toast.set(Some(err_msg)),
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
                                                    {if lang.get() == Lang::Zh {
                                                        format!("命中记忆/方法论 {} 条 · 可用 Skills {} 个", res.matched_items.len(), res.mounted_skills.len())
                                                    } else {
                                                        format!("Matched {} items · {} mounted skills", res.matched_items.len(), res.mounted_skills.len())
                                                    }}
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

                            // Harness Cards Grid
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
                                        let hid_bound_sync = hid.clone();
                                        let hid_bud = hid.clone();
                                        let hid_adv_btn = hid.clone();
                                        let hid_adv_show = hid.clone();
                                        let hid_adv_tok = hid.clone();
                                        let hid_adv_wp = hid.clone();
                                        let hid_adv_as = hid.clone();
                                        let hid_adv_ttl = hid.clone();
                                        let hid_edit_ad = hid.clone();
                                        let hid_del_ad = hid.clone();
                                        let is_custom = h.source == "declarative";
                                        let installed = h.installed;

                                        let get_draft = move |id: &str| -> HarnessDraft {
                                            harness_drafts
                                                .get()
                                                .get(id)
                                                .cloned()
                                                .unwrap_or_default()
                                        };

                                        let detach_ck = format!("detach:{hid}");
                                        let detach_ck_chk = detach_ck.clone();
                                        let detach_ck_set = detach_ck.clone();
                                        let rm_ck = format!("rmad:{hid}");
                                        let rm_ck_chk = rm_ck.clone();
                                        let rm_ck_set = rm_ck.clone();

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
                                                        <span class=if installed { "pill ok" } else { "pill" }>
                                                            {move || if installed { t("已检测", "Detected") } else { t("未安装", "Not Found") }}
                                                        </span>
                                                        <Show when=move || bindings.get().iter().any(|b| b.harness == hid_bound_lbl)>
                                                            {
                                                                let hb = hid_bound_sync.clone();
                                                                move || {
                                                                    let stale = binding_budgets.get().get(&hb).map(|b| b.out_of_sync).unwrap_or(false);
                                                                    if stale {
                                                                        view! { <span class="pill warn">{move || t("待同步", "Out of Sync")}</span> }.into_any()
                                                                    } else {
                                                                        view! { <span class="pill ok">{move || t("已同步", "Synced")}</span> }.into_any()
                                                                    }
                                                                }
                                                            }
                                                        </Show>
                                                    </div>
                                                </div>

                                                <div>
                                                    <div class="muted" style="margin-bottom:5px;">
                                                        {move || t("挂载场景（点击切换）：", "Mounted Scenes (click to toggle):")}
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
                                                                            if get_draft(&hid_c1).scenes.contains(&sc_id_cls) { "chip selected" } else { "chip" }
                                                                        }
                                                                        on:click=move |_| {
                                                                            let sid = sc_id.clone();
                                                                            let hkey = hid_c2.clone();
                                                                            set_harness_drafts.update(|map| {
                                                                                let entry = map.entry(hkey).or_default();
                                                                                if let Some(pos) = entry.scenes.iter().position(|x| x == &sid) {
                                                                                    if entry.scenes.len() > 1 {
                                                                                        entry.scenes.remove(pos);
                                                                                    }
                                                                                } else {
                                                                                    entry.scenes.push(sid);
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
                                                        prop:value=move || get_draft(&hid_vault).vault_policy
                                                        on:change=move |ev| {
                                                            let val = event_target_value(&ev);
                                                            let hkey = hid.clone();
                                                            set_harness_drafts.update(|map| {
                                                                let entry = map.entry(hkey).or_default();
                                                                entry.vault_policy = val;
                                                            });
                                                        }
                                                    >
                                                        <option value="deny">{move || t("deny (完全隔离)", "deny (isolated)")}</option>
                                                        <option value="metadata-only">{move || t("metadata-only (仅目录)", "metadata-only")}</option>
                                                        <option value="ask-each-time">{move || t("ask-each-time (按次弹窗授权)", "ask-each-time (JIT approval)")}</option>
                                                    </select>
                                                </div>

                                                // Accurate Multilingual Token Budget Bar
                                                {move || binding_budgets.get().get(&hid_bud).cloned().map(|bud| {
                                                    let pct = (bud.used * 100).checked_div(bud.max).unwrap_or(0).min(100);
                                                    let cls = if pct >= 90 { "budget-fill danger" } else if pct >= 70 { "budget-fill warn" } else { "budget-fill" };
                                                    let is_zh = lang.get() == Lang::Zh;
                                                    view! {
                                                        <div class="budget-wrap">
                                                            <div class="row muted" style="font-size:11.5px;">
                                                                <span>{if is_zh {
                                                                    format!("静态预算：{} / {} tok ({}%)", bud.used, bud.max, pct)
                                                                } else {
                                                                    format!("Static budget: {} / {} tok ({}%)", bud.used, bud.max, pct)
                                                                }}</span>
                                                                <span>{if is_zh {
                                                                    format!("首屏 {} · MCP按需 {}", bud.included_items, bud.omitted_items)
                                                                } else {
                                                                    format!("Inline {} · MCP {}", bud.included_items, bud.omitted_items)
                                                                }}</span>
                                                            </div>
                                                            <div class="budget-bar">
                                                                <div class=cls style=format!("width:{pct}%;")></div>
                                                            </div>
                                                        </div>
                                                    }
                                                })}

                                                // Expandable Advanced Binding Settings (prevents clobbering!)
                                                <Show when=move || expanded_advanced.get().contains(&hid_adv_show)>
                                                    {
                                                        let hk_tok_v = hid_adv_tok.clone();
                                                        let hk_tok_i = hid_adv_tok.clone();
                                                        let hk_wp_v = hid_adv_wp.clone();
                                                        let hk_wp_i = hid_adv_wp.clone();
                                                        let hk_as_v = hid_adv_as.clone();
                                                        let hk_as_i = hid_adv_as.clone();
                                                        let hk_ttl_v = hid_adv_ttl.clone();
                                                        let hk_ttl_i = hid_adv_ttl.clone();
                                                        view! {
                                                            <div class="advanced-box">
                                                                <div class="form-grid" style="margin-bottom:0;">
                                                                    <div>
                                                                        <div class="muted" style="font-size:11px; margin-bottom:3px;">{move || t("静态 Token 上限", "Max Static Tokens")}</div>
                                                                        <input
                                                                            type="number"
                                                                            style="width:100%;"
                                                                            prop:value=move || get_draft(&hk_tok_v).max_tokens.to_string()
                                                                            on:input=move |ev| {
                                                                                let v: usize = event_target_value(&ev).parse().unwrap_or(2400);
                                                                                set_harness_drafts.update(|m| m.entry(hk_tok_i.clone()).or_default().max_tokens = v);
                                                                            }
                                                                        />
                                                                    </div>
                                                                    <div>
                                                                        <div class="muted" style="font-size:11px; margin-bottom:3px;">{move || t("写入策略 (MCP)", "MCP Write Policy")}</div>
                                                                        <select
                                                                            style="width:100%;"
                                                                            prop:value=move || get_draft(&hk_wp_v).write_policy
                                                                            on:change=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_harness_drafts.update(|m| m.entry(hk_wp_i.clone()).or_default().write_policy = v);
                                                                            }
                                                                        >
                                                                            <option value="propose">{move || t("propose (可提议进收件箱)", "propose (to inbox)")}</option>
                                                                            <option value="read-only">{move || t("read-only (只读)", "read-only")}</option>
                                                                        </select>
                                                                    </div>
                                                                    <div>
                                                                        <div class="muted" style="font-size:11px; margin-bottom:3px;">{move || t("Vault 允许场景 (逗号分隔)", "Vault Allowed Scenes")}</div>
                                                                        <input
                                                                            type="text"
                                                                            style="width:100%;"
                                                                            placeholder="life-admin"
                                                                            prop:value=move || get_draft(&hk_as_v).allowed_scenes_csv
                                                                            on:input=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_harness_drafts.update(|m| m.entry(hk_as_i.clone()).or_default().allowed_scenes_csv = v);
                                                                            }
                                                                        />
                                                                    </div>
                                                                    <div>
                                                                        <div class="muted" style="font-size:11px; margin-bottom:3px;">{move || t("临时文件 TTL (秒)", "Ephemeral TTL (s)")}</div>
                                                                        <input
                                                                            type="number"
                                                                            style="width:100%;"
                                                                            prop:value=move || get_draft(&hk_ttl_v).ephemeral_ttl_seconds.to_string()
                                                                            on:input=move |ev| {
                                                                                let v: u64 = event_target_value(&ev).parse().unwrap_or(60);
                                                                                set_harness_drafts.update(|m| m.entry(hk_ttl_i.clone()).or_default().ephemeral_ttl_seconds = v);
                                                                            }
                                                                        />
                                                                    </div>
                                                                </div>
                                                            </div>
                                                        }
                                                    }
                                                </Show>

                                                <div class="row-start" style="margin-top:4px;">
                                                    <button class="btn sm" on:click=move |_| {
                                                        let id = hid_attach.clone();
                                                        let d = get_draft(&id);
                                                        let allowed: Vec<String> = d.allowed_scenes_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                        let is_zh = lang.get() == Lang::Zh;
                                                        spawn_local(async move {
                                                            let mut body = json!({
                                                                "scenes": d.scenes,
                                                                "vault": d.vault_policy,
                                                                "max_tokens": d.max_tokens,
                                                                "write_policy": d.write_policy,
                                                                "ephemeral_ttl_seconds": d.ephemeral_ttl_seconds
                                                            });
                                                            if !allowed.is_empty() {
                                                                body["allowed_scenes"] = json!(allowed);
                                                            }
                                                            let resp = Request::post(&format!("/api/harnesses/{id}/attach"))
                                                                .json(&body)
                                                                .unwrap()
                                                                .send()
                                                                .await;
                                                            match resp {
                                                                Ok(r) if r.ok() => {
                                                                    let msg = if is_zh { format!("已成功挂载并投影到 '{id}'") } else { format!("Attached & projected '{id}'") };
                                                                    set_toast.set(Some(msg));
                                                                }
                                                                Ok(r) => set_toast.set(Some(format!("HTTP {}", r.status()))),
                                                                Err(e) => set_toast.set(Some(format!("{e}"))),
                                                            }
                                                            refresh_active();
                                                        });
                                                    }>{move || t("挂载 / 同步", "Attach / Sync")}</button>

                                                    <button class="btn secondary sm" on:click=move |_| {
                                                        let id = hid_preview.clone();
                                                        let d = get_draft(&id);
                                                        spawn_local(async move {
                                                            if let Ok(r) = Request::post(&format!("/api/harnesses/{id}/preview"))
                                                                .json(&json!({"scenes": d.scenes, "vault": d.vault_policy, "max_tokens": d.max_tokens}))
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
                                                    }>{move || t("预览", "Preview")}</button>

                                                    <button class="btn secondary sm" on:click=move |_| {
                                                        let hk = hid_adv_btn.clone();
                                                        set_expanded_advanced.update(|s| {
                                                            if !s.remove(&hk) { s.insert(hk); }
                                                        });
                                                    }>{move || t("高级", "Advanced")}</button>

                                                    {move || if confirm_harness_action.get().as_deref() == Some(detach_ck_chk.as_str()) {
                                                        let id = hid_detach.clone();
                                                        let is_zh = lang.get() == Lang::Zh;
                                                        view! {
                                                            <div class="row-start">
                                                                <button class="btn danger sm" on:click=move |_| {
                                                                    let id2 = id.clone();
                                                                    set_confirm_harness_action.set(None);
                                                                    spawn_local(async move {
                                                                        let _ = Request::post(&format!("/api/harnesses/{id2}/detach")).json(&EmptyJson {}).unwrap().send().await;
                                                                        let msg = if is_zh { format!("已从 '{id2}' 干净卸载并回滚") } else { format!("Detached '{id2}' cleanly") };
                                                                        set_toast.set(Some(msg));
                                                                        refresh_active();
                                                                    });
                                                                }>{move || t("确认卸载", "Confirm")}</button>
                                                                <button class="btn secondary sm" on:click=move |_| set_confirm_harness_action.set(None)>
                                                                    {move || t("取消", "Cancel")}
                                                                </button>
                                                            </div>
                                                        }.into_any()
                                                    } else {
                                                        let ck = detach_ck_set.clone();
                                                        view! {
                                                            <button class="btn secondary sm" on:click=move |_| set_confirm_harness_action.set(Some(ck.clone()))>
                                                                {move || t("卸载", "Detach")}
                                                            </button>
                                                        }.into_any()
                                                    }}

                                                    {is_custom.then(|| {
                                                        let id_ed = hid_edit_ad.clone();
                                                        let id_rm = hid_del_ad.clone();
                                                        let r_chk = rm_ck_chk.clone();
                                                        let r_set = rm_ck_set.clone();
                                                        view! {
                                                            <div class="row-start">
                                                                <button class="btn secondary sm" on:click=move |_| {
                                                                    if let Some(spec) = custom_adapters.get().into_iter().find(|a| a.id == id_ed) {
                                                                        apply_adapter_spec_to_form(spec, true);
                                                                        set_show_adapter_modal.set(true);
                                                                    }
                                                                }>{move || t("编辑", "Edit")}</button>

                                                                {move || if confirm_harness_action.get().as_deref() == Some(r_chk.as_str()) {
                                                                    let id = id_rm.clone();
                                                                    let is_zh = lang.get() == Lang::Zh;
                                                                    view! {
                                                                        <button class="btn danger sm" on:click=move |_| {
                                                                            let id2 = id.clone();
                                                                            set_confirm_harness_action.set(None);
                                                                            spawn_local(async move {
                                                                                let _ = Request::delete(&format!("/api/adapters/{id2}")).send().await;
                                                                                let msg = if is_zh { format!("已删除自定义适配器 '{id2}'") } else { format!("Deleted adapter '{id2}'") };
                                                                                set_toast.set(Some(msg));
                                                                                refresh_active();
                                                                            });
                                                                        }>{move || t("确认删适配器", "Confirm Remove")}</button>
                                                                    }.into_any()
                                                                } else {
                                                                    let ck = r_set.clone();
                                                                    view! {
                                                                        <button class="btn danger sm" on:click=move |_| set_confirm_harness_action.set(Some(ck.clone()))>
                                                                            {move || t("删适配器", "Remove")}
                                                                        </button>
                                                                    }.into_any()
                                                                }}
                                                            </div>
                                                        }
                                                    })}
                                                </div>
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </Show>

                        // =====================================================
                        // TAB 2: Review Inbox & Session Distillation
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::Inbox>
                            <div class="section-header">
                                <h2>{move || t("跨 Harness 提炼收件箱", "Review Inbox & Session Distillation")}</h2>
                                <div class="row-start">
                                    <button class="btn" on:click=move |_| {
                                        let is_zh = lang.get() == Lang::Zh;
                                        set_toast.set(Some(t("正在增量扫描所有 Harness 会话并脱敏提炼...", "Harvesting & scrubbing sessions across harnesses...").into()));
                                        spawn_local(async move {
                                            if let Ok(r) = Request::post("/api/sync").json(&json!({"offline_only": true})).unwrap().send().await {
                                                if let Ok(v) = r.json::<Value>().await {
                                                    if let Ok(rep) = serde_json::from_value::<SyncReportDto>(v["report"].clone()) {
                                                        let msg = if is_zh {
                                                            format!("离线同步完成：扫描 {} 个会话，脱敏 {} 处，新增 {} 条待审候选", rep.sessions_scanned, rep.secrets_scrubbed, rep.candidates_queued)
                                                        } else {
                                                            format!("Offline sync: {} sessions, {} secrets scrubbed, {} candidates queued", rep.sessions_scanned, rep.secrets_scrubbed, rep.candidates_queued)
                                                        };
                                                        set_toast.set(Some(msg));
                                                    }
                                                }
                                            }
                                            fetch_inbox();
                                            fetch_overview();
                                        });
                                    }>{move || t("离线增量采集", "Sync (Offline)")}</button>

                                    <button class="btn secondary" on:click=move |_| {
                                        let is_zh = lang.get() == Lang::Zh;
                                        set_toast.set(Some(t("正在调用 LLM 提炼记忆、方法论与 Skill 草案...", "Running LLM distillation (scrubbed locally first)...").into()));
                                        spawn_local(async move {
                                            match Request::post("/api/sync").json(&json!({"offline_only": false})).unwrap().send().await {
                                                Ok(r) if r.ok() => {
                                                    if let Ok(v) = r.json::<Value>().await {
                                                        if let Ok(rep) = serde_json::from_value::<SyncReportDto>(v["report"].clone()) {
                                                            let warn_tail = if let Some(w) = rep.warnings.first() {
                                                                format!(" · ⚠ {w}")
                                                            } else {
                                                                String::new()
                                                            };
                                                            let mode = if rep.used_llm {
                                                                "LLM"
                                                            } else if !rep.llm_configured {
                                                                if is_zh { "已回退离线（未启用 LLM 或缺 Key）" } else { "Fallback offline (LLM unconfigured)" }
                                                            } else {
                                                                if is_zh { "已回退离线" } else { "Fallback offline" }
                                                            };
                                                            let msg = if is_zh {
                                                                format!("同步完成 [{mode}]：扫描 {} 会话，新增 {} 条候选{warn_tail}", rep.sessions_scanned, rep.candidates_queued)
                                                            } else {
                                                                format!("Sync [{mode}]: {} sessions, {} queued{warn_tail}", rep.sessions_scanned, rep.candidates_queued)
                                                            };
                                                            set_toast.set(Some(msg));
                                                        }
                                                    }
                                                }
                                                _ => set_toast.set(Some(if is_zh { "同步请求失败".into() } else { "Sync request failed".into() })),
                                            }
                                            fetch_inbox();
                                            fetch_overview();
                                        });
                                    }>{move || t("LLM 智能提炼", "Sync with LLM")}</button>
                                </div>
                            </div>

                            <div class="card">
                                <div class="row" style="margin-bottom:10px;">
                                    <div class="chips">
                                        <button
                                            class=move || if !inbox_show_all.get() { "chip selected" } else { "chip" }
                                            on:click=move |_| {
                                                set_inbox_show_all.set(false);
                                                set_inbox_selected.set(HashSet::new());
                                                fetch_inbox();
                                            }
                                        >{move || t("仅看待审", "Pending Only")}</button>
                                        <button
                                            class=move || if inbox_show_all.get() { "chip selected" } else { "chip" }
                                            on:click=move |_| {
                                                set_inbox_show_all.set(true);
                                                set_inbox_selected.set(HashSet::new());
                                                fetch_inbox();
                                            }
                                        >{move || t("查看全部历史", "All History")}</button>
                                    </div>

                                    <Show when=move || !inbox_show_all.get() && !inbox.get().is_empty()>
                                        <div class="row-start">
                                            <button class="btn secondary sm" on:click=move |_| {
                                                let all_ids: HashSet<String> = inbox
                                                    .get()
                                                    .into_iter()
                                                    .filter(|c| c.status == "pending" && !c.is_vault_hint && !c.proposed_by.starts_with("scrubber:"))
                                                    .map(|c| c.id)
                                                    .collect();
                                                set_inbox_selected.set(all_ids);
                                            }>{move || t("全选普通候选", "Select All")}</button>
                                            <button class="btn ok sm" on:click=move |_| {
                                                let ids: Vec<String> = inbox_selected.get().into_iter().collect();
                                                if ids.is_empty() { return; }
                                                let is_zh = lang.get() == Lang::Zh;
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::post("/api/inbox/batch")
                                                        .json(&json!({"ids": ids, "action": "approve"}))
                                                        .unwrap()
                                                        .send()
                                                        .await
                                                    {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            let n = v["processed"].as_u64().unwrap_or(0);
                                                            set_toast.set(Some(if is_zh { format!("已批量批准 {n} 条") } else { format!("Approved {n} item(s)") }));
                                                        }
                                                    }
                                                    set_inbox_selected.set(HashSet::new());
                                                    fetch_inbox();
                                                    fetch_overview();
                                                });
                                            }>{move || format!("{} ({})", t("批量批准", "Approve Selected"), inbox_selected.get().len())}</button>
                                            <button class="btn danger sm" on:click=move |_| {
                                                let ids: Vec<String> = inbox_selected.get().into_iter().collect();
                                                if ids.is_empty() { return; }
                                                let is_zh = lang.get() == Lang::Zh;
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::post("/api/inbox/batch")
                                                        .json(&json!({"ids": ids, "action": "dismiss"}))
                                                        .unwrap()
                                                        .send()
                                                        .await
                                                    {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            let n = v["processed"].as_u64().unwrap_or(0);
                                                            set_toast.set(Some(if is_zh { format!("已批量忽略 {n} 条") } else { format!("Dismissed {n} item(s)") }));
                                                        }
                                                    }
                                                    set_inbox_selected.set(HashSet::new());
                                                    fetch_inbox();
                                                    fetch_overview();
                                                });
                                            }>{move || t("批量忽略", "Dismiss Selected")}</button>
                                        </div>
                                    </Show>
                                </div>

                                <Show when=move || inbox.get().is_empty()>
                                    <div class="muted">{move || t("收件箱为空。点击上方「离线增量采集」或「LLM 智能提炼」从各 Harness 自动提取。", "Review Inbox is clear. Click Sync above to harvest across harnesses.")}</div>
                                </Show>

                                <For
                                    each=move || inbox.get()
                                    key=|c| format!("{}:{}", c.id, c.status)
                                    children=move |c| {
                                        let is_pending = c.status == "pending";
                                        let is_hint = c.is_vault_hint || c.proposed_by.starts_with("scrubber:");
                                        let cid = c.id.clone();
                                        let init_draft = InboxEditDraft {
                                            title: c.title.clone(),
                                            body: c.body.clone(),
                                            scenes_csv: c.scenes.join(","),
                                            kind: c.kind.clone(),
                                            priority: c.priority.clone(),
                                            skill_slug: c.skill_name.clone().unwrap_or_default(),
                                        };
                                        let get_ed = move |id: &str, fallback: &InboxEditDraft| {
                                            inbox_edits.get().get(id).cloned().unwrap_or_else(|| fallback.clone())
                                        };

                                        let cid_chk = cid.clone();
                                        let cid_tog = cid.clone();
                                        let cid_app = cid.clone(); let d_app = init_draft.clone();
                                        let cid_sk = cid.clone(); let d_sk = init_draft.clone();
                                        let cid_dis = cid.clone();
                                        let cid_hint = cid.clone(); let body_hint = c.body.clone();
                                        let cid_k = cid.clone(); let d_k = init_draft.clone();
                                        let cid_p = cid.clone(); let d_p = init_draft.clone();
                                        let cid_t = cid.clone(); let d_t = init_draft.clone();
                                        let cid_s = cid.clone(); let d_s = init_draft.clone();
                                        let cid_b = cid.clone(); let d_b = init_draft.clone();

                                        view! {
                                            <div class=if is_hint { "list-item vault-hint-card" } else { "list-item" }>
                                                <div class="row" style="margin-bottom:8px;">
                                                    <div class="row-start">
                                                        {(is_pending && !is_hint).then(|| view! {
                                                            <input
                                                                type="checkbox"
                                                                class="checkbox-input"
                                                                prop:checked=move || inbox_selected.get().contains(&cid_chk)
                                                                on:change=move |_| {
                                                                    let k = cid_tog.clone();
                                                                    set_inbox_selected.update(|s| {
                                                                        if !s.remove(&k) { s.insert(k); }
                                                                    });
                                                                }
                                                            />
                                                        })}
                                                        {if is_hint {
                                                            view! { <span class="pill danger">{move || t("敏感凭证提示 (L0 Vault)", "Vault Secret Hint")}</span> }.into_any()
                                                        } else {
                                                            view! { <span class="pill warn">{c.kind.clone()}</span> }.into_any()
                                                        }}
                                                        <span class="pill">{c.priority.clone()}</span>
                                                        {(!is_pending).then(|| view! { <span class="pill accent">{c.status.clone()}</span> })}
                                                        <Show when=move || c.skill_name.is_some()>
                                                            <span class="pill accent">"Skill"</span>
                                                        </Show>
                                                        <span class="muted mono">{c.proposed_by.clone()}</span>
                                                    </div>

                                                    {is_pending.then(|| view! {
                                                        <div class="row-start">
                                                            {if is_hint {
                                                                let h_id = cid_hint.clone();
                                                                let h_body = body_hint.clone();
                                                                view! {
                                                                    <button class="btn sm" on:click=move |_| {
                                                                        let id = h_id.clone();
                                                                        set_vault_prefill_hint.set(Some(h_body.clone()));
                                                                        set_vault_subtab.set(VaultSubTab::Items);
                                                                        set_active_tab.set(Tab::Vault);
                                                                        spawn_local(async move {
                                                                            let _ = Request::post(&format!("/api/inbox/{id}/dismiss")).json(&EmptyJson {}).unwrap().send().await;
                                                                            fetch_inbox();
                                                                            fetch_overview();
                                                                        });
                                                                    }>{move || t("前往 L0 保险库安全录入", "Store Safely in L0 Vault")}</button>
                                                                }.into_any()
                                                            } else {
                                                                let ca = cid_app.clone(); let da = d_app.clone();
                                                                let cs = cid_sk.clone(); let ds = d_sk.clone();
                                                                view! {
                                                                    <div class="row-start">
                                                                        <button class="btn ok sm" on:click=move |_| {
                                                                            let ed = get_ed(&ca, &da);
                                                                            let scs: Vec<String> = ed.scenes_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                                            let id = ca.clone();
                                                                            let msg = t("已批准写入长期上下文", "Approved into canonical context").to_string();
                                                                            spawn_local(async move {
                                                                                let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                                                    .json(&json!({"title": ed.title, "body": ed.body, "scenes": scs, "kind": ed.kind, "priority": ed.priority}))
                                                                                    .unwrap()
                                                                                    .send()
                                                                                    .await;
                                                                                set_toast.set(Some(msg));
                                                                                fetch_inbox();
                                                                                fetch_overview();
                                                                            });
                                                                        }>{move || t("批准入库", "Approve")}</button>
                                                                        <button class="btn sm" on:click=move |_| {
                                                                            let ed = get_ed(&cs, &ds);
                                                                            let scs: Vec<String> = ed.scenes_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                                            let slug = if ed.skill_slug.trim().is_empty() { ed.title.clone() } else { ed.skill_slug };
                                                                            let id = cs.clone();
                                                                            let msg = t("已沉淀为 L3 Skill 技能包", "Promoted to L3 Skill").to_string();
                                                                            spawn_local(async move {
                                                                                let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                                                    .json(&json!({"title": ed.title, "body": ed.body, "scenes": scs, "promote_as_skill": slug}))
                                                                                    .unwrap()
                                                                                    .send()
                                                                                    .await;
                                                                                set_toast.set(Some(msg));
                                                                                fetch_inbox();
                                                                                fetch_overview();
                                                                            });
                                                                        }>{move || t("沉淀为 Skill", "Save as Skill")}</button>
                                                                    </div>
                                                                }.into_any()
                                                            }}

                                                            <button class="btn danger sm" on:click=move |_| {
                                                                let id = cid_dis.clone();
                                                                spawn_local(async move {
                                                                    let _ = Request::post(&format!("/api/inbox/{id}/dismiss")).json(&EmptyJson {}).unwrap().send().await;
                                                                    fetch_inbox();
                                                                    fetch_overview();
                                                                });
                                                            }>{move || t("忽略", "Dismiss")}</button>
                                                        </div>
                                                    })}
                                                </div>

                                                {if is_pending && !is_hint {
                                                    view! {
                                                        <div>
                                                            <div class="form-grid">
                                                                <select
                                                                    prop:value={
                                                                        let id = cid_k.clone(); let fb = d_k.clone();
                                                                        move || get_ed(&id, &fb).kind
                                                                    }
                                                                    on:change={
                                                                        let id = cid_k.clone(); let fb = d_k.clone();
                                                                        move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            set_inbox_edits.update(|m| { m.entry(id.clone()).or_insert_with(|| fb.clone()).kind = v; });
                                                                        }
                                                                    }
                                                                >
                                                                    <option value="methodology">{move || t("L2 方法论", "Methodology")}</option>
                                                                    <option value="memory">{move || t("L1 记忆", "Memory")}</option>
                                                                </select>
                                                                <select
                                                                    prop:value={
                                                                        let id = cid_p.clone(); let fb = d_p.clone();
                                                                        move || get_ed(&id, &fb).priority
                                                                    }
                                                                    on:change={
                                                                        let id = cid_p.clone(); let fb = d_p.clone();
                                                                        move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            set_inbox_edits.update(|m| { m.entry(id.clone()).or_insert_with(|| fb.clone()).priority = v; });
                                                                        }
                                                                    }
                                                                >
                                                                    <option value="critical">"Critical"</option>
                                                                    <option value="high">"High"</option>
                                                                    <option value="normal">"Normal"</option>
                                                                    <option value="low">"Low"</option>
                                                                </select>
                                                                <input
                                                                    type="text"
                                                                    prop:value={
                                                                        let id = cid_t.clone(); let fb = d_t.clone();
                                                                        move || get_ed(&id, &fb).title
                                                                    }
                                                                    on:input={
                                                                        let id = cid_t.clone(); let fb = d_t.clone();
                                                                        move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            set_inbox_edits.update(|m| { m.entry(id.clone()).or_insert_with(|| fb.clone()).title = v; });
                                                                        }
                                                                    }
                                                                />
                                                                <input
                                                                    type="text"
                                                                    placeholder="scenes: coding,core"
                                                                    prop:value={
                                                                        let id = cid_s.clone(); let fb = d_s.clone();
                                                                        move || get_ed(&id, &fb).scenes_csv
                                                                    }
                                                                    on:input={
                                                                        let id = cid_s.clone(); let fb = d_s.clone();
                                                                        move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            set_inbox_edits.update(|m| { m.entry(id.clone()).or_insert_with(|| fb.clone()).scenes_csv = v; });
                                                                        }
                                                                    }
                                                                />
                                                            </div>
                                                            <textarea
                                                                rows="2"
                                                                style="width:100%;"
                                                                prop:value={
                                                                    let id = cid_b.clone(); let fb = d_b.clone();
                                                                    move || get_ed(&id, &fb).body
                                                                }
                                                                on:input={
                                                                    let id = cid_b.clone(); let fb = d_b.clone();
                                                                    move |ev| {
                                                                        let v = event_target_value(&ev);
                                                                        set_inbox_edits.update(|m| { m.entry(id.clone()).or_insert_with(|| fb.clone()).body = v; });
                                                                    }
                                                                }
                                                            ></textarea>
                                                        </div>
                                                    }.into_any()
                                                } else {
                                                    view! {
                                                        <div>
                                                            <strong>{c.title.clone()}</strong>
                                                            <div class="muted" style="margin-top:3px;">{c.body.clone()}</div>
                                                        </div>
                                                    }.into_any()
                                                }}
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </Show>

                        // =====================================================
                        // TAB 3: Unified Context & Skills Assets (3 Subtabs)
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::Assets>
                            <AssetsView
                                lang=lang
                                subtab=assets_subtab
                                set_subtab=set_assets_subtab
                                scenes=scenes
                                items=items
                                include_archived=include_archived
                                set_include_archived=set_include_archived
                                skills=skills
                                ext_skills=ext_skills
                                set_toast=set_toast
                                on_hub_changed=Callback::new(move |_| refresh_active())
                            />
                        </Show>

                        // =====================================================
                        // TAB 4: Agent Files Workbench
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::AgentFiles>
                            <AgentFilesView
                                lang=lang
                                scenes=scenes
                                set_toast=set_toast
                                on_hub_changed=Callback::new(move |_| refresh_active())
                            />
                        </Show>

                        // =====================================================
                        // TAB 5: L0 Encrypted Vault & Audit Trail (2 Subtabs)
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::Vault>
                            <VaultView
                                lang=lang
                                subtab=vault_subtab
                                set_subtab=set_vault_subtab
                                vault_initialized=vault_initialized
                                vault_unlocked=vault_unlocked
                                auto_lock_minutes=vault_auto_lock_mins
                                vault_items=vault_items
                                audit_events=audit_events
                                prefill_hint=vault_prefill_hint
                                set_prefill_hint=set_vault_prefill_hint
                                set_toast=set_toast
                                on_hub_changed=Callback::new(move |_| refresh_active())
                            />
                        </Show>

                        // =====================================================
                        // TAB 6: Settings (Distiller, Auto-Sync, Security)
                        // =====================================================
                        <Show when=move || active_tab.get() == Tab::Settings>
                            <div class="section-header">
                                <h2>{move || t("系统设置 · 提炼引擎与安全策略", "Settings · Distiller & Security")}</h2>
                            </div>

                            <div class="card">
                                <div class="row" style="margin-bottom:10px;">
                                    <h3 style="margin:0;">{move || t("LLM 自动提炼引擎（支持 DeepSeek / OpenAI / Magpie / Ollama）", "LLM Distiller Provider")}</h3>
                                    <div class="row-start">
                                        <button class="btn secondary sm" on:click=move |_| {
                                            set_distill_cfg.update(|c| {
                                                c.enabled = true;
                                                c.base_url = "https://api.deepseek.com/v1".into();
                                                c.model = "deepseek-chat".into();
                                                c.api_key_env = "DEEPSEEK_API_KEY".into();
                                            });
                                        }>"DeepSeek"</button>
                                        <button class="btn secondary sm" on:click=move |_| {
                                            set_distill_cfg.update(|c| {
                                                c.enabled = true;
                                                c.base_url = "http://127.0.0.1:3425/v1".into();
                                                c.model = "deepseek-chat".into();
                                                c.api_key_env = String::new();
                                            });
                                        }>"Magpie Gateway"</button>
                                        <button class="btn secondary sm" on:click=move |_| {
                                            set_distill_cfg.update(|c| {
                                                c.enabled = true;
                                                c.base_url = "http://127.0.0.1:11434/v1".into();
                                                c.model = "qwen2.5:7b".into();
                                                c.api_key_env = String::new();
                                            });
                                        }>"Ollama Local"</button>
                                    </div>
                                </div>

                                <div class="form-grid">
                                    <input
                                        type="text"
                                        placeholder=move || t("Base URL (OpenAI 兼容)", "Base URL (OpenAI-compatible)")
                                        prop:value=move || distill_cfg.get().base_url
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            set_distill_cfg.update(|c| c.base_url = v);
                                        }
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("Model (如 deepseek-chat)", "Model (e.g. deepseek-chat)")
                                        prop:value=move || distill_cfg.get().model
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            set_distill_cfg.update(|c| c.model = v);
                                        }
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("API Key 环境变量名（本地网关可留空）", "API Key env var (blank for local gateway)")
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
                                        <option value="0">{move || t("后台自动采集：关闭", "Auto-sync: Off")}</option>
                                        <option value="15">{move || t("后台自动采集：每 15 分钟", "Auto-sync: Every 15 min")}</option>
                                        <option value="30">{move || t("后台自动采集：每 30 分钟", "Auto-sync: Every 30 min")}</option>
                                        <option value="60">{move || t("后台自动采集：每 60 分钟", "Auto-sync: Every 60 min")}</option>
                                    </select>
                                </div>

                                <div class="row">
                                    <div class="row-start">
                                        <label class="row-start" style="cursor:pointer;">
                                            <input
                                                type="checkbox"
                                                class="checkbox-input"
                                                prop:checked=move || distill_cfg.get().enabled
                                                on:change=move |_| set_distill_cfg.update(|c| c.enabled = !c.enabled)
                                            />
                                            <span>{move || t("启用 LLM 提炼（始终先在本地完成敏感信息脱敏）", "Enable LLM distillation (always scrubbed locally first)")}</span>
                                        </label>
                                        <span class=move || if env_key_present.get() { "pill ok" } else { "pill" }>
                                            {move || if env_key_present.get() { t("环境变量密钥已就绪", "Env Key Ready") } else { t("未检测到环境变量密钥", "No Env Key") }}
                                        </span>
                                    </div>
                                    <button class="btn secondary sm" on:click=move |_| {
                                        let cfg = distill_cfg.get();
                                        let is_zh = lang.get() == Lang::Zh;
                                        set_toast.set(Some(t("正在测试 LLM 连通性...", "Testing LLM connection...").into()));
                                        spawn_local(async move {
                                            match Request::post("/api/settings/test-llm")
                                                .json(&json!({"distill": cfg}))
                                                .unwrap()
                                                .send()
                                                .await
                                            {
                                                Ok(r) if r.ok() => {
                                                    let reply = r.json::<Value>().await.ok().and_then(|v| v["reply"].as_str().map(String::from)).unwrap_or_else(|| "OK".into());
                                                    set_toast.set(Some(if is_zh { format!("LLM 连通成功，响应：{reply}") } else { format!("LLM reachable: {reply}") }));
                                                }
                                                Ok(r) => {
                                                    let err = r.json::<Value>().await.ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| "Error".into());
                                                    set_toast.set(Some(if is_zh { format!("LLM 连接失败：{err}") } else { format!("LLM test failed: {err}") }));
                                                }
                                                Err(e) => set_toast.set(Some(format!("{e}"))),
                                            }
                                        });
                                    }>{move || t("测试 LLM 连通性", "Test LLM Connection")}</button>
                                </div>
                            </div>

                            <div class="card">
                                <h3>{move || t("同步自动化与 L0 安全锁", "Projection Automation & Vault Security")}</h3>
                                <div class="form-grid">
                                    <div>
                                        <div class="muted" style="margin-bottom:5px;">{move || t("L0 保险库空闲自动锁定", "L0 Vault Idle Auto-Lock")}</div>
                                        <select
                                            style="width:100%;"
                                            prop:value=move || vault_auto_lock_mins.get().to_string()
                                            on:change=move |ev| set_vault_auto_lock_mins.set(event_target_value(&ev).parse().unwrap_or(15))
                                        >
                                            <option value="5">{move || t("空闲 5 分钟后自动锁定", "Auto-lock after 5 min")}</option>
                                            <option value="15">{move || t("空闲 15 分钟后自动锁定（推荐）", "Auto-lock after 15 min (Recommended)")}</option>
                                            <option value="30">{move || t("空闲 30 分钟后自动锁定", "Auto-lock after 30 min")}</option>
                                            <option value="60">{move || t("空闲 60 分钟后自动锁定", "Auto-lock after 60 min")}</option>
                                            <option value="0">{move || t("关闭自动锁定（仅手动锁定）", "Disabled (Manual lock only)")}</option>
                                        </select>
                                    </div>
                                    <div style="display:flex; align-items:flex-end;">
                                        <label class="row-start" style="cursor:pointer;">
                                            <input
                                                type="checkbox"
                                                class="checkbox-input"
                                                prop:checked=move || auto_reproject.get()
                                                on:change=move |_| set_auto_reproject.update(|v| *v = !*v)
                                            />
                                            <span>{move || t("上下文 / Skills 变更后自动同步到所有已挂载 Harness", "Auto-reproject all bound harnesses on context/skill edits")}</span>
                                        </label>
                                    </div>
                                </div>

                                <div class="row" style="margin-top:12px;">
                                    <span class="muted">{move || t("审计日志已归入「L0 保险库 → 访问审计日志」页签。", "Vault audit logs live under L0 Vault → Access Audit Log.")}</span>
                                    <button class="btn" on:click=move |_| {
                                        let cfg = distill_cfg.get();
                                        let lock_m = vault_auto_lock_mins.get();
                                        let auto_rp = auto_reproject.get();
                                        let msg = t("全部设置已保存到 pcontext.toml", "Settings saved to pcontext.toml").to_string();
                                        spawn_local(async move {
                                            let _ = Request::post("/api/settings")
                                                .json(&json!({
                                                    "distill": cfg,
                                                    "vault_auto_lock_minutes": lock_m,
                                                    "auto_reproject": auto_rp
                                                }))
                                                .unwrap()
                                                .send()
                                                .await;
                                            set_toast.set(Some(msg));
                                            refresh_active();
                                        });
                                    }>{move || t("保存全部设置", "Save Settings")}</button>
                                </div>
                            </div>
                        </Show>
                    </main>

                    // =========================================================
                    // MODAL 1: Live Compiled Context Dry-Run Preview
                    // =========================================================
                    <Show when=move || preview_modal.get().is_some()>
                        {move || preview_modal.get().map(|pv| view! {
                            <div class="modal-backdrop" on:click=move |_| set_preview_modal.set(None)>
                                <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                    <div class="row" style="margin-bottom:10px;">
                                        <h3 style="margin:0;">{format!("{} · {}", t("编译预览", "Compiled Preview"), pv.harness)}</h3>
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

                    // =========================================================
                    // MODAL 2: Add / Edit Custom Harness (`adapter.toml`) + 1-Click Presets
                    // =========================================================
                    <Show when=move || show_adapter_modal.get()>
                        <div class="modal-backdrop" on:click=move |_| set_show_adapter_modal.set(false)>
                            <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                <div class="row" style="margin-bottom:12px;">
                                    <h3 style="margin:0;">
                                        {move || if let Some(eid) = editing_adapter_id.get() {
                                            format!("{} · {eid}", t("编辑自定义 Harness 适配器", "Edit Custom Adapter"))
                                        } else {
                                            t("接入新 AI Harness（支持主流工具一键预设）", "Onboard New Harness (1-Click Presets)").to_string()
                                        }}
                                    </h3>
                                    <button class="btn secondary sm" on:click=move |_| set_show_adapter_modal.set(false)>"×"</button>
                                </div>

                                // 1-Click Popular Harness Presets
                                <Show when=move || editing_adapter_id.get().is_none()>
                                    <div class="preset-bar">
                                        <span class="muted">{move || t("一键预设：", "Presets:")}</span>
                                        <For
                                            each=move || harness_templates.get()
                                            key=|tpl| tpl.id.clone()
                                            children=move |tpl| {
                                                let tpl_click = tpl.clone();
                                                view! {
                                                    <button class="chip" on:click=move |_| apply_adapter_spec_to_form(tpl_click.clone(), false)>
                                                        {tpl.display_name}
                                                    </button>
                                                }
                                            }
                                        />
                                    </div>
                                </Show>

                                <div class="form-grid">
                                    <input
                                        type="text"
                                        placeholder=move || t("Harness ID（如 cursor / windsurf）", "Harness ID (e.g. cursor)")
                                        prop:disabled=move || editing_adapter_id.get().is_some()
                                        prop:value=move || ad_id.get()
                                        on:input=move |ev| set_ad_id.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("显示名称（如 Cursor Agent）", "Display Name")
                                        prop:value=move || ad_name.get()
                                        on:input=move |ev| set_ad_name.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("检测目录（如 ~/.cursor）", "Detect paths (e.g. ~/.cursor)")
                                        prop:value=move || ad_detect.get()
                                        on:input=move |ev| set_ad_detect.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("指令文件（如 ~/.cursor/AGENTS.md）", "Instructions file path")
                                        prop:value=move || ad_instr.get()
                                        on:input=move |ev| set_ad_instr.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("Skills 目录（如 ~/.cursor/skills）", "Skills directory")
                                        prop:value=move || ad_skills.get()
                                        on:input=move |ev| set_ad_skills.set(event_target_value(&ev))
                                    />
                                    <input
                                        type="text"
                                        placeholder=move || t("MCP 配置文件（如 ~/.cursor/mcp.json）", "MCP config file path")
                                        prop:value=move || ad_mcp.get()
                                        on:input=move |ev| set_ad_mcp.set(event_target_value(&ev))
                                    />
                                    <select prop:value=move || ad_fmt.get() on:change=move |ev| set_ad_fmt.set(event_target_value(&ev))>
                                        <option value="json">"MCP Format: JSON"</option>
                                        <option value="toml">"MCP Format: TOML"</option>
                                        <option value="yaml">"MCP Format: YAML"</option>
                                    </select>
                                    <input
                                        type="text"
                                        placeholder=move || t("MCP 键路径（如 mcpServers.pcontext）", "MCP key path (e.g. mcpServers.pcontext)")
                                        prop:value=move || ad_key.get()
                                        on:input=move |ev| set_ad_key.set(event_target_value(&ev))
                                    />
                                </div>
                                <input
                                    type="text"
                                    style="width:100%; margin-bottom:10px;"
                                    placeholder=move || t("可选：会话日志采集 Glob（逗号分隔，如 ~/.cursor/sessions/**/*.jsonl）", "Optional: session harvest globs (comma-separated)")
                                    prop:value=move || ad_harvest.get()
                                    on:input=move |ev| set_ad_harvest.set(event_target_value(&ev))
                                />
                                <div class="row" style="margin-top:8px;">
                                    <span class="muted">{move || t("保存到 ~/.pcontext/adapters/<id>.toml，立即支持场景挂载。", "Saved to ~/.pcontext/adapters/<id>.toml and immediately mountable.")}</span>
                                    <button class="btn" on:click=move |_| {
                                        let edit_id = editing_adapter_id.get();
                                        let id = ad_id.get();
                                        let name = ad_name.get();
                                        let detect = ad_detect.get();
                                        let instr = ad_instr.get();
                                        let skills = ad_skills.get();
                                        let mcp = ad_mcp.get();
                                        let fmt = ad_fmt.get();
                                        let key = ad_key.get();
                                        let harvest = ad_harvest.get();
                                        let ok_msg = t("Harness 适配器已保存", "Harness adapter saved").to_string();
                                        let err_msg = t("保存失败，请检查小写 ID 格式", "Failed; verify lowercase ID").to_string();
                                        spawn_local(async move {
                                            let detect_paths: Vec<String> = detect.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                            let harvest_globs: Vec<String> = harvest.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                            let payload = json!({
                                                "id": id,
                                                "display_name": name,
                                                "detect_paths": detect_paths,
                                                "instructions_path": instr,
                                                "skills_dir": skills,
                                                "mcp_path": mcp,
                                                "mcp_format": fmt,
                                                "mcp_key_path": key,
                                                "harvest_globs": harvest_globs
                                            });
                                            let resp = if let Some(eid) = edit_id {
                                                Request::put(&format!("/api/adapters/{eid}")).json(&payload).unwrap().send().await
                                            } else {
                                                Request::post("/api/adapters").json(&payload).unwrap().send().await
                                            };
                                            if matches!(resp, Ok(r) if r.ok()) {
                                                set_show_adapter_modal.set(false);
                                                set_toast.set(Some(ok_msg));
                                            } else {
                                                set_toast.set(Some(err_msg));
                                            }
                                            refresh_active();
                                        });
                                    }>{move || t("保存适配器", "Save Adapter")}</button>
                                </div>
                            </div>
                        </div>
                    </Show>
                </div>
            </Show>
        </div>
    }
}
