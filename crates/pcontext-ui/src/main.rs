mod agent_files_view;
mod api;
mod assets_view;
mod i18n;
mod icons;
mod vault_view;

use std::collections::{HashMap, HashSet};

use agent_files_view::AgentFilesView;
use api::*;
use assets_view::{AssetsSubTab, AssetsView};
use gloo_net::http::Request;
use i18n::Lang;
use icons::*;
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

fn harness_avatar_meta(id: &str) -> (&'static str, &'static str) {
    match id {
        "claude-code" => ("C", "harness-avatar claude"),
        "codex" => ("X", "harness-avatar codex"),
        "antigravity" => ("A", "harness-avatar antigravity"),
        "dsh" => ("D", "harness-avatar dsh"),
        _ => ("✦", "harness-avatar custom"),
    }
}

fn vault_policy_badge(policy: &str, lang: Lang) -> &'static str {
    match policy {
        "ask-each-time" => lang.t("JIT 弹窗审批", "JIT Approval"),
        "metadata-only" => lang.t("仅可见目录", "Metadata Only"),
        _ => lang.t("保险库隔离", "Vault Isolated"),
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (lang, set_lang) = signal(Lang::Zh);
    let (light_theme, set_light_theme) = signal(false);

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
    let (inbox_expanded_edit, set_inbox_expanded_edit) = signal(Option::<String>::None);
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
    let (config_harness_modal, set_config_harness_modal) = signal(Option::<(String, String)>::None); // (id, display_name)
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

    let get_draft = move |id: &str| -> HarnessDraft {
        harness_drafts.get().get(id).cloned().unwrap_or_default()
    };

    let run_attach_harness = move |id: String| {
        let d = get_draft(&id);
        let allowed: Vec<String> = d
            .allowed_scenes_csv
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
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
                    let msg = if is_zh {
                        format!("已同步上下文到 {id}")
                    } else {
                        format!("Synced context to {id}")
                    };
                    set_toast.set(Some(msg));
                }
                Ok(r) => set_toast.set(Some(format!("HTTP {}", r.status()))),
                Err(e) => set_toast.set(Some(format!("{e}"))),
            }
            refresh_active();
        });
    };

    let run_preview_harness = move |id: String| {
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
    };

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
        <div class=move || if light_theme.get() { "app-root theme-light" } else { "app-root" }>
            // =================================================================
            // SESSION AUTH GATE
            // =================================================================
            <Show when=move || auth_checked.get() && !authenticated.get()>
                <div class="auth-gate">
                    <div class="row" style="margin-bottom:14px;">
                        <div class="brand-logo">
                            <span class="brand-mark">"P"</span>
                            <h2 class="brand-title" style="font-size:17px;">
                                {move || t("验证本地控制台会话", "Authenticate PContext Session")}
                            </h2>
                        </div>
                        <button
                            class="icon-btn"
                            on:click=move |_| set_lang.update(|l| {
                                *l = if *l == Lang::Zh { Lang::En } else { Lang::Zh };
                            })
                        >
                            {move || if lang.get() == Lang::Zh { "EN" } else { "中文" }}
                        </button>
                    </div>
                    <p class="muted" style="margin:0 0 14px;">
                        {move || t(
                            "为防止本机其他进程或 Agent 直接读取 L0 保险库或自审批请求，本地控制台需要一次性会话令牌。",
                            "PContext protects local vault and approval APIs with a per-boot session token."
                        )}
                    </p>
                    <div class="subtle" style="margin-bottom:14px;">
                        {move || t(
                            "运行 `pcontext web` 或从菜单栏点击「Open Web UI」会自动登录；也可粘贴 `pcontext daemon` 输出的令牌：",
                            "Run `pcontext web` or use the menu bar tray for 1-click sign-in, or paste the daemon session token:"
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
                            let bad_msg = t("会话令牌无效或已过期", "Invalid or expired session token").to_string();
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
                        }>{move || t("进入控制台", "Continue")}</button>
                    </div>
                    <Show when=move || auth_error.get().is_some()>
                        <span class="pill danger">{move || auth_error.get().unwrap_or_default()}</span>
                    </Show>
                </div>
            </Show>

            // =================================================================
            // MAIN AUTHENTICATED CONSOLE
            // =================================================================
            <Show when=move || authenticated.get()>
                <div class="app-shell">
                    // Refined Sidebar
                    <aside class="sidebar">
                        <div class="brand">
                            <div class="brand-top">
                                <div class="brand-logo">
                                    <span class="brand-mark">"P"</span>
                                    <h1 class="brand-title">"PContext"</h1>
                                </div>
                                <div class="row-start" style="gap:4px;">
                                    <button
                                        class="icon-btn"
                                        title="Toggle Theme"
                                        on:click=move |_| set_light_theme.update(|v| *v = !*v)
                                    >
                                        {move || if light_theme.get() { icon_moon().into_any() } else { icon_sun().into_any() }}
                                    </button>
                                    <button
                                        class="icon-btn"
                                        on:click=move |_| set_lang.update(|l| {
                                            *l = if *l == Lang::Zh { Lang::En } else { Lang::Zh };
                                        })
                                    >
                                        {move || if lang.get() == Lang::Zh { "EN" } else { "中" }}
                                    </button>
                                </div>
                            </div>
                            <div class="brand-sub">{move || t("个人 AI 上下文中枢", "Personal Context Hub")}</div>
                        </div>

                        <div class="nav-section">{move || t("工作台", "Workspace")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Overview { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Overview)
                        >
                            <span class="nav-btn-left">
                                {icon_grid()}
                                <span>{move || t("工具与挂载", "Workspace")}</span>
                            </span>
                            <div class="row-start" style="gap:4px;">
                                <Show when=move || { counts.get().out_of_sync > 0 }>
                                    <span class="pill warn">{move || counts.get().out_of_sync}</span>
                                </Show>
                                <span class="pill">{move || counts.get().bindings}</span>
                            </div>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::Inbox { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Inbox)
                        >
                            <span class="nav-btn-left">
                                {icon_inbox()}
                                <span>{move || t("提炼收件箱", "Review Inbox")}</span>
                            </span>
                            <span class=move || { if counts.get().pending_inbox > 0 { "pill warn" } else { "pill" } }>
                                {move || counts.get().pending_inbox}
                            </span>
                        </button>

                        <div class="nav-section">{move || t("资产", "Assets")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Assets { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Assets)
                        >
                            <span class="nav-btn-left">
                                {icon_layers()}
                                <span>{move || t("知识与技能", "Context & Skills")}</span>
                            </span>
                            <span class="pill">{move || counts.get().memories + counts.get().methodologies + counts.get().skills}</span>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::AgentFiles { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::AgentFiles)
                        >
                            <span class="nav-btn-left">
                                {icon_file_code()}
                                <span>{move || t("指令文件", "Agent Files")}</span>
                            </span>
                        </button>

                        <div class="nav-section">{move || t("安全与系统", "Security")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Vault { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Vault)
                        >
                            <span class="nav-btn-left">
                                {icon_shield()}
                                <span>{move || t("L0 保险库", "L0 Vault")}</span>
                            </span>
                            <span class=move || if vault_unlocked.get() { "pill ok" } else { "pill" }>
                                {move || if vault_unlocked.get() { t("已解锁", "Open") } else { t("锁定", "Locked") }}
                            </span>
                        </button>

                        <button
                            class=move || if active_tab.get() == Tab::Settings { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Settings)
                        >
                            <span class="nav-btn-left">
                                {icon_sliders()}
                                <span>{move || t("设置", "Settings")}</span>
                            </span>
                        </button>

                        <div class="sidebar-footer">
                            <div class="live-indicator">
                                <span class=move || if sse_connected.get() { "dot" } else { "dot offline" }></span>
                                <span>
                                    {move || if sse_connected.get() {
                                        t("本地服务运行中", "Daemon Connected")
                                    } else {
                                        t("正在重连...", "Reconnecting...")
                                    }}
                                </span>
                            </div>
                            <div class="subtle mono" style="word-break:break-all; font-size:10.5px;">
                                {move || home_path.get()}
                            </div>
                        </div>
                    </aside>

                    // Centered Main Viewport
                    <div class="main-wrap">
                        <main class="main">
                            // Vault Unlock Required Alert
                            <Show when=move || unlock_alert.get().is_some()>
                                {move || unlock_alert.get().map(|(h, it, rs)| view! {
                                    <div class="unlock-alert row">
                                        <div>
                                            <strong>{move || t("有 AI 工具正在等待访问 L0 保险库（当前已锁定）", "An AI agent requested L0 Vault while locked")}</strong>
                                            <div class="muted" style="margin-top:2px;">{format!("{h} → {it} ({rs})")}</div>
                                        </div>
                                        <div class="row-start">
                                            <button class="btn sm" on:click=move |_| {
                                                set_vault_subtab.set(VaultSubTab::Items);
                                                set_active_tab.set(Tab::Vault);
                                            }>{move || t("前往解锁", "Unlock Vault")}</button>
                                            <button class="btn ghost sm" on:click=move |_| set_unlock_alert.set(None)>"×"</button>
                                        </div>
                                    </div>
                                })}
                            </Show>

                            // Live JIT Vault Approval Request
                            <For
                                each=move || approvals.get()
                                key=|a| a.request_id.clone()
                                children=move |ap| {
                                    let req_id_ok = ap.request_id.clone();
                                    let req_id_deny = ap.request_id.clone();
                                    let has_blob = ap.include_blob;
                                    view! {
                                        <div class="approval-banner">
                                            <h3>{move || t("敏感资料即时授权请求（JIT Approval）", "Just-in-Time Vault Approval Required")}</h3>
                                            <div style="margin-bottom:6px;">
                                                <strong>{ap.harness.clone()}</strong>
                                                " ("<span class="mono">{ap.scene.clone()}</span>") → "
                                                <strong>{ap.item_label.clone()}</strong>
                                                " "<span class="subtle mono">{ap.item_id.clone()}</span>
                                            </div>
                                            <div class="muted" style="margin-bottom:12px;">
                                                {move || t("用途：", "Reason: ")} {ap.reason.clone()}
                                                " · " {move || t("字段：", "Fields: ")}
                                                {if ap.fields.is_empty() { "-".to_string() } else { ap.fields.join(", ") }}
                                                {move || if has_blob {
                                                    t(" · 含临时证件文件（60秒自动销毁）", " · + Ephemeral file (auto-wiped in 60s)")
                                                } else {
                                                    ""
                                                }}
                                            </div>
                                            <div class="row-start">
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let id = req_id_ok.clone();
                                                    let msg = t("已批准本次访问（60 秒限时有效）", "Approved once (60s lease)").to_string();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                            .json(&json!({"approved": true, "ttl_seconds": 60}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        set_toast.set(Some(msg));
                                                        refresh_active();
                                                    });
                                                }>{move || t("允许本次 (60s)", "Allow Once (60s)")}</button>
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let id = req_id_deny.clone();
                                                    let msg = t("已拒绝此次访问请求", "Request denied").to_string();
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

                            // =================================================
                            // TAB 1: WORKSPACE (Clean, Action-Oriented)
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Overview>
                                <div class="page-header">
                                    <div>
                                        <h2 class="page-title">{move || t("工具与挂载", "Workspace")}</h2>
                                        <div class="page-desc">
                                            {move || t(
                                                "为本机每个 AI 工具按场景精准投影规则、Skills 与作用域 MCP，保持上下文精炼与安全隔离。",
                                                "Project scene-scoped rules, skills, and MCP servers into each AI harness with strict isolation."
                                            )}
                                        </div>
                                    </div>
                                    <div class="row-start">
                                        <button class="btn secondary sm" on:click=move |_| set_show_route_diag.update(|v| *v = !*v)>
                                            {icon_search()}
                                            <span>{move || if show_route_diag.get() { t("收起诊断", "Hide Diagnostic") } else { t("路由诊断", "Route Check") }}</span>
                                        </button>
                                        <button class="btn secondary sm" on:click=move |_| refresh_active()>
                                            {icon_refresh()}
                                            <span>{move || t("刷新", "Refresh")}</span>
                                        </button>
                                        <button class="btn sm" on:click=move |_| open_adapter_modal_for_create()>
                                            {icon_plus()}
                                            <span>{move || t("接入新工具", "Add Harness")}</span>
                                        </button>
                                    </div>
                                </div>

                                // Out-of-Sync Reproject Banner
                                <Show when=move || !out_of_sync.get().is_empty()>
                                    <div class="sync-banner row">
                                        <div>
                                            <strong>
                                                {move || {
                                                    let list = out_of_sync.get();
                                                    if lang.get() == Lang::Zh {
                                                        format!("{} 个已接入工具待同步最新内容：{}", list.len(), list.join(", "))
                                                    } else {
                                                        format!("{} harness(es) out of sync: {}", list.len(), list.join(", "))
                                                    }
                                                }}
                                            </strong>
                                            <div class="subtle">
                                                {move || t("上下文或 Skills 已更新，点击同步以刷新对应配置文件。", "Context or skills changed; sync to update projected configs.")}
                                            </div>
                                        </div>
                                        <button class="btn sm" on:click=move |_| {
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
                                                        set_toast.set(Some(if is_zh {
                                                            format!("已同步 {n} 个工具的上下文与 Skills")
                                                        } else {
                                                            format!("Synced {n} harness(es)")
                                                        }));
                                                    }
                                                }
                                                refresh_active();
                                            });
                                        }>{move || t("一键全部同步", "Sync All")}</button>
                                    </div>
                                </Show>

                                // Compact 5-cell Metric Strip (Zero visual bloat)
                                <div class="metric-strip">
                                    <button class="metric-cell" on:click=move |_| set_active_tab.set(Tab::Overview)>
                                        <div class="metric-label">{move || t("已接入工具", "Bound Harnesses")}</div>
                                        <div class="metric-val">{move || counts.get().bindings}</div>
                                    </button>
                                    <button class="metric-cell" on:click=move |_| {
                                        set_assets_subtab.set(AssetsSubTab::Context);
                                        set_active_tab.set(Tab::Assets);
                                    }>
                                        <div class="metric-label">{move || t("规则与记忆", "Rules & Memories")}</div>
                                        <div class="metric-val">{move || counts.get().methodologies + counts.get().memories}</div>
                                    </button>
                                    <button class="metric-cell" on:click=move |_| {
                                        set_assets_subtab.set(AssetsSubTab::Skills);
                                        set_active_tab.set(Tab::Assets);
                                    }>
                                        <div class="metric-label">{move || t("Skills 技能", "Skills")}</div>
                                        <div class="metric-val">{move || counts.get().skills}</div>
                                    </button>
                                    <button class="metric-cell" on:click=move |_| {
                                        set_assets_subtab.set(AssetsSubTab::Scenes);
                                        set_active_tab.set(Tab::Assets);
                                    }>
                                        <div class="metric-label">{move || t("隔离场景", "Scenes")}</div>
                                        <div class="metric-val">{move || counts.get().scenes}</div>
                                    </button>
                                    <button class="metric-cell" on:click=move |_| set_active_tab.set(Tab::Inbox)>
                                        <div class="metric-label">{move || t("待审提炼", "Pending Inbox")}</div>
                                        <div class="metric-val">{move || counts.get().pending_inbox}</div>
                                    </button>
                                </div>

                                // Calm 3-Step Onboarding Banner (Only shown when bindings == 0)
                                <Show when=move || counts.get().bindings == 0 && !onboarding_dismissed.get()>
                                    <div class="onboarding-banner">
                                        <div class="row">
                                            <div class="row-start">
                                                {icon_sparkles()}
                                                <strong style="font-size:14px;">{move || t("快速上手：3 步完成个人上下文中枢配置", "Quick Start: 3 Steps to Unify Your Context")}</strong>
                                            </div>
                                            <button class="btn ghost xs" on:click=move |_| set_onboarding_dismissed.set(true)>
                                                {move || t("收起", "Dismiss")}
                                            </button>
                                        </div>
                                        <div class="step-row">
                                            <div class="step-card">
                                                <div class="row-start"><span class="step-badge">"1"</span><strong>{move || t("接管现有规则与技能", "Import Existing Assets")}</strong></div>
                                                <div class="subtle">{move || t("直接吸收已有的 CLAUDE.md / AGENTS.md，并批量纳管本机 Skills。", "Absorb existing rules and batch-adopt local skills.")}</div>
                                                <div class="row-start" style="margin-top:4px;">
                                                    <button class="btn secondary xs" on:click=move |_| set_active_tab.set(Tab::AgentFiles)>
                                                        {move || t("指令文件", "Agent Files")}
                                                    </button>
                                                    <button class="btn secondary xs" on:click=move |_| {
                                                        set_assets_subtab.set(AssetsSubTab::Skills);
                                                        set_active_tab.set(Tab::Assets);
                                                    }>{move || t("纳管 Skills", "Skills Radar")}</button>
                                                </div>
                                            </div>
                                            <div class="step-card">
                                                <div class="row-start"><span class="step-badge">"2"</span><strong>{move || t("接入你的主力 AI 工具", "Attach a Harness")}</strong></div>
                                                <div class="subtle">{move || t("在下方任一工具卡片勾选场景，点击「接入此工具」即可无损投影。", "Pick scenes on any card below and click Attach.")}</div>
                                            </div>
                                            <div class="step-card">
                                                <div class="row-start"><span class="step-badge">"3"</span><strong>{move || t("沉淀经验与守护隐私", "Distill & Protect")}</strong></div>
                                                <div class="subtle">{move || t("从历史会话自动提炼方法论，或启用 L0 保险库保管敏感身份资料。", "Harvest lessons into Inbox or initialize L0 Vault.")}</div>
                                                <div class="row-start" style="margin-top:4px;">
                                                    <button class="btn secondary xs" on:click=move |_| set_active_tab.set(Tab::Inbox)>
                                                        {move || t("去提炼", "Inbox")}
                                                    </button>
                                                    <button class="btn secondary xs" on:click=move |_| set_active_tab.set(Tab::Vault)>
                                                        {move || t("保险库", "L0 Vault")}
                                                    </button>
                                                </div>
                                            </div>
                                        </div>
                                    </div>
                                </Show>

                                // Collapsible Route Check Panel
                                <Show when=move || show_route_diag.get()>
                                    <div class="card">
                                        <h3>{move || t("上下文路由诊断器", "Context Route Diagnostic")}</h3>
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
                                            <div class="search-box">
                                                {icon_search()}
                                                <input
                                                    type="text"
                                                    placeholder=move || t("输入一句模拟任务，测试命中的场景、规则与 Skills...", "Enter a sample task to test matched rules & skills...")
                                                    prop:value=move || route_query.get()
                                                    on:input=move |ev| set_route_query.set(event_target_value(&ev))
                                                />
                                            </div>
                                            <button class="btn sm" on:click=move |_| {
                                                let h = route_harness.get();
                                                let q = route_query.get();
                                                let err_msg = t("请先将该工具接入到至少一个场景后再诊断", "Attach this harness to a scene first").to_string();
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
                                            }>{move || t("运行诊断", "Run Check")}</button>
                                        </div>
                                        <Show when=move || route_result.get().is_some()>
                                            {move || route_result.get().map(|res| view! {
                                                <div style="border-top:1px solid var(--border-subtle); padding-top:12px;">
                                                    <div class="row-start" style="margin-bottom:8px;">
                                                        <span class="pill accent">{format!("Scenes: {}", res.resolved_scenes.join(" → "))}</span>
                                                        <span class="pill ok">{format!("{} / {} tok", res.token_budget.used, res.token_budget.max)}</span>
                                                        <span class="pill">{format!("Vault: {}", res.vault_policy)}</span>
                                                    </div>
                                                    {res.matched_items.into_iter().map(|hit| view! {
                                                        <div class="list-row" style="padding:8px 0;">
                                                            <div>
                                                                <span class="pill">{hit.kind}</span>
                                                                " "<strong>{hit.title}</strong>
                                                                <div class="subtle" style="margin-top:2px;">{hit.snippet}</div>
                                                            </div>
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

                                // Clean 2-Column Harness Grid (Progressive Disclosure!)
                                <div class="harness-grid">
                                    <For
                                        each=move || harnesses.get()
                                        key=|h| h.id.clone()
                                        children=move |h| {
                                            let hid = h.id.clone();
                                            let dname = h.display_name.clone();
                                            let (av_letter, av_cls) = harness_avatar_meta(&hid);
                                            let is_custom = h.source == "declarative";
                                            let installed = h.installed;

                                            let hid_cls = hid.clone();
                                            let hid_status = hid.clone();
                                            let hid_chip = hid.clone();
                                            let hid_bud = hid.clone();
                                            let hid_bound_act = hid.clone();
                                            let hid_cfg = hid.clone();
                                            let dname_cfg = dname.clone();
                                            let hid_prev = hid.clone();
                                            let hid_att = hid.clone();
                                            let hid_det = hid.clone();
                                            let hid_ed_ad = hid.clone();
                                            let hid_rm_ad = hid.clone();

                                            let det_ck = format!("det:{hid}");
                                            let det_ck_chk = det_ck.clone();
                                            let det_ck_set = det_ck.clone();
                                            let rm_ck = format!("rm:{hid}");
                                            let rm_ck_chk = rm_ck.clone();
                                            let rm_ck_set = rm_ck.clone();

                                            view! {
                                                <div class=move || {
                                                    if bindings.get().iter().any(|b| b.harness == hid_cls) {
                                                        "harness-card attached"
                                                    } else {
                                                        "harness-card"
                                                    }
                                                }>
                                                    // Card Header: Brand Avatar + Name + Crisp Status Pill
                                                    <div class="row">
                                                        <div class="row-start" style="gap:11px;">
                                                            <span class=av_cls>{av_letter}</span>
                                                            <div>
                                                                <div style="font-weight:600; font-size:14px; line-height:1.25;">{dname.clone()}</div>
                                                                <div class="subtle mono" style="margin-top:2px;">{hid.clone()}</div>
                                                            </div>
                                                        </div>
                                                        <div class="row-start" style="gap:6px;">
                                                            {move || {
                                                                let bound = bindings.get().iter().find(|b| b.harness == hid_status).cloned();
                                                                if let Some(b) = bound {
                                                                    let stale = binding_budgets.get().get(&hid_status).map(|bd| bd.out_of_sync).unwrap_or(false);
                                                                    let vp = b.vault.policy.clone();
                                                                    view! {
                                                                        <div class="row-start" style="gap:5px;">
                                                                            <span class="pill">{vault_policy_badge(&vp, lang.get())}</span>
                                                                            {if stale {
                                                                                view! { <span class="pill warn">{move || t("待同步", "Out of Sync")}</span> }.into_any()
                                                                            } else {
                                                                                view! { <span class="pill ok">{move || t("已同步", "Synced")}</span> }.into_any()
                                                                            }}
                                                                        </div>
                                                                    }.into_any()
                                                                } else if installed {
                                                                    view! { <span class="pill ok">{move || t("本机已检测", "Detected")}</span> }.into_any()
                                                                } else {
                                                                    view! { <span class="pill">{move || t("未检测到", "Not Installed")}</span> }.into_any()
                                                                }
                                                            }}
                                                        </div>
                                                    </div>

                                                    // Interactive Scene Chips (Clean 1-row control)
                                                    <div>
                                                        <div class="subtle" style="margin-bottom:6px;">
                                                            {move || t("选择投影场景", "Projected Scenes")}
                                                        </div>
                                                        <div class="chips">
                                                            <For
                                                                each=move || scenes.get()
                                                                key=|s| s.id.clone()
                                                                children=move |sc| {
                                                                    let sc_id = sc.id.clone();
                                                                    let sc_id_cls = sc_id.clone();
                                                                    let hc1 = hid_chip.clone();
                                                                    let hc2 = hid_chip.clone();
                                                                    view! {
                                                                        <button
                                                                            class=move || {
                                                                                if get_draft(&hc1).scenes.contains(&sc_id_cls) { "chip selected" } else { "chip" }
                                                                            }
                                                                            on:click=move |_| {
                                                                                let sid = sc_id.clone();
                                                                                let hkey = hc2.clone();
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

                                                    // Token Budget Bar (Only shown when attached!)
                                                    {move || binding_budgets.get().get(&hid_bud).cloned().map(|bud| {
                                                        let pct = (bud.used * 100).checked_div(bud.max).unwrap_or(0).min(100);
                                                        let cls = if pct >= 90 { "budget-fill danger" } else if pct >= 70 { "budget-fill warn" } else { "budget-fill" };
                                                        let is_zh = lang.get() == Lang::Zh;
                                                        view! {
                                                            <div>
                                                                <div class="row subtle" style="font-size:11.5px;">
                                                                    <span>{if is_zh {
                                                                        format!("静态 Token 占用：{} / {} ({}%)", bud.used, bud.max, pct)
                                                                    } else {
                                                                        format!("Static budget: {} / {} tok ({}%)", bud.used, bud.max, pct)
                                                                    }}</span>
                                                                    <span>{if is_zh {
                                                                        format!("首屏 {} · 按需 {}", bud.included_items, bud.omitted_items)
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

                                                    // Clean Footer Actions (Adapts cleanly between Unattached vs Attached!)
                                                    <div class="harness-footer">
                                                        {move || {
                                                            let is_bound = bindings.get().iter().any(|b| b.harness == hid_bound_act);
                                                            let is_stale = binding_budgets.get().get(&hid_bound_act).map(|b| b.out_of_sync).unwrap_or(false);
                                                            let id_a = hid_att.clone();
                                                            let id_c = hid_cfg.clone();
                                                            let dn_c = dname_cfg.clone();
                                                            let id_p = hid_prev.clone();
                                                            let id_d = hid_det.clone();
                                                            let dck_chk = det_ck_chk.clone();
                                                            let dck_set = det_ck_set.clone();

                                                            view! {
                                                                <div class="row" style="width:100%;">
                                                                    <div class="row-start" style="gap:6px;">
                                                                        {if !is_bound {
                                                                            view! {
                                                                                <button class="btn sm" on:click=move |_| run_attach_harness(id_a.clone())>
                                                                                    {move || t("接入此工具", "Attach")}
                                                                                </button>
                                                                            }.into_any()
                                                                        } else if is_stale {
                                                                            view! {
                                                                                <button class="btn sm" on:click=move |_| run_attach_harness(id_a.clone())>
                                                                                    {move || t("同步更新", "Sync Update")}
                                                                                </button>
                                                                            }.into_any()
                                                                        } else {
                                                                            view! {
                                                                                <button class="btn secondary sm" on:click=move |_| run_attach_harness(id_a.clone())>
                                                                                    {move || t("重新同步", "Resync")}
                                                                                </button>
                                                                            }.into_any()
                                                                        }}

                                                                        <button class="btn secondary sm" on:click=move |_| {
                                                                            set_config_harness_modal.set(Some((id_c.clone(), dn_c.clone())));
                                                                        }>{move || t("配置", "Configure")}</button>

                                                                        <button class="btn ghost sm" on:click=move |_| run_preview_harness(id_p.clone())>
                                                                            {move || t("预览", "Preview")}
                                                                        </button>
                                                                    </div>

                                                                    <div class="row-start" style="gap:5px;">
                                                                        {is_bound.then(|| view! {
                                                                            {move || if confirm_harness_action.get().as_deref() == Some(dck_chk.as_str()) {
                                                                                let id_rm = id_d.clone();
                                                                                let is_zh = lang.get() == Lang::Zh;
                                                                                view! {
                                                                                    <div class="row-start" style="gap:4px;">
                                                                                        <button class="btn danger xs" on:click=move |_| {
                                                                                            let target = id_rm.clone();
                                                                                            set_confirm_harness_action.set(None);
                                                                                            spawn_local(async move {
                                                                                                let _ = Request::post(&format!("/api/harnesses/{target}/detach")).json(&EmptyJson {}).unwrap().send().await;
                                                                                                set_toast.set(Some(if is_zh { format!("已干净断开并回滚 {target}") } else { format!("Detached {target}") }));
                                                                                                refresh_active();
                                                                                            });
                                                                                        }>{move || t("确认断开", "Confirm")}</button>
                                                                                        <button class="btn ghost xs" on:click=move |_| set_confirm_harness_action.set(None)>
                                                                                            {move || t("取消", "Cancel")}
                                                                                        </button>
                                                                                    </div>
                                                                                }.into_any()
                                                                            } else {
                                                                                let ck = dck_set.clone();
                                                                                view! {
                                                                                    <button class="btn ghost xs" on:click=move |_| set_confirm_harness_action.set(Some(ck.clone()))>
                                                                                        {move || t("断开", "Detach")}
                                                                                    </button>
                                                                                }.into_any()
                                                                            }}
                                                                        })}

                                                                        {is_custom.then(|| {
                                                                            let ie = hid_ed_ad.clone();
                                                                            let ir = hid_rm_ad.clone();
                                                                            let rc = rm_ck_chk.clone();
                                                                            let rs = rm_ck_set.clone();
                                                                            view! {
                                                                                <div class="row-start" style="gap:4px;">
                                                                                    <button class="btn ghost xs" on:click=move |_| {
                                                                                        if let Some(spec) = custom_adapters.get().into_iter().find(|a| a.id == ie) {
                                                                                            apply_adapter_spec_to_form(spec, true);
                                                                                            set_show_adapter_modal.set(true);
                                                                                        }
                                                                                    }>{move || t("改适配器", "Edit")}</button>
                                                                                    {move || if confirm_harness_action.get().as_deref() == Some(rc.as_str()) {
                                                                                        let target = ir.clone();
                                                                                        let is_zh = lang.get() == Lang::Zh;
                                                                                        view! {
                                                                                            <button class="btn danger xs" on:click=move |_| {
                                                                                                let tid = target.clone();
                                                                                                set_confirm_harness_action.set(None);
                                                                                                spawn_local(async move {
                                                                                                    let _ = Request::delete(&format!("/api/adapters/{tid}")).send().await;
                                                                                                    set_toast.set(Some(if is_zh { format!("已移除适配器 {tid}") } else { format!("Removed adapter {tid}") }));
                                                                                                    refresh_active();
                                                                                                });
                                                                                            }>{move || t("确认移除", "Remove")}</button>
                                                                                        }.into_any()
                                                                                    } else {
                                                                                        let ck = rs.clone();
                                                                                        view! {
                                                                                            <button class="btn ghost xs" on:click=move |_| set_confirm_harness_action.set(Some(ck.clone()))>
                                                                                                {move || t("移除", "Remove")}
                                                                                            </button>
                                                                                        }.into_any()
                                                                                    }}
                                                                                </div>
                                                                            }
                                                                        })}
                                                                    </div>
                                                                </div>
                                                            }
                                                        }}
                                                    </div>
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </Show>

                            // =================================================
                            // TAB 2: REVIEW INBOX (Clean Scan-First Inbox!)
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Inbox>
                                <div class="page-header">
                                    <div>
                                        <h2 class="page-title">{move || t("提炼收件箱", "Review Inbox")}</h2>
                                        <div class="page-desc">
                                            {move || t(
                                                "跨工具增量采集会话并自动脱敏，经你审阅后才正式入库，防止幻觉与脏数据污染个人上下文。",
                                                "Incrementally harvest & scrub sessions across harnesses; nothing enters your canonical memory without review."
                                            )}
                                        </div>
                                    </div>
                                    <div class="row-start">
                                        <button class="btn secondary sm" on:click=move |_| {
                                            let is_zh = lang.get() == Lang::Zh;
                                            set_toast.set(Some(t("正在离线扫描并脱敏提炼...", "Harvesting & scrubbing sessions offline...").into()));
                                            spawn_local(async move {
                                                if let Ok(r) = Request::post("/api/sync").json(&json!({"offline_only": true})).unwrap().send().await {
                                                    if let Ok(v) = r.json::<Value>().await {
                                                        if let Ok(rep) = serde_json::from_value::<SyncReportDto>(v["report"].clone()) {
                                                            set_toast.set(Some(if is_zh {
                                                                format!("离线采集完成：扫描 {} 会话，脱敏 {} 处，新增 {} 条候选", rep.sessions_scanned, rep.secrets_scrubbed, rep.candidates_queued)
                                                            } else {
                                                                format!("Offline sync: {} sessions, {} scrubbed, {} queued", rep.sessions_scanned, rep.secrets_scrubbed, rep.candidates_queued)
                                                            }));
                                                        }
                                                    }
                                                }
                                                fetch_inbox();
                                                fetch_overview();
                                            });
                                        }>{move || t("离线采集", "Sync Offline")}</button>

                                        <button class="btn sm" on:click=move |_| {
                                            let is_zh = lang.get() == Lang::Zh;
                                            set_toast.set(Some(t("正在运行 LLM 智能提炼（本地先脱敏）...", "Running LLM distillation (scrubbed locally first)...").into()));
                                            spawn_local(async move {
                                                match Request::post("/api/sync").json(&json!({"offline_only": false})).unwrap().send().await {
                                                    Ok(r) if r.ok() => {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            if let Ok(rep) = serde_json::from_value::<SyncReportDto>(v["report"].clone()) {
                                                                let warn_tail = rep.warnings.first().map(|w| format!(" · ⚠ {w}")).unwrap_or_default();
                                                                let mode = if rep.used_llm {
                                                                    "LLM"
                                                                } else if !rep.llm_configured {
                                                                    if is_zh { "已回退离线（未启用 LLM 或缺 Key）" } else { "Fallback offline (unconfigured)" }
                                                                } else {
                                                                    if is_zh { "已回退离线" } else { "Fallback offline" }
                                                                };
                                                                set_toast.set(Some(if is_zh {
                                                                    format!("提炼完成 [{mode}]：扫描 {} 会话，新增 {} 条{warn_tail}", rep.sessions_scanned, rep.candidates_queued)
                                                                } else {
                                                                    format!("Sync [{mode}]: {} sessions, {} queued{warn_tail}", rep.sessions_scanned, rep.candidates_queued)
                                                                }));
                                                            }
                                                        }
                                                    }
                                                    _ => set_toast.set(Some(if is_zh { "提炼请求失败".into() } else { "Sync failed".into() })),
                                                }
                                                fetch_inbox();
                                                fetch_overview();
                                            });
                                        }>
                                            {icon_sparkles()}
                                            <span>{move || t("LLM 智能提炼", "Distill with LLM")}</span>
                                        </button>
                                    </div>
                                </div>

                                <div class="row" style="margin-bottom:14px;">
                                    <div class="segmented" style="margin-bottom:0;">
                                        <button
                                            class=move || if !inbox_show_all.get() { "seg-btn active" } else { "seg-btn" }
                                            on:click=move |_| {
                                                set_inbox_show_all.set(false);
                                                set_inbox_selected.set(HashSet::new());
                                                fetch_inbox();
                                            }
                                        >{move || t("待审阅", "Pending")}</button>
                                        <button
                                            class=move || if inbox_show_all.get() { "seg-btn active" } else { "seg-btn" }
                                            on:click=move |_| {
                                                set_inbox_show_all.set(true);
                                                set_inbox_selected.set(HashSet::new());
                                                fetch_inbox();
                                            }
                                        >{move || t("全部历史", "History")}</button>
                                    </div>

                                    <Show when=move || !inbox_show_all.get() && !inbox.get().is_empty()>
                                        <div class="row-start">
                                            <button class="btn ghost sm" on:click=move |_| {
                                                let all_ids: HashSet<String> = inbox
                                                    .get()
                                                    .into_iter()
                                                    .filter(|c| c.status == "pending" && !c.is_vault_hint && !c.proposed_by.starts_with("scrubber:"))
                                                    .map(|c| c.id)
                                                    .collect();
                                                set_inbox_selected.set(all_ids);
                                            }>{move || t("全选", "Select All")}</button>
                                            <Show when=move || !inbox_selected.get().is_empty()>
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let ids: Vec<String> = inbox_selected.get().into_iter().collect();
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
                                                }>{move || format!("{} ({})", t("批量批准", "Approve"), inbox_selected.get().len())}</button>
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let ids: Vec<String> = inbox_selected.get().into_iter().collect();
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
                                                }>{move || t("批量忽略", "Dismiss")}</button>
                                            </Show>
                                        </div>
                                    </Show>
                                </div>

                                <div class="card card-flush">
                                    <Show when=move || inbox.get().is_empty()>
                                        <div class="empty-state">
                                            <div class="empty-icon">{icon_inbox()}</div>
                                            <div class="empty-title">{move || t("收件箱已清空", "Inbox Zero")}</div>
                                            <div class="empty-sub">
                                                {move || t(
                                                    "点击右上角「离线采集」或「LLM 智能提炼」，从 Claude Code、Codex、Antigravity 与 dsh 历史会话中提取可复用的规则与记忆。",
                                                    "Click Sync Offline or Distill with LLM above to harvest reusable lessons from your recent AI sessions."
                                                )}
                                            </div>
                                        </div>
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
                                            let get_ed = move |id: &str, fb: &InboxEditDraft| {
                                                inbox_edits.get().get(id).cloned().unwrap_or_else(|| fb.clone())
                                            };

                                            let cid_chk = cid.clone();
                                            let cid_tog = cid.clone();
                                            let cid_exp_btn = cid.clone();
                                            let cid_exp_chk = cid.clone();
                                            let cid_app = cid.clone(); let d_app = init_draft.clone();
                                            let cid_sk = cid.clone(); let d_sk = init_draft.clone();
                                            let cid_dis = cid.clone();
                                            let cid_hint = cid.clone(); let body_hint = c.body.clone();

                                            view! {
                                                <div class=if is_hint { "list-row vault-hint-row" } else { "list-row" } style="flex-direction:column; gap:10px;">
                                                    <div class="row" style="width:100%; align-items:flex-start;">
                                                        <div class="list-row-left">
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
                                                            <div class="list-row-body">
                                                                <div class="row-start" style="gap:6px; margin-bottom:4px;">
                                                                    {if is_hint {
                                                                        view! { <span class="pill warn">{move || t("敏感凭证提示", "Vault Hint")}</span> }.into_any()
                                                                    } else {
                                                                        let k = c.kind.clone();
                                                                        view! { <span class="pill accent">{k}</span> }.into_any()
                                                                    }}
                                                                    <span class="pill">{c.priority.clone()}</span>
                                                                    {(!is_pending).then(|| view! { <span class="pill ok">{c.status.clone()}</span> })}
                                                                    <strong style="font-size:13.5px;">{c.title.clone()}</strong>
                                                                </div>
                                                                <div class="muted clamp-2">{c.body.clone()}</div>
                                                                <div class="subtle mono" style="margin-top:5px;">
                                                                    {format!("[{}] · {}", c.scenes.join(", "), c.proposed_by)}
                                                                </div>
                                                            </div>
                                                        </div>

                                                        {is_pending.then(|| view! {
                                                            <div class="list-row-actions">
                                                                {if is_hint {
                                                                    let hid = cid_hint.clone();
                                                                    let hbody = body_hint.clone();
                                                                    view! {
                                                                        <button class="btn sm" on:click=move |_| {
                                                                            let id = hid.clone();
                                                                            set_vault_prefill_hint.set(Some(hbody.clone()));
                                                                            set_vault_subtab.set(VaultSubTab::Items);
                                                                            set_active_tab.set(Tab::Vault);
                                                                            spawn_local(async move {
                                                                                let _ = Request::post(&format!("/api/inbox/{id}/dismiss")).json(&EmptyJson {}).unwrap().send().await;
                                                                                fetch_inbox();
                                                                                fetch_overview();
                                                                            });
                                                                        }>{move || t("存入保险库", "Save in Vault")}</button>
                                                                    }.into_any()
                                                                } else {
                                                                    let ca = cid_app.clone(); let da = d_app.clone();
                                                                    let cs = cid_sk.clone(); let ds = d_sk.clone();
                                                                    let ce = cid_exp_btn.clone();
                                                                    view! {
                                                                        <div class="row-start" style="gap:5px;">
                                                                            <button class="btn ok xs" on:click=move |_| {
                                                                                let ed = get_ed(&ca, &da);
                                                                                let scs: Vec<String> = ed.scenes_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                                                let id = ca.clone();
                                                                                let msg = t("已批准入库", "Approved").to_string();
                                                                                spawn_local(async move {
                                                                                    let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                                                        .json(&json!({"title": ed.title, "body": ed.body, "scenes": scs, "kind": ed.kind, "priority": ed.priority}))
                                                                                        .unwrap()
                                                                                        .send()
                                                                                        .await;
                                                                                    set_inbox_expanded_edit.set(None);
                                                                                    set_toast.set(Some(msg));
                                                                                    fetch_inbox();
                                                                                    fetch_overview();
                                                                                });
                                                                            }>{move || t("批准", "Approve")}</button>
                                                                            <button class="btn secondary xs" on:click=move |_| {
                                                                                let target = ce.clone();
                                                                                set_inbox_expanded_edit.update(|cur| {
                                                                                    if cur.as_deref() == Some(target.as_str()) {
                                                                                        *cur = None;
                                                                                    } else {
                                                                                        *cur = Some(target);
                                                                                    }
                                                                                });
                                                                            }>{move || t("编辑", "Edit")}</button>
                                                                            <button class="btn ghost xs" on:click=move |_| {
                                                                                let ed = get_ed(&cs, &ds);
                                                                                let scs: Vec<String> = ed.scenes_csv.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                                                                let slug = if ed.skill_slug.trim().is_empty() { ed.title.clone() } else { ed.skill_slug };
                                                                                let id = cs.clone();
                                                                                let msg = t("已沉淀为 Skill", "Saved as Skill").to_string();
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
                                                                            }>{move || t("存为 Skill", "As Skill")}</button>
                                                                        </div>
                                                                    }.into_any()
                                                                }}
                                                                <button class="btn ghost xs" on:click=move |_| {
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

                                                    // On-Demand Inline Editor (Collapsed by default!)
                                                    <Show when=move || inbox_expanded_edit.get().as_deref() == Some(cid_exp_chk.as_str())>
                                                        {
                                                            let id_k = cid.clone(); let fb_k = init_draft.clone();
                                                            let id_p = cid.clone(); let fb_p = init_draft.clone();
                                                            let id_t = cid.clone(); let fb_t = init_draft.clone();
                                                            let id_s = cid.clone(); let fb_s = init_draft.clone();
                                                            let id_b = cid.clone(); let fb_b = init_draft.clone();
                                                            let id_k2 = id_k.clone(); let fb_k2 = fb_k.clone();
                                                            let id_p2 = id_p.clone(); let fb_p2 = fb_p.clone();
                                                            let id_t2 = id_t.clone(); let fb_t2 = fb_t.clone();
                                                            let id_s2 = id_s.clone(); let fb_s2 = fb_s.clone();
                                                            let id_b2 = id_b.clone(); let fb_b2 = fb_b.clone();
                                                            view! {
                                                                <div style="width:100%; padding:12px; background:var(--bg-subtle); border:1px solid var(--border); border-radius:9px;">
                                                                    <div class="form-grid">
                                                                        <select
                                                                            prop:value=move || get_ed(&id_k, &fb_k).kind
                                                                            on:change=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_k2.clone()).or_insert_with(|| fb_k2.clone()).kind = v; });
                                                                            }
                                                                        >
                                                                            <option value="methodology">{move || t("行为准则 (L2)", "Methodology (L2)")}</option>
                                                                            <option value="memory">{move || t("长期记忆 (L1)", "Memory (L1)")}</option>
                                                                        </select>
                                                                        <select
                                                                            prop:value=move || get_ed(&id_p, &fb_p).priority
                                                                            on:change=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_p2.clone()).or_insert_with(|| fb_p2.clone()).priority = v; });
                                                                            }
                                                                        >
                                                                            <option value="critical">"Critical"</option>
                                                                            <option value="high">"High"</option>
                                                                            <option value="normal">"Normal"</option>
                                                                            <option value="low">"Low"</option>
                                                                        </select>
                                                                        <input
                                                                            type="text"
                                                                            prop:value=move || get_ed(&id_t, &fb_t).title
                                                                            on:input=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_t2.clone()).or_insert_with(|| fb_t2.clone()).title = v; });
                                                                            }
                                                                        />
                                                                        <input
                                                                            type="text"
                                                                            placeholder="coding,core"
                                                                            prop:value=move || get_ed(&id_s, &fb_s).scenes_csv
                                                                            on:input=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_s2.clone()).or_insert_with(|| fb_s2.clone()).scenes_csv = v; });
                                                                            }
                                                                        />
                                                                    </div>
                                                                    <textarea
                                                                        rows="3"
                                                                        style="width:100%;"
                                                                        prop:value=move || get_ed(&id_b, &fb_b).body
                                                                        on:input=move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            set_inbox_edits.update(|m| { m.entry(id_b2.clone()).or_insert_with(|| fb_b2.clone()).body = v; });
                                                                        }
                                                                    ></textarea>
                                                                </div>
                                                            }
                                                        }
                                                    </Show>
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </Show>

                            // =================================================
                            // TAB 3: CONTEXT & SKILLS ASSETS
                            // =================================================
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

                            // =================================================
                            // TAB 4: AGENT FILES WORKBENCH
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::AgentFiles>
                                <AgentFilesView
                                    lang=lang
                                    scenes=scenes
                                    set_toast=set_toast
                                    on_hub_changed=Callback::new(move |_| refresh_active())
                                />
                            </Show>

                            // =================================================
                            // TAB 5: L0 VAULT & AUDIT
                            // =================================================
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

                            // =================================================
                            // TAB 6: SETTINGS
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Settings>
                                <div class="page-header">
                                    <div>
                                        <h2 class="page-title">{move || t("系统设置", "Settings")}</h2>
                                        <div class="page-desc">
                                            {move || t("配置自动提炼模型、后台采集频率与 L0 安全锁策略。", "Configure LLM distiller, background sync cadence, and vault auto-lock.")}
                                        </div>
                                    </div>
                                    <button class="btn sm" on:click=move |_| {
                                        let cfg = distill_cfg.get();
                                        let lock_m = vault_auto_lock_mins.get();
                                        let auto_rp = auto_reproject.get();
                                        let msg = t("设置已保存", "Settings saved").to_string();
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
                                    }>{move || t("保存设置", "Save Settings")}</button>
                                </div>

                                <div class="card">
                                    <div class="row" style="margin-bottom:14px;">
                                        <div>
                                            <h3 style="margin:0;">{move || t("AI 提炼模型", "LLM Distiller Provider")}</h3>
                                            <div class="subtle">{move || t("所有会话日志在发出前均在本地完成确定性敏感信息脱敏。", "All transcripts are scrubbed locally before any LLM call.")}</div>
                                        </div>
                                        <div class="row-start" style="gap:5px;">
                                            <button class="chip" on:click=move |_| {
                                                set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "https://api.deepseek.com/v1".into();
                                                    c.model = "deepseek-chat".into();
                                                    c.api_key_env = "DEEPSEEK_API_KEY".into();
                                                });
                                            }>"DeepSeek"</button>
                                            <button class="chip" on:click=move |_| {
                                                set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "http://127.0.0.1:3425/v1".into();
                                                    c.model = "deepseek-chat".into();
                                                    c.api_key_env = String::new();
                                                });
                                            }>"Magpie"</button>
                                            <button class="chip" on:click=move |_| {
                                                set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "http://127.0.0.1:11434/v1".into();
                                                    c.model = "qwen2.5:7b".into();
                                                    c.api_key_env = String::new();
                                                });
                                            }>"Ollama"</button>
                                        </div>
                                    </div>

                                    <div class="form-grid">
                                        <div class="field-group">
                                            <label class="field-label">"Base URL"</label>
                                            <input
                                                type="text"
                                                placeholder="https://api.deepseek.com/v1"
                                                prop:value=move || distill_cfg.get().base_url
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_distill_cfg.update(|c| c.base_url = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">"Model"</label>
                                            <input
                                                type="text"
                                                placeholder="deepseek-chat"
                                                prop:value=move || distill_cfg.get().model
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_distill_cfg.update(|c| c.model = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("API Key 环境变量名", "API Key Env Var")}</label>
                                            <input
                                                type="text"
                                                placeholder=move || t("本地网关可留空", "Blank for local gateway")
                                                prop:value=move || distill_cfg.get().api_key_env
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_distill_cfg.update(|c| c.api_key_env = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("后台定时采集", "Auto-Sync Cadence")}</label>
                                            <select
                                                prop:value=move || distill_cfg.get().auto_sync_interval_minutes.to_string()
                                                on:change=move |ev| {
                                                    let mins: u64 = event_target_value(&ev).parse().unwrap_or(0);
                                                    set_distill_cfg.update(|c| c.auto_sync_interval_minutes = mins);
                                                }
                                            >
                                                <option value="0">{move || t("仅手动触发", "Manual only")}</option>
                                                <option value="15">{move || t("每 15 分钟", "Every 15 min")}</option>
                                                <option value="30">{move || t("每 30 分钟", "Every 30 min")}</option>
                                                <option value="60">{move || t("每 60 分钟", "Every 60 min")}</option>
                                            </select>
                                        </div>
                                    </div>

                                    <div class="row" style="padding-top:8px; border-top:1px solid var(--border-subtle);">
                                        <div class="row-start">
                                            <label class="row-start" style="cursor:pointer;">
                                                <input
                                                    type="checkbox"
                                                    class="checkbox-input"
                                                    prop:checked=move || distill_cfg.get().enabled
                                                    on:change=move |_| set_distill_cfg.update(|c| c.enabled = !c.enabled)
                                                />
                                                <span>{move || t("启用 LLM 智能提炼", "Enable LLM distillation")}</span>
                                            </label>
                                            <span class=move || if env_key_present.get() { "pill ok" } else { "pill" }>
                                                {move || if env_key_present.get() { t("环境变量密钥就绪", "Env Key Ready") } else { t("未检测到环境变量密钥", "No Env Key") }}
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
                                                        set_toast.set(Some(if is_zh { format!("LLM 连通成功：{reply}") } else { format!("LLM OK: {reply}") }));
                                                    }
                                                    Ok(r) => {
                                                        let err = r.json::<Value>().await.ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| "Error".into());
                                                        set_toast.set(Some(if is_zh { format!("连接失败：{err}") } else { format!("Failed: {err}") }));
                                                    }
                                                    Err(e) => set_toast.set(Some(format!("{e}"))),
                                                }
                                            });
                                        }>{move || t("测试连通性", "Test Connection")}</button>
                                    </div>
                                </div>

                                <div class="card">
                                    <h3>{move || t("同步与安全策略", "Sync & Security")}</h3>
                                    <div class="form-grid" style="margin-bottom:0;">
                                        <div class="field-group">
                                            <label class="field-label">{move || t("L0 保险库空闲自动锁定", "L0 Vault Idle Auto-Lock")}</label>
                                            <select
                                                prop:value=move || vault_auto_lock_mins.get().to_string()
                                                on:change=move |ev| set_vault_auto_lock_mins.set(event_target_value(&ev).parse().unwrap_or(15))
                                            >
                                                <option value="5">{move || t("5 分钟无操作后锁定", "After 5 min")}</option>
                                                <option value="15">{move || t("15 分钟无操作后锁定（推荐）", "After 15 min (Recommended)")}</option>
                                                <option value="30">{move || t("30 分钟无操作后锁定", "After 30 min")}</option>
                                                <option value="60">{move || t("60 分钟无操作后锁定", "After 60 min")}</option>
                                                <option value="0">{move || t("关闭自动锁定", "Disabled")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group" style="justify-content:flex-end;">
                                            <label class="row-start" style="cursor:pointer; padding:8px 0;">
                                                <input
                                                    type="checkbox"
                                                    class="checkbox-input"
                                                    prop:checked=move || auto_reproject.get()
                                                    on:change=move |_| set_auto_reproject.update(|v| *v = !*v)
                                                />
                                                <span>{move || t("修改规则或 Skills 后自动同步全部已接入工具", "Auto-sync all bound harnesses after context edits")}</span>
                                            </label>
                                        </div>
                                    </div>
                                </div>
                            </Show>
                        </main>
                    </div>
                </div>

                // =============================================================
                // FLOATING GLASSMORPHIC TOAST (Zero Layout Shift!)
                // =============================================================
                <Show when=move || toast.get().is_some()>
                    <div class="toast-floating">
                        <span>{move || toast.get().unwrap_or_default()}</span>
                        <button class="btn ghost xs" on:click=move |_| set_toast.set(None)>"×"</button>
                    </div>
                </Show>

                // =============================================================
                // MODAL 1: Harness Mount Configuration (Clean, Uncluttered)
                // =============================================================
                <Show when=move || config_harness_modal.get().is_some()>
                    {move || config_harness_modal.get().map(|(hid, dname)| {
                        let h_sc = hid.clone();
                        let h_vp = hid.clone();
                        let h_vp2 = hid.clone();
                        let h_tok = hid.clone();
                        let h_tok2 = hid.clone();
                        let h_wp = hid.clone();
                        let h_wp2 = hid.clone();
                        let h_as = hid.clone();
                        let h_as2 = hid.clone();
                        let h_ttl = hid.clone();
                        let h_ttl2 = hid.clone();
                        let h_prev = hid.clone();
                        let h_save = hid.clone();

                        view! {
                            <div class="modal-backdrop" on:click=move |_| set_config_harness_modal.set(None)>
                                <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                    <div class="modal-header">
                                        <h3>{format!("{} · {dname}", t("挂载配置", "Configure Harness"))}</h3>
                                        <button class="btn ghost sm" on:click=move |_| set_config_harness_modal.set(None)>"×"</button>
                                    </div>

                                    <div class="field-group" style="margin-bottom:14px;">
                                        <label class="field-label">{move || t("选择挂载场景", "Mounted Scenes")}</label>
                                        <div class="chips">
                                            <For
                                                each=move || scenes.get()
                                                key=|s| s.id.clone()
                                                children=move |sc| {
                                                    let sid = sc.id.clone();
                                                    let sid_c = sid.clone();
                                                    let h1 = h_sc.clone();
                                                    let h2 = h_sc.clone();
                                                    view! {
                                                        <button
                                                            class=move || if get_draft(&h1).scenes.contains(&sid_c) { "chip selected" } else { "chip" }
                                                            on:click=move |_| {
                                                                let s = sid.clone();
                                                                let hk = h2.clone();
                                                                set_harness_drafts.update(|m| {
                                                                    let e = m.entry(hk).or_default();
                                                                    if let Some(p) = e.scenes.iter().position(|x| x == &s) {
                                                                        if e.scenes.len() > 1 { e.scenes.remove(p); }
                                                                    } else {
                                                                        e.scenes.push(s);
                                                                    }
                                                                });
                                                            }
                                                        >{sc.id}</button>
                                                    }
                                                }
                                            />
                                        </div>
                                    </div>

                                    <div class="form-grid-2">
                                        <div class="field-group">
                                            <label class="field-label">{move || t("L0 保险库权限", "L0 Vault Policy")}</label>
                                            <select
                                                prop:value=move || get_draft(&h_vp).vault_policy
                                                on:change=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_harness_drafts.update(|m| m.entry(h_vp2.clone()).or_default().vault_policy = v);
                                                }
                                            >
                                                <option value="deny">{move || t("禁止访问 · 完全隔离", "deny — Isolated")}</option>
                                                <option value="metadata-only">{move || t("仅可见目录 · 不含明文", "metadata-only — Catalog Only")}</option>
                                                <option value="ask-each-time">{move || t("每次弹窗审批 (JIT)", "ask-each-time — JIT Approval")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("静态 Token 预算上限", "Max Static Tokens")}</label>
                                            <input
                                                type="number"
                                                prop:value=move || get_draft(&h_tok).max_tokens.to_string()
                                                on:input=move |ev| {
                                                    let v: usize = event_target_value(&ev).parse().unwrap_or(2400);
                                                    set_harness_drafts.update(|m| m.entry(h_tok2.clone()).or_default().max_tokens = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("MCP 写入策略", "MCP Write Policy")}</label>
                                            <select
                                                prop:value=move || get_draft(&h_wp).write_policy
                                                on:change=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_harness_drafts.update(|m| m.entry(h_wp2.clone()).or_default().write_policy = v);
                                                }
                                            >
                                                <option value="propose">{move || t("允许提议进收件箱 (propose)", "Propose to Review Inbox")}</option>
                                                <option value="read-only">{move || t("严格只读 (read-only)", "Read-Only")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("临时解密文件有效期 (秒)", "Ephemeral Blob TTL (s)")}</label>
                                            <input
                                                type="number"
                                                prop:value=move || get_draft(&h_ttl).ephemeral_ttl_seconds.to_string()
                                                on:input=move |ev| {
                                                    let v: u64 = event_target_value(&ev).parse().unwrap_or(60);
                                                    set_harness_drafts.update(|m| m.entry(h_ttl2.clone()).or_default().ephemeral_ttl_seconds = v);
                                                }
                                            />
                                        </div>
                                    </div>

                                    <div class="field-group">
                                        <label class="field-label">{move || t("Vault 限定访问场景（留空则跟随挂载场景）", "Vault Allowed Scenes (blank = mounted scenes)")}</label>
                                        <input
                                            type="text"
                                            placeholder="life-admin"
                                            prop:value=move || get_draft(&h_as).allowed_scenes_csv
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                set_harness_drafts.update(|m| m.entry(h_as2.clone()).or_default().allowed_scenes_csv = v);
                                            }
                                        />
                                    </div>

                                    <div class="modal-footer">
                                        <button class="btn secondary sm" on:click=move |_| run_preview_harness(h_prev.clone())>
                                            {move || t("预览编译结果", "Preview Compiled Output")}
                                        </button>
                                        <div class="row-start">
                                            <button class="btn ghost sm" on:click=move |_| set_config_harness_modal.set(None)>
                                                {move || t("取消", "Cancel")}
                                            </button>
                                            <button class="btn sm" on:click=move |_| {
                                                let target = h_save.clone();
                                                set_config_harness_modal.set(None);
                                                run_attach_harness(target);
                                            }>{move || t("保存并同步", "Save & Sync")}</button>
                                        </div>
                                    </div>
                                </div>
                            </div>
                        }
                    })}
                </Show>

                // =============================================================
                // MODAL 2: Live Compiled Context Dry-Run Preview
                // =============================================================
                <Show when=move || preview_modal.get().is_some()>
                    {move || preview_modal.get().map(|pv| view! {
                        <div class="modal-backdrop" on:click=move |_| set_preview_modal.set(None)>
                            <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                <div class="modal-header">
                                    <h3>{format!("{} · {}", t("编译结果预览", "Compiled Preview"), pv.harness)}</h3>
                                    <button class="btn ghost sm" on:click=move |_| set_preview_modal.set(None)>"×"</button>
                                </div>
                                <div class="row-start" style="margin-bottom:12px;">
                                    <span class="pill accent">{format!("Scenes: {}", pv.resolved_scenes.join(" → "))}</span>
                                    <span class="pill ok">{format!("~{} tokens", pv.estimated_tokens)}</span>
                                    <span class="pill">{format!("Inline: {} · MCP: {}", pv.included_items, pv.omitted_items)}</span>
                                </div>
                                <div class="code-block">{pv.static_markdown}</div>
                            </div>
                        </div>
                    })}
                </Show>

                // =============================================================
                // MODAL 3: Add / Edit Custom Harness (`adapter.toml`) + Presets
                // =============================================================
                <Show when=move || show_adapter_modal.get()>
                    <div class="modal-backdrop" on:click=move |_| set_show_adapter_modal.set(false)>
                        <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                            <div class="modal-header">
                                <h3>
                                    {move || if let Some(eid) = editing_adapter_id.get() {
                                        format!("{} · {eid}", t("编辑自定义适配器", "Edit Custom Adapter"))
                                    } else {
                                        t("接入全新 AI 工具", "Onboard New AI Harness").to_string()
                                    }}
                                </h3>
                                <button class="btn ghost sm" on:click=move |_| set_show_adapter_modal.set(false)>"×"</button>
                            </div>

                            <Show when=move || editing_adapter_id.get().is_none()>
                                <div class="preset-bar">
                                    <span class="subtle">{move || t("一键填充主流预设：", "1-Click Presets:")}</span>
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
                                <div class="field-group">
                                    <label class="field-label">"Harness ID"</label>
                                    <input
                                        type="text"
                                        placeholder="cursor"
                                        prop:disabled=move || editing_adapter_id.get().is_some()
                                        prop:value=move || ad_id.get()
                                        on:input=move |ev| set_ad_id.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("显示名称", "Display Name")}</label>
                                    <input
                                        type="text"
                                        placeholder="Cursor"
                                        prop:value=move || ad_name.get()
                                        on:input=move |ev| set_ad_name.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("安装检测路径", "Detect Paths")}</label>
                                    <input
                                        type="text"
                                        placeholder="~/.cursor"
                                        prop:value=move || ad_detect.get()
                                        on:input=move |ev| set_ad_detect.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("指令文件路径", "Instructions Path")}</label>
                                    <input
                                        type="text"
                                        placeholder="~/.cursor/AGENTS.md"
                                        prop:value=move || ad_instr.get()
                                        on:input=move |ev| set_ad_instr.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("Skills 目录", "Skills Dir")}</label>
                                    <input
                                        type="text"
                                        placeholder="~/.cursor/skills"
                                        prop:value=move || ad_skills.get()
                                        on:input=move |ev| set_ad_skills.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("MCP 配置文件", "MCP Config Path")}</label>
                                    <input
                                        type="text"
                                        placeholder="~/.cursor/mcp.json"
                                        prop:value=move || ad_mcp.get()
                                        on:input=move |ev| set_ad_mcp.set(event_target_value(&ev))
                                    />
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("MCP 格式", "MCP Format")}</label>
                                    <select prop:value=move || ad_fmt.get() on:change=move |ev| set_ad_fmt.set(event_target_value(&ev))>
                                        <option value="json">"JSON"</option>
                                        <option value="toml">"TOML"</option>
                                        <option value="yaml">"YAML"</option>
                                    </select>
                                </div>
                                <div class="field-group">
                                    <label class="field-label">{move || t("MCP 键路径", "MCP Key Path")}</label>
                                    <input
                                        type="text"
                                        placeholder="mcpServers.pcontext"
                                        prop:value=move || ad_key.get()
                                        on:input=move |ev| set_ad_key.set(event_target_value(&ev))
                                    />
                                </div>
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("会话日志采集路径（可选，逗号分隔 Glob）", "Session Harvest Globs (optional)")}</label>
                                <input
                                    type="text"
                                    placeholder="~/.cursor/sessions/**/*.jsonl"
                                    prop:value=move || ad_harvest.get()
                                    on:input=move |ev| set_ad_harvest.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="modal-footer">
                                <span class="subtle">{move || t("将保存为声明式 adapter.toml 并立即生效", "Saved to ~/.pcontext/adapters/<id>.toml")}</span>
                                <div class="row-start">
                                    <button class="btn ghost sm" on:click=move |_| set_show_adapter_modal.set(false)>
                                        {move || t("取消", "Cancel")}
                                    </button>
                                    <button class="btn sm" on:click=move |_| {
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
                                        let ok_msg = t("适配器已保存", "Adapter saved").to_string();
                                        let err_msg = t("保存失败，请检查小写 ID", "Failed; verify lowercase ID").to_string();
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
                    </div>
                </Show>
            </Show>
        </div>
    }
}
