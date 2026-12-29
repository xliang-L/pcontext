mod agent_files_view;
mod backup_view;
mod transfer_view;
use transfer_view::TransferView;
mod api;
mod assets_view;
mod i18n;
mod icons;
mod learning_view;
mod moments_view;
mod scenes;
use scenes::{NewScene, SceneDialogs, SceneUi};
mod sync_panel;
mod ux;
mod vault_view;
use ux::ReadMore;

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
    Learning,
    Moments,
    Inbox,
    Assets,
    AgentFiles,
    Vault,
    Transfer,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HarnessDraft {
    recall: bool,
    learn_workflows: bool,
    static_instructions: bool,
    scenes: Vec<String>,
    vault_policy: String,
    max_tokens: usize,
    write_policy: String,
    allowed_scenes: Vec<String>,
    ephemeral_ttl_seconds: u64,
}

impl From<&BindingDto> for HarnessDraft {
    fn from(b: &BindingDto) -> Self {
        Self {
            recall: b.recall,
            learn_workflows: b.learn_workflows,
            static_instructions: b.projection.static_instructions,
            scenes: b.scenes.clone(),
            vault_policy: b.vault.policy.clone(),
            max_tokens: b.projection.max_static_tokens,
            write_policy: b.write_policy.clone(),
            allowed_scenes: b.vault.allowed_scenes.clone(),
            ephemeral_ttl_seconds: b.vault.ephemeral_ttl_seconds,
        }
    }
}

impl HarnessDraft {
    fn payload(&self) -> Value {
        let allowed: Vec<_> = self
            .allowed_scenes
            .iter()
            .filter(|s| self.scenes.contains(s))
            .collect();
        json!({"recall":self.recall,"learn_workflows":self.learn_workflows,"static_instructions":self.static_instructions,"scenes":self.scenes,"vault":self.vault_policy,"max_tokens":self.max_tokens,
          "write_policy":self.write_policy,"ephemeral_ttl_seconds":self.ephemeral_ttl_seconds,"allowed_scenes":allowed})
    }
}

impl Default for HarnessDraft {
    fn default() -> Self {
        Self {
            recall: false,
            learn_workflows: false,
            static_instructions: true,
            scenes: vec!["core".into()],
            vault_policy: "deny".into(),
            max_tokens: 2400,
            write_policy: "propose".into(),
            allowed_scenes: Vec::new(),
            ephemeral_ttl_seconds: 60,
        }
    }
}

#[derive(Debug, Clone)]
struct InboxEditDraft {
    trigger: String,
    rationale: String,
    except: String,
    share_across_projects: bool,
    project_dir: String,
    title: String,
    body: String,
    scenes: Vec<String>,
    kind: String,
    priority: String,
    skill_slug: String,
}

impl InboxEditDraft {
    fn assigned_project(&self) -> Option<&str> {
        let dir = self.project_dir.trim();
        (!self.share_across_projects && !dir.is_empty()).then_some(dir)
    }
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
        "ask-each-time" => lang.t("每次需批准", "Ask each time"),
        "metadata-only" => lang.t("仅可见目录", "Metadata Only"),
        _ => lang.t("保险库隔离", "Vault Isolated"),
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (lang, set_lang) = signal(if ux::preference("pc-lang").as_deref() == Some("en") {
        Lang::En
    } else {
        Lang::Zh
    });
    let (light_theme, set_light_theme) =
        signal(ux::preference("pc-theme").as_deref() == Some("light"));
    Effect::new(move |_| {
        let code = if lang.get() == Lang::Zh { "zh" } else { "en" };
        ux::save_preference("pc-lang", code);
        ux::save_preference("pc-theme", if light_theme.get() { "light" } else { "dark" });
        if let Some(root) = document().document_element() {
            let _ = root.set_attribute("lang", code);
        }
    });

    let incoming_transfer = RwSignal::new(false);
    let (auth_checked, set_auth_checked) = signal(false);
    let (authenticated, set_authenticated) = signal(false);
    let (session_token_input, set_session_token_input) = signal(String::new());
    let (auth_error, set_auth_error) = signal(Option::<String>::None);

    let (active_tab, set_active_tab) = signal(Tab::Overview);
    let (assets_subtab, set_assets_subtab) = signal(AssetsSubTab::Context);
    let asset_scene = RwSignal::new(String::new());
    let (vault_subtab, set_vault_subtab) = signal(VaultSubTab::Items);
    let (toast, set_toast) = signal(Option::<String>::None);
    let (demo, set_demo) = signal(false);
    let (demo_tools, set_demo_tools) = signal(false);
    let (demo_memories, set_demo_memories) = signal(false);
    let memory_tick = RwSignal::new(0u64);
    let memory_requests = RwSignal::new(0usize);
    let (demo_finished, set_demo_finished) = signal(false);
    let (ending_demo, set_ending_demo) = signal(false);
    let events = StoredValue::new_local(Option::<EventSource>::None);
    let (sse_connected, set_sse_connected) = signal(false);
    let (sse_started, set_sse_started) = signal(false);
    let (unlock_alert, set_unlock_alert) = signal(Option::<(String, String, String)>::None);

    // Core hub state
    let (home_path, set_home_path) = signal(String::new());
    let (standard_home, set_standard_home) = signal(false);
    let (counts, set_counts) = signal(OverviewCounts::default());
    let demo_step = move || {
        counts.with(|c| {
            if c.out_of_sync > 0 {
                Tab::Overview
            } else if demo_tools.get() {
                if c.pending_inbox > 0 {
                    Tab::Inbox
                } else if c.memories + c.methodologies + c.skills > 0 {
                    Tab::AgentFiles
                } else {
                    Tab::Overview
                }
            } else if c.pending_inbox >= 2 {
                Tab::Inbox
            } else {
                Tab::AgentFiles
            }
        })
    };
    let (vault_initialized, set_vault_initialized) = signal(false);
    let (unlock_mode, set_unlock_mode) = signal(String::new());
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
    let (harvest_sources, set_harvest_sources) = signal(Vec::<(String, String)>::new());
    let (matches, set_matches) = signal(HashMap::<String, Value>::new());
    let (batch_confirm, set_batch_confirm) = signal(Option::<String>::None);
    let (inbox_show_all, set_inbox_show_all) = signal(false);
    let file_drafts = RwSignal::new(HashMap::<String, (String, String)>::new());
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
    let operations = RwSignal::new(None::<Vec<OperationDto>>);
    let (vault_prefill_hint, set_vault_prefill_hint) = signal(Option::<(String, String)>::None);

    // Overview UX controls
    let (onboarding_dismissed, set_onboarding_dismissed) =
        signal(ux::preference("pc-start-hidden").as_deref() == Some("yes"));
    let (quick_rule, set_quick_rule) = signal(String::new());
    let quick_target = RwSignal::new(String::new());
    let quick_scene = move || {
        scenes.with(|list| {
            let target = quick_target.get();
            if list.iter().any(|s| s.id == target) {
                target
            } else {
                scenes::work_default(list)
            }
        })
    };
    let (rule_form, set_rule_form) = signal(false);
    let (saving_rule, set_saving_rule) = signal(false);
    let (show_all_tools, set_show_all_tools) = signal(false);
    let (tool_query, set_tool_query) = signal(String::new());
    let (pending_harness, set_pending_harness) = signal(Option::<String>::None);
    let (config_snapshot, set_config_snapshot) = signal(Option::<(String, HarnessDraft)>::None);
    let (project_issues, set_project_issues) = signal(Vec::<String>::new());
    let (show_route_diag, set_show_route_diag) = signal(false);
    let (config_harness_modal, set_config_harness_modal) = signal(Option::<(String, String)>::None); // (id, display_name)
    let (confirm_harness_action, set_confirm_harness_action) = signal(Option::<String>::None);

    let (route_harness, set_route_harness) = signal("claude-code".to_string());
    let (route_query, set_route_query) = signal(String::new());
    let (route_result, set_route_result) = signal(Option::<RouteCheckResultDto>::None);

    // Per-harness draft mount selections
    let (harness_drafts, set_harness_drafts) = signal(HashMap::<String, HarnessDraft>::new());

    // Modals: Compiled Context Preview / Add or Edit Custom Harness
    let (preview_paths, set_preview_paths) = signal(Vec::<Value>::new());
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
    let native_status = RwSignal::new(HashMap::<String, bool>::new());
    let testing = RwSignal::new(false);
    let connection_result = RwSignal::new(None::<(String, Result<String, String>)>);
    let shortcut = RwSignal::new(String::new());
    // Unfinished settings edits must not silently change the route on the inbox.
    let (saved_distill, set_saved_distill) = signal(DistillSettingsDto::default());
    let (distill_cfg, set_distill_cfg) = signal(DistillSettingsDto::default());
    let (keychain_ready, set_keychain_ready) = signal(false);
    let (new_key, set_new_key) = signal(String::new());
    let (remove_key, set_remove_key) = signal(false);
    let (settings_busy, set_settings_busy) = signal(false);
    let (settings_dirty, set_settings_dirty) = signal(false);
    let (env_key_present, set_env_key_present) = signal(false);

    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    Effect::new(move |_| {
        if toast.get().is_some() {
            if let Ok(timer) = set_timeout_with_handle(
                move || set_toast.set(None),
                std::time::Duration::from_millis(3500),
            ) {
                on_cleanup(move || timer.clear());
            }
        }
    });
    let search_context = move || {
        if !authenticated.get_untracked() {
            return;
        }
        asset_scene.set(String::new());
        set_assets_subtab.set(AssetsSubTab::Context);
        set_active_tab.set(Tab::Assets);
        request_animation_frame(|| ux::focus("context-query"));
    };
    ux::keyboard(search_context);
    let sorted_tools = move || {
        let mut hs = harnesses.get();
        let bs = bindings.get();
        let stale = out_of_sync.get();
        hs.sort_by_key(|h| {
            if stale.contains(&h.id) {
                0
            } else if bs.iter().any(|b| b.harness == h.id) {
                1
            } else if h.installed {
                2
            } else {
                3
            }
        });
        hs
    };

    // Parallel, non-waterfall data fetchers
    // A delayed overview issued before a lock cannot reopen a private view.
    let lock_epoch = RwSignal::new(0u64);
    let hide_private = move || {
        lock_epoch.update(|n| *n = n.wrapping_add(1));
        set_vault_unlocked.set(false);
    };
    let fetch_overview = move || {
        let epoch = lock_epoch.get_untracked();
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/overview").send().await {
                if resp.status() == 401 {
                    set_authenticated.set(false);
                    return;
                }
                if let Ok(v) = resp.json::<Value>().await {
                    let album = v["demo_memories"].as_bool().unwrap_or(false);
                    if album && !demo_memories.get_untracked() {
                        set_active_tab.set(Tab::Moments);
                    }
                    set_demo_memories.set(album);
                    set_demo_tools.set(v["demo_tools"].as_bool().unwrap_or(false));
                    set_demo.set(v["demo"].as_bool().unwrap_or(false));
                    if let Some(h) = v["home"].as_str() {
                        set_home_path.set(h.to_string());
                        set_standard_home.set(v["standard_home"].as_bool().unwrap_or(false));
                    }
                    if let Ok(c) = serde_json::from_value::<OverviewCounts>(v["counts"].clone()) {
                        set_counts.set(c);
                    }
                    if let Some(message) = v["error"].as_str() {
                        set_toast.set(Some(message.into()));
                        return;
                    }
                    set_unlock_mode.set(
                        v["vault"]["unlock_mode"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    );
                    set_harvest_sources.set(
                        serde_json::from_value(v["harvest_sources"].clone()).unwrap_or_default(),
                    );
                    set_project_issues.set(
                        serde_json::from_value(v["project_issues"].clone()).unwrap_or_default(),
                    );
                    set_vault_initialized.set(v["vault"]["initialized"].as_bool().unwrap_or(false));
                    let unlocked = v["vault"]["unlocked"].as_bool().unwrap_or(false);
                    if lock_epoch.get_untracked() == epoch {
                        set_vault_unlocked.set(unlocked);
                    }
                    if unlocked {
                        set_unlock_alert.set(None);
                    }
                    if !settings_dirty.get_untracked() {
                        if let Some(m) = v["vault"]["auto_lock_minutes"].as_u64() {
                            set_vault_auto_lock_mins.set(m);
                        }
                        set_auto_reproject.set(v["auto_reproject"].as_bool().unwrap_or(false));
                    }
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
                        let previous = bindings.get_untracked();
                        set_harness_drafts.update(|map| {
                            for b in &bs {
                                let existing = previous
                                    .iter()
                                    .find(|x| x.harness == b.harness)
                                    .map(HarnessDraft::from);
                                if !map.contains_key(&b.harness)
                                    || existing.as_ref() == map.get(&b.harness)
                                {
                                    map.insert(b.harness.clone(), HarnessDraft::from(b));
                                }
                            }
                        });
                        if let Some(first) = bs.first() {
                            if !bs
                                .iter()
                                .any(|b| b.harness == route_harness.get_untracked())
                            {
                                set_route_harness.set(first.harness.clone());
                            }
                        }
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
                        memory_requests
                            .set(v["memory_requests"].as_u64().unwrap_or_default() as usize);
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
                        if inbox_show_all.get_untracked() != show_all {
                            return;
                        }
                        set_matches
                            .set(serde_json::from_value(v["matches"].clone()).unwrap_or_default());
                        set_inbox_selected.update(|selection| {
                            selection
                                .retain(|id| c.iter().any(|x| x.id == *id && x.status == "pending"))
                        });
                        set_inbox.set(c);
                    }
                }
            }
        });
    };

    let batch = move |action: &'static str| {
        let ids: Vec<_> = inbox_selected.get().into_iter().collect();
        if ids.is_empty() {
            return;
        }
        if batch_confirm.get().as_deref() != Some(action) {
            set_batch_confirm.set(Some(action.into()));
            return;
        }
        set_batch_confirm.set(None);
        let zh = lang.get() == Lang::Zh;
        spawn_local(async move {
            match ux::post("/api/inbox/batch", json!({"action":action,"ids":ids})).await {
                Ok(v) => {
                    let n = v["processed"].as_u64().unwrap_or_default();
                    let errors = v["errors"].as_array().cloned().unwrap_or_default();
                    let detail = errors.first().and_then(Value::as_str).unwrap_or("");
                    let message = if zh {
                        format!("已处理 {n} 条，失败 {} 条 {detail}", errors.len())
                    } else {
                        format!("{n} processed, {} failed {detail}", errors.len())
                    };
                    set_toast.set(Some(message));
                    set_inbox_selected.set(HashSet::new());
                    fetch_inbox();
                    fetch_overview();
                }
                Err(e) => set_toast.set(Some(e)),
            }
        });
    };
    Effect::new(move |_| {
        let _ = inbox_selected.get();
        set_batch_confirm.set(None);
    });

    let scene_request = RwSignal::new(0usize);
    let fetch_scenes = move || {
        scene_request.update(|n| *n += 1);
        let request = scene_request.get_untracked();
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/scenes").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(s) = serde_json::from_value::<Vec<SceneDto>>(v["scenes"].clone()) {
                        if scene_request.get_untracked() != request
                            || scenes.with_untracked(|old| *old == s)
                        {
                            return;
                        }
                        let valid = |id: &String| s.iter().any(|sc| sc.id == *id);
                        if scenes.with_untracked(|old| old.iter().any(|sc| !valid(&sc.id))) {
                            set_harness_drafts.update(|drafts| {
                                for draft in drafts.values_mut() {
                                    draft.scenes.retain(valid);
                                    draft.allowed_scenes.retain(valid);
                                }
                            });
                            set_config_snapshot.update(|snapshot| {
                                if let Some((_, draft)) = snapshot {
                                    draft.scenes.retain(valid);
                                    draft.allowed_scenes.retain(valid);
                                }
                            });
                            set_inbox_edits.update(|edits| {
                                for draft in edits.values_mut() {
                                    draft.scenes.retain(valid);
                                }
                            });
                            if !valid(&quick_target.get_untracked()) {
                                quick_target.set(String::new());
                            }
                            set_preview_modal.set(None);
                            set_route_result.set(None);
                        }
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
                    operations.set(serde_json::from_value(v["operations"].clone()).ok());
                    if let Ok(status) = serde_json::from_value(v["installed_cli"].clone()) {
                        native_status.set(status);
                    }
                    if let Ok(ds) =
                        serde_json::from_value::<DistillSettingsDto>(v["config"]["distill"].clone())
                    {
                        set_saved_distill.set(ds.clone());
                        if settings_dirty.get_untracked() {
                            return;
                        }
                        set_distill_cfg.set(ds);
                    }
                    if let Some(m) = v["config"]["vault_auto_lock_minutes"].as_u64() {
                        set_vault_auto_lock_mins.set(m);
                    }
                    set_auto_reproject
                        .set(v["config"]["auto_reproject"].as_bool().unwrap_or(false));
                    set_env_key_present.set(v["env_key_present"].as_bool().unwrap_or(false));
                    set_keychain_ready.set(v["keychain_configured"].as_bool().unwrap_or(false));
                }
            }
        });
    };

    Effect::new(move |_| {
        if demo_tools.get() && active_tab.get() == Tab::Overview {
            fetch_settings();
        }
    });

    let refresh_active = move || {
        fetch_overview();
        fetch_approvals();
        fetch_scenes();
        match active_tab.get_untracked() {
            Tab::Overview | Tab::Learning => {}
            Tab::Moments => {
                memory_tick.update(|x| *x += 1);
                fetch_settings();
            }
            Tab::Inbox => {
                fetch_inbox();
                fetch_settings();
            }
            Tab::Assets => {
                fetch_items();
                fetch_skills();
            }
            Tab::AgentFiles => {}
            Tab::Vault => fetch_vault_and_audit(),
            Tab::Transfer => fetch_overview(),
            Tab::Settings => fetch_settings(),
        }
    };

    let open_scenes = move || {
        set_assets_subtab.set(AssetsSubTab::Scenes);
        set_active_tab.set(Tab::Assets);
    };
    SceneUi::install(
        lang,
        scenes,
        set_toast,
        Callback::new(move |_| refresh_active()),
        Callback::new(
            move |(kind, scene_id): (String, String)| match kind.as_str() {
                "binding" => {
                    set_tool_query.set(String::new());
                    set_active_tab.set(Tab::Overview);
                }
                "inbox" => set_active_tab.set(Tab::Inbox),
                "project" => set_active_tab.set(Tab::AgentFiles),
                "moments" => set_active_tab.set(Tab::Moments),
                "vault" => {
                    set_vault_subtab.set(VaultSubTab::Items);
                    set_active_tab.set(Tab::Vault);
                }
                "skill" => set_assets_subtab.set(AssetsSubTab::Skills),
                "memory" | "methodology" => {
                    asset_scene.set(scene_id);
                    set_include_archived.set(true);
                    set_assets_subtab.set(AssetsSubTab::Context);
                    fetch_items();
                }
                _ => open_scenes(),
            },
        ),
    );

    let start_sse_once = move || {
        if sse_started.get_untracked() {
            return;
        }
        set_sse_started.set(true);
        if let Ok(es) = EventSource::new("/api/events") {
            let on_open = Closure::<dyn FnMut()>::new(move || {
                set_sse_connected.set(true);
                fetch_overview();
            });
            es.set_onopen(Some(on_open.as_ref().unchecked_ref()));
            on_open.forget();

            let on_err = Closure::<dyn FnMut()>::new(move || {
                set_sse_connected.set(false);
                hide_private();
            });
            es.set_onerror(Some(on_err.as_ref().unchecked_ref()));
            on_err.forget();

            let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |ev: MessageEvent| {
                set_sse_connected.set(true);
                if let Some(txt) = ev.data().as_string() {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                        if v["type"].as_str() == Some("vault-state-changed")
                            && v["unlocked"] == false
                        {
                            hide_private();
                        }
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
            events.set_value(Some(es));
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
            }
        });
    });

    Effect::new(move |_| {
        let tab = active_tab.get();
        if tab != Tab::Settings {
            set_new_key.set(String::new());
            set_remove_key.set(false);
            set_settings_dirty.set(false);
        }
        if tab != Tab::Assets {
            asset_scene.set(String::new());
        }
        if tab != Tab::Vault {
            set_vault_items.set(vec![]);
            set_vault_prefill_hint.set(None);
        }
        window().scroll_to_with_x_and_y(0., 0.);
        if let Ok(Some(main)) = document().query_selector(".main-wrap") {
            main.set_scroll_top(0);
        }
        if !authenticated.get_untracked() {
            return;
        }
        if tab != Tab::Inbox {
            shortcut.set(String::new());
        }
        match tab {
            Tab::Overview | Tab::Learning => fetch_overview(),
            Tab::Moments => {
                fetch_overview();
                fetch_settings();
                fetch_scenes();
            }
            Tab::Inbox => {
                fetch_inbox();
                fetch_settings();
            }
            Tab::Assets => {
                fetch_scenes();
                fetch_items();
                fetch_skills();
            }
            Tab::AgentFiles => fetch_scenes(),
            Tab::Vault => fetch_vault_and_audit(),
            Tab::Transfer => fetch_overview(),
            Tab::Settings => fetch_settings(),
        }
    });

    let new_draft = move || {
        let mut draft = HarnessDraft::default();
        if scenes.with(|list| list.iter().any(|s| s.id == "coding")) {
            draft.scenes.push("coding".into());
        }
        draft
    };
    let get_draft = move |id: &str| -> HarnessDraft {
        harness_drafts
            .with(|drafts| drafts.get(id).cloned())
            .unwrap_or_else(new_draft)
    };

    let primary_tool = move |h: &HarnessDto| {
        h.installed
            || h.source != "preset"
            || bindings.with(|bs| bs.iter().any(|b| b.harness == h.id))
    };
    let remaining_tools =
        move || harnesses.with(|hs| hs.iter().filter(|h| !primary_tool(h)).count());
    let visible_tools = move || {
        let mut list = sorted_tools();
        let query = tool_query.get().trim().to_lowercase();
        if query.is_empty() {
            if !show_all_tools.get() {
                list.retain(primary_tool);
            }
        } else {
            list.retain(|h| {
                let text = format!("{} {}", h.id, h.display_name).to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            });
        }
        list
    };
    let cancel_config = move || {
        if let Some((id, old)) = config_snapshot.get_untracked() {
            set_harness_drafts.update(|drafts| {
                drafts.insert(id, old);
            });
        }
        set_config_snapshot.set(None);
        set_config_harness_modal.set(None);
    };
    let is_dirty = move |id: &str| {
        bindings.with(|bs| {
            bs.iter()
                .find(|b| b.harness == id)
                .is_some_and(|saved| HarnessDraft::from(saved) != get_draft(id))
        })
    };
    let run_attach_harness = move |id: String| {
        if pending_harness.get().is_some() {
            return;
        }
        let draft = get_draft(&id);
        let is_zh = lang.get() == Lang::Zh;
        set_pending_harness.set(Some(id.clone()));
        spawn_local(async move {
            let result = ux::post(&format!("/api/harnesses/{id}/attach"), draft.payload()).await;
            set_pending_harness.set(None);
            match result {
                Ok(v) => {
                    let reused = v["report"]["skills_reused"].as_array().map_or(0, Vec::len);
                    let conflicts: Vec<String> =
                        serde_json::from_value(v["report"]["skills_skipped_conflicts"].clone())
                            .unwrap_or_default();
                    if let Ok(binding) = serde_json::from_value::<BindingDto>(v["binding"].clone())
                    {
                        set_harness_drafts.update(|drafts| {
                            drafts.insert(id.clone(), HarnessDraft::from(&binding));
                        });
                    }
                    set_config_harness_modal.set(None);
                    set_preview_modal.set(None);
                    set_config_snapshot.set(None);
                    set_toast.set(Some(if !conflicts.is_empty() {
                        if is_zh {
                            format!(
                                "{id} 有 {} 个同名技能未同步，请到「知识与技能」处理",
                                conflicts.len()
                            )
                        } else {
                            format!(
                                "{id}: {} skill conflicts. Review in Context & Skills.",
                                conflicts.len()
                            )
                        }
                    } else if reused > 0 {
                        if is_zh {
                            format!("已同步到 {id}，沿用 {reused} 个内容一致的本机技能。")
                        } else {
                            format!("Synced {id}. Kept {reused} matching local skills in place.")
                        }
                    } else if is_zh {
                        format!("已同步到 {id}。新接入的工具请开启新会话。")
                    } else {
                        format!("Synced {id}. Start a new session to pick up the rules.")
                    }));
                }
                Err(e) => set_toast.set(Some(e)),
            }
            refresh_active();
        });
    };
    let save_quick_rule = move || {
        let text = quick_rule.get().trim().to_string();
        if text.is_empty() || saving_rule.get() {
            return;
        }
        let title = text
            .split(['，', ',', '。', '.', '、'])
            .next()
            .unwrap_or(&text)
            .chars()
            .take(24)
            .collect::<String>();
        let scene = quick_scene();
        let msg = t(
            "规则已保存。点击下方工具的「预览」查看效果。",
            "Rule saved. Preview it on a tool below.",
        )
        .to_string();
        set_saving_rule.set(true);
        spawn_local(async move {
            let result=ux::post("/api/items",json!({"kind":"methodology","title":title,"body":text,"scenes":[scene],"priority":"high"})).await;
            set_saving_rule.set(false);
            match result {
                Ok(_) => {
                    set_rule_form.set(false);
                    set_quick_rule.set(String::new());
                    set_toast.set(Some(msg));
                    refresh_active();
                }
                Err(e) => set_toast.set(Some(e)),
            }
        });
    };
    let run_preview_harness = move |id: String| {
        let draft = get_draft(&id);
        spawn_local(async move {
            match ux::post(&format!("/api/harnesses/{id}/preview"), draft.payload()).await {
                Ok(v) => {
                    if let Ok(comp) =
                        serde_json::from_value::<CompiledPreviewDto>(v["compiled"].clone())
                    {
                        set_preview_paths
                            .set(v["plan"]["actions"].as_array().cloned().unwrap_or_default());
                        set_preview_modal.set(Some(comp));
                    }
                }
                Err(e) => set_toast.set(Some(e)),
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
                            "控制台登录已失效。重新打开控制台可获得一次性登录链接，原有数据会保留。",
                            "Your console session has expired. Reopen the console for a fresh sign-in link. Your data is unchanged."
                        )}
                    </p>
                    <div class="subtle" style="margin-bottom:14px;">
                        {move || t(
                            "从菜单栏打开网页版或运行 pcontext web 即可登录。也可以粘贴 pcontext daemon --show-token 显示的令牌。",
                            "Run `pcontext web` or use the menu bar tray for 1-click sign-in, or paste the daemon session token:"
                        )}
                    </div>
                    <div class="row-start" style="margin-bottom:10px;">
                        <input
                            type="password"
                            style="flex:1;"
                            data-enter="session-login"
                            placeholder=move || t("粘贴 64 位会话令牌...", "Paste 64-char session token...")
                            prop:value=move || session_token_input.get()
                            on:input=move |ev| set_session_token_input.set(event_target_value(&ev))
                        />
                        <button id="session-login" class="btn" on:click=move |_| {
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
            <Show when=move||demo_finished.get()>
                <div class="card demo-end">
                    <h2>{move||t("体验结束","Demo ended")}</h2>
                    <p>{move||t("示例服务已关闭。真实的工具配置和资料库保持原样。","The sample service has closed. Your real tools and profile are unchanged.")}</p>
                    <p>{move||t("关闭此页面，打开 PContext 应用或运行 pcontext web 即可开始使用。","Close this page, open the PContext app or run pcontext web to get started.")}</p>
                </div>
            </Show>
            <Show when=move || authenticated.get() && !demo_finished.get()>
                <div class="app-shell" class:demo=move||demo.get()>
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

                        <button type="button" class="sidebar-search" on:click=move |_|search_context()>
                            {icon_search()}<span>{move||t("搜索知识","Search context")}</span><kbd>"⌘ K"</kbd>
                        </button>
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
                                    <span class="pill warn">{move || format!("{} {}",counts.get().out_of_sync,t("待同步","stale"))}</span>
                                </Show>
                                <Show when=move||{ counts.get().out_of_sync==0 && counts.get().bindings>0}>
                                    <span class="pill" title=move||t("已接入","Connected")>{move || counts.get().bindings}</span>
                                </Show>
                            </div>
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
                        <Show when=move||!demo.get() || demo_memories.get()>
                            <button class=move||if active_tab.get()==Tab::Moments{"nav-btn active"}else{"nav-btn"}
                                on:click=move |_|set_active_tab.set(Tab::Moments)>
                                <span class="nav-btn-left">{icon_album()}<span>{move||t("个人记忆","Personal memories")}</span></span>
                                <Show when=move||{memory_requests.get()>0}><span class="pill warn">{move||memory_requests.get()}</span></Show>
                            </button>
                        </Show>

                        <button class=move||if active_tab.get()==Tab::Assets && assets_subtab.get()==AssetsSubTab::Scenes{"nav-btn active"}else{"nav-btn"}
                            on:click=move |_|open_scenes()>
                            <span class="nav-btn-left">{icon_scenes()}<span>{move||t("场景管理","Scenes")}</span></span>
                            <span class="pill">{move||scenes.with(Vec::len)}</span>
                        </button>
                        <button
                            class=move || if active_tab.get() == Tab::Assets && assets_subtab.get()!=AssetsSubTab::Scenes { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_|{if assets_subtab.get_untracked()==AssetsSubTab::Scenes{set_assets_subtab.set(AssetsSubTab::Context);}set_active_tab.set(Tab::Assets);}
                        >
                            <span class="nav-btn-left">
                                {icon_layers()}
                                <span>{move || t("知识与技能", "Context & Skills")}</span>
                            </span>
                            <span class="pill">{move || counts.get().memories + counts.get().methodologies + counts.get().skills}</span>
                        </button>

                        <button class=move||if active_tab.get()==Tab::Learning{"nav-btn active"}else{"nav-btn"}
                            on:click=move |_|set_active_tab.set(Tab::Learning)>
                            <span class="nav-btn-left">{icon_sparkles()}<span>{move||t("经验与调用","Experience")}</span></span>
                        </button>
                        <div class="nav-section">{move || t("安全与系统", "Security")}</div>

                        <button
                            class=move || if active_tab.get() == Tab::Vault { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| set_active_tab.set(Tab::Vault)
                        >
                            <span class="nav-btn-left">
                                {icon_shield()}
                                <span>{move || t("个人保险库", "Vault")}</span>
                            </span>
                            <span class=move || if vault_unlocked.get() { "pill ok" } else { "pill" }>
                                {move || if vault_unlocked.get() { t("已解锁", "Open") } else { t("锁定", "Locked") }}
                            </span>
                        </button>

                        <button class=move||if active_tab.get()==Tab::Transfer{"nav-btn active regular-only"}else{"nav-btn regular-only"}
                            on:click=move |_|{incoming_transfer.set(false);set_active_tab.set(Tab::Transfer)}>
                            <span class="nav-btn-left">
                                <svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                                    <path d="M4 7h16m-4-4 4 4-4 4M20 17H4m4-4-4 4 4 4"/>
                                </svg>
                                {move||t("备份与换机","Transfer")}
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
                            <div class="subtle mono home-path" title=move||home_path.get()>
                                {move || if demo.get(){t("临时资料库 · 退出清理","Temporary · removed on exit").to_owned()}else if standard_home.get(){"~/.pcontext".to_owned()}else{home_path.get()}}
                            </div>
                        </div>
                    </aside>

                <Show when=move || toast.get().is_some()>
                    <div class="toast-floating" role="status" aria-live="polite">
                        <span>{move || toast.get().unwrap_or_default()}</span>
                        <button class="btn ghost xs" aria-label=move||t("关闭提示","Dismiss message") data-dismiss="" on:click=move |_| set_toast.set(None)>"×"</button>
                    </div>
                </Show>
                    // Centered Main Viewport
                    <div class="main-wrap">
                        <main class="main">
                            <Show when=move||demo.get()>
                                <div class="demo-note">
                                    <div>
                                        <strong>{move||if demo_memories.get(){t("个人记忆体验 · 虚构示例","Personal memories · Fictional examples")}else if demo_tools.get(){t("工具提炼体验 · 临时资料库","Tool trial · Temporary profile")}else{t("体验模式 · 临时示例","Demo · Temporary profile")}}</strong>
                                        <div>{move||if ending_demo.get(){t("退出后将删除这次体验中的修改。","Your changes to this demo will be deleted.")}
                                            else if demo_memories.get(){
                                                t("示例照片由 AI 生成。退出后清空临时资料，只有确认发送文字才会调用真实模型。","AI-generated samples. Demo data is removed on exit. Only sending text calls a real model.")
                                            }
                                            else if demo_tools.get(){
                                                if counts.get().out_of_sync>0 {t("已批准。同步后可以查看三个临时指令文件。","Approved. Sync and compare three temporary instruction files.")}
                                                else if counts.get().pending_inbox>0 {t("先核对原话。勾选跨项目共享并批准，就能在临时工具里查看效果。","Check the quote. Share across projects and approve to try it with these temporary tools.")}
                                                else {t("只使用临时指令文件。发送后会调用真实模型，可能消耗账户额度。请勿输入隐私信息。","Uses temporary instruction files. Sending a passage may use your model quota. Enter sample data only.")}
                                            }
                                            else{match demo_step(){
                                            Tab::Inbox=>t("在收件箱展开「发布检查」，选「保留原 ID 更新」。请勿填写真实资料。","In the inbox, compare the release rule and update its original ID. Use sample data only."),
                                            Tab::Overview=>t("规则已变更。在「工具与挂载」中一键同步，再查看两份文件。","A rule changed. Sync all tools on the dashboard, then compare the files."),
                                            _=>t("打开 Codex 和 Claude Code 的指令文件，对照两边的发布规则。","Compare the release rule in the Codex and Claude Code instruction files.")
                                        }}}</div>
                                    </div>
                                    <div class="row-start">
                                        <Show when=move||ending_demo.get() fallback=move||view!{
                                            <Show when=move||!demo_memories.get() && active_tab.get()!=demo_step() && (!demo_tools.get() || counts.get().out_of_sync>0 || demo_step()!=Tab::Overview)>
                                                <button class="btn sm" on:click=move |_|set_active_tab.set(demo_step())>
                                                    {move||match demo_step(){Tab::Inbox=>t("去审核","Review"),Tab::Overview=>t("去同步","Go to sync"),_=>t("看文件","View files")}}
                                                </button>
                                            </Show>
                                            <button class="btn sm secondary" on:click=move |_|set_ending_demo.set(true)>{move||t("结束体验","End demo")}</button>
                                        }>
                                            <button class="btn ghost sm" data-dismiss="" on:click=move |_|set_ending_demo.set(false)>{move||t("取消","Cancel")}</button>
                                            <button class="btn danger sm" on:click=move |_|spawn_local(async move{
                                                match ux::post("/api/demo/finish",json!({})).await{
                                                    Ok(_)=>{
                                                        events.with_value(|s|if let Some(s)=s{s.close();});
                                                        set_demo_finished.set(true);
                                                    }
                                                    Err(e)=>set_toast.set(Some(e)),
                                                }
                                            })>{move||t("确认结束","Confirm exit")}</button>
                                        </Show>
                                    </div>
                                </div>
                                <Show when=move||demo_memories.get() && active_tab.get()==Tab::Vault>
                                    <div class="page-header">
                                        <div><h2 class="page-title">{move||t("个人保险库","Personal vault")}</h2>
                                        <div class="page-desc">{move||t("切换工具，对比同一份虚构资料在不同权限下的目录。管理真实资料请打开正式资料库。","Switch tools to compare permissions on the same fictional collection. Manage your own items in a regular profile.")}</div></div>
                                        <button class="btn secondary sm" on:click=move |_|set_active_tab.set(Tab::Moments)>{move||t("回到个人记忆","Back to memories")}</button>
                                    </div>
                                    <vault_view::VaultDirectory lang=lang budgets=binding_budgets/>
                                </Show>
                                <Show when=move||active_tab.get()==Tab::Settings || (active_tab.get()==Tab::Vault && !demo_memories.get())>
                                    <div class="card">
                                        <h3>{move||t("仅在正式资料库中开放","Available in your regular profile")}</h3>
                                        <p class="muted">{move||if demo_memories.get(){t("个人记忆体验可用已安装的客户端整理示例文字。模型 API 和换机请在正式资料库中设置。","Use installed clients for this trial. Configure API access and transfer in your regular profile.")}else if demo_tools.get(){t("此体验仅开放短文提炼。会话、默认提炼设置和保险库保留在正式资料库。","This trial only processes your passage. Sessions, settings and vault remain in your own profile.")}else{t("体验模式使用预置的示例和待审建议。请在正式资料库试用模型提炼、保险库和换机。","The demo uses prepared examples. Try model distillation, the vault and migration in your own profile.")}}</p>
                                        <button class="btn sm" on:click=move |_|set_active_tab.set(if demo_memories.get(){Tab::Moments}else{Tab::Inbox})>{move||if demo_memories.get(){t("回到个人记忆","Back to memories")}else{t("试用收件箱","Try the inbox")}}</button>
                                    </div>
                                </Show>
                            </Show>
                            <Show when=move||{memory_requests.get()>0 && active_tab.get()!=Tab::Moments && vault_unlocked.get()}>
                                <div class="approval-banner row">
                                    <strong>{move||t("有工具申请查看个人记忆。你可以逐条选择允许发送的内容。","A tool requested personal memories. Choose what to share.")}</strong>
                                    <button class="btn sm" on:click=move |_|set_active_tab.set(Tab::Moments)>{move||t("查看记忆申请","Review memory request")}</button>
                                </div>
                            </Show>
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
                                                set_active_tab.set(if unlock_alert.get_untracked().is_some_and(|(_,id,_)|id=="personal-memory"){Tab::Moments}else{Tab::Vault});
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
                                                " ("<span>{scenes::display_names(std::slice::from_ref(&ap.scene))}</span>") → "
                                                <strong>{ap.item_label.clone()}</strong>
                                                " "<span class="subtle mono">{ap.item_id.clone()}</span>
                                            </div>
                                            <div class="muted" style="margin-bottom:12px;">
                                                {move || t("用途：", "Reason: ")} {ap.reason.clone()}
                                                " · " {move || t("字段：", "Fields: ")}
                                                {if ap.fields.is_empty() { "-".to_string() } else { ap.fields.join(", ") }}
                                                {move || if has_blob {
                                                    t(" · 含临时文件，最多 60 秒", " · File access for at most 60s")
                                                } else {
                                                    ""
                                                }}
                                            </div>
                                            <div class="row-start">
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let id = req_id_ok.clone();
                                                    let msg = t("已提交本次审批", "Approval submitted").to_string();
                                                    spawn_local(async move {
                                                        if let Err(e)=crate::ux::read_response(Request::post(&format!("/api/approvals/{id}/decide"))
                                                            .json(&json!({"approved": true, "ttl_seconds": 60}))
                                                            .unwrap()
                                                            .send()
                                                            .await).await{set_toast.set(Some(e));return;}
                                                        set_toast.set(Some(msg));
                                                        refresh_active();
                                                    });
                                                }>{move || t("允许本次", "Allow once")}</button>
                                                <button class="btn danger sm" on:click=move |_| {
                                                    let id = req_id_deny.clone();
                                                    let msg = t("已拒绝此次访问请求", "Request denied").to_string();
                                                    spawn_local(async move {
                                                        if let Err(e)=crate::ux::read_response(Request::post(&format!("/api/approvals/{id}/decide"))
                                                            .json(&json!({"approved": false}))
                                                            .unwrap()
                                                            .send()
                                                            .await).await{set_toast.set(Some(e));return;}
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
                                <Show when=move || !demo_tools.get()>
                                <div class="page-header">
                                    <div>
                                        <h2 class="page-title">{move || t("工具与挂载", "Workspace")}</h2>
                                        <div class="page-desc">
                                            {move || t(
                                                "选择每个 AI 工具可以使用的规则、偏好和技能。",
                                                "Choose the rules, preferences and skills each tool can use."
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
                                        <button class="btn sm regular-only" on:click=move |_| open_adapter_modal_for_create()>
                                            {icon_plus()}
                                            <span>{move || t("添加其他工具", "Add Tool")}</span>
                                        </button>
                                    </div>
                                </div>

                                </Show>
                                // Out-of-Sync Reproject Banner
                                <Show when=move || !out_of_sync.get().is_empty() || !project_issues.get().is_empty()>
                                    <div class="sync-banner row">
                                        <div>
                                            <strong>
                                                {move || {
                                                    let list = out_of_sync.get();
                                                    if list.is_empty(){return t("项目规则有更新","Project rules need syncing").to_string();}
                                                    if lang.get() == Lang::Zh {
                                                        format!("{} 个工具待同步 · {}", list.len(), list.join(", "))
                                                    } else {
                                                        format!("{} harness(es) out of sync: {}", list.len(), list.join(", "))
                                                    }
                                                }}
                                            </strong>
                                            <div class="subtle">
                                                {move || if project_issues.get().is_empty(){t("同步只应用已保存的配置，草稿需在对应工具上单独应用。","Sync applies saved settings only. Apply drafts on each tool.").to_string()}
                                                   else{project_issues.get().join(" · ")}}
                                            </div>
                                        </div>
                                        <button class="btn sm" on:click=move |_| {
                                            let is_zh = lang.get() == Lang::Zh;
                                            spawn_local(async move {
                                                let message=match ux::post("/api/harnesses/reproject-all",json!({})).await {
                                                    Ok(v)=>{
                                                        let n=v["reprojected"].as_array().map(|a|a.len()).unwrap_or(0);
                                                        let issues:Vec<String>=serde_json::from_value(v["errors"].clone()).unwrap_or_default();
                                                        if issues.is_empty(){if is_zh{format!("已同步 {n} 个工具或项目")}else{format!("Synced {n} tools or projects")}}
                                                        else if is_zh{format!("完成 {n} 项，{} 项需处理 · {}",issues.len(),issues[0])}
                                                        else{format!("Synced {n}, {} need attention · {}",issues.len(),issues[0])}
                                                    },
                                                    Err(e)=>e,
                                                };
                                                set_toast.set(Some(message));
                                                refresh_active();
                                            });
                                        }>{move || t("一键全部同步", "Sync All")}</button>
                                    </div>
                                </Show>

                                <Show when=move || demo_tools.get()>
                                    <sync_panel::ToolTrial lang=lang installed=native_status
                                        refresh=Callback::new(move |_|fetch_settings())
                                        choose=Callback::new(move |id:String|{
                                            shortcut.set(id);
                                            set_active_tab.set(Tab::Inbox);
                                        })/>
                                </Show>
                                <Show when=move || !demo_tools.get()>
                                // Compact 5-cell Metric Strip (Zero visual bloat)
                                <Show when=move||{counts.get().bindings>0 || onboarding_dismissed.get()}>
                                <div class="metric-strip">
                                    <button class="metric-cell" on:click=move |_| set_active_tab.set(Tab::Overview)>
                                        <div class="metric-label">{move || t("已接入工具", "Bound Harnesses")}</div>
                                        <div class="metric-val">{move || counts.get().bindings}</div>
                                    </button>
                                    <button class="metric-cell" on:click=move |_| {
                                        set_assets_subtab.set(AssetsSubTab::Context);
                                        set_active_tab.set(Tab::Assets);
                                    }>
                                        <div class="metric-label">{move || t("规则与偏好", "Rules & Preferences")}</div>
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

                                </Show>
                                <Show when=move||counts.get().bindings==0 && !onboarding_dismissed.get()>
                                    <section class="onboarding-banner">
                                        <div class="row">
                                            <div class="eyebrow">{icon_sparkles()} {move||t("初次使用","GET STARTED")}</div>
                                            <button class="btn ghost xs" on:click=move |_|{
                                                ux::save_preference("pc-start-hidden","yes");set_onboarding_dismissed.set(true);
                                            }>{move||t("收起引导","Hide guide")}</button>
                                        </div>
                                        <div class="intro-layout">
                                        <div>
                                        <h3>{move||if counts.get().memories+counts.get().methodologies>0{
                                            t("已有规则可以使用，先看看工具会读到什么","Preview the rules your tools will receive")
                                        }else{t("从一条常用规则开始","Start with one rule you use often")}}</h3>
                                        <p>{move||t("先查看现有指令，或给常用场景添加一条规则。预览后再决定接入哪些工具。","Import existing instructions or add a rule. Preview the result before connecting a tool.")}</p>
                                        <div class="row-start">
                                            <button class="btn sm" on:click=move |_|set_active_tab.set(Tab::AgentFiles)>{icon_file_code()}{move||t("查看本机指令","Open Agent Files")}</button>
                                            <button class="btn secondary sm" on:click=move |_|{
                                                set_rule_form.update(|v|*v = !*v); request_animation_frame(||ux::focus("quick-rule"));
                                            }>{icon_plus()}{move||t("写一条规则","Write a rule")}</button>
                                            <button class="btn ghost sm" on:click=move |_|{set_assets_subtab.set(AssetsSubTab::Skills);set_active_tab.set(Tab::Assets);}>{move||t("导入本机 Skills","Import skills")}</button>
                                                <button class="btn ghost sm regular-only" on:click=move |_|{incoming_transfer.set(true);set_active_tab.set(Tab::Transfer);}>{move||t("从旧电脑迁入","Import from old computer")}</button>
                                        </div>
                                        </div>
                                        <button type="button" class="sample-rule" on:click=move |_|{
                                            if quick_rule.get().trim().is_empty(){
                                                set_quick_rule.set(t("改数据库前，先备份并在测试库演练回滚。","Before a database change, back up the data and test rollback.").into());
                                            }
                                            set_rule_form.set(true);
                                            request_animation_frame(||ux::focus("quick-rule"));
                                        }>
                                            <span class="row"><span class="sample-label">{icon_file_code()} {move||t("示例规则","Example")}</span>
                                            <span class="sample-link">{move||t("试填 ↙","Try ↙")}</span></span>
                                            <span class="sample-body">{move||t("改数据库前，先备份并在测试库演练回滚。","Before a database change, back up the data and test rollback.")}</span>
                                        </button>
                                        </div>
                                        <Show when=move||rule_form.get()>
                                            <div class="quick-rule">
                                                <div class="scene-field-head quick-scene">
                                                    <label for="quick-scene">{move||t("规则归属","Scene for this rule")}</label>
                                                    <select id="quick-scene" prop:value=quick_scene on:change=move|e|quick_target.set(event_target_value(&e))>
                                                        <For each=move||scenes.get() key=SceneDto::key children=move|s|{
                                                            let id=s.id.clone();
                                                            view!{<option value=s.id.clone() selected=move||quick_scene()==id>{s.display(lang)}</option>}
                                                        }/>
                                                    </select>
                                                    <NewScene/>
                                                </div>
                                                <div class="row-start">
                                                    <input id="quick-rule" aria-label=move||t("常用规则","Rule") data-enter="quick-save" type="text" maxlength="600"
                                                        prop:value=move||quick_rule.get() on:input=move |ev|set_quick_rule.set(event_target_value(&ev))
                                                        placeholder=move||t("例如，修改数据库前先备份并验证回滚。","For example, back up the database before every migration.")/>
                                                    <button class="btn sm" id="quick-save" disabled=move||saving_rule.get()||quick_rule.get().trim().is_empty()
                                                        on:click=move |_|save_quick_rule()>{move||t("保存规则","Save rule")}</button>
                                                </div>
                                            </div>
                                        </Show>
                                    </section>
                                </Show>
                                <Show when=move||counts.get().bindings==0 && onboarding_dismissed.get()>
                                    <button class="btn ghost xs" style="margin-bottom:12px" on:click=move |_|{ux::save_preference("pc-start-hidden","no");set_onboarding_dismissed.set(false);}>{move||t("显示上手引导","Show setup guide")}</button>
                                </Show>
                                // Collapsible Route Check Panel
                                <Show when=move || show_route_diag.get()>
                                    <div class="card">
                                        <h3>{move || t("上下文路由诊断器", "Context Route Diagnostic")}</h3>
                                        <div class="row-start" style="margin-bottom:10px;">
                                            <select
                                                prop:value=move || route_harness.get()
                                                on:change=move |ev| {set_route_result.set(None);set_route_harness.set(event_target_value(&ev));}
                                            >
                                                <For
                                                    each=move || harnesses.get()
                                                    key=|h| h.id.clone()
                                                    children=move |h| {let id=h.id.clone();view! { <option value=h.id selected=move||route_harness.get()==id>{h.display_name}</option> }}
                                                />
                                            </select>
                                            <div class="search-box">
                                                {icon_search()}
                                                <input
                                                    type="text"
                                                    data-enter="route-submit"
                                                    placeholder=move || t("输入关键词，如「备份」或 Rust", "Enter a sample task to test matched rules & skills...")
                                                    prop:value=move || route_query.get()
                                                    on:input=move |ev| {set_route_result.set(None);set_route_query.set(event_target_value(&ev));}
                                                />
                                            </div>
                                            <button id="route-submit" class="btn sm" on:click=move |_| {
                                                let h = route_harness.get();
                                                let q = route_query.get();
                                                let draft=get_draft(&h);
                                                let preview=!bindings.get().iter().any(|b|b.harness==h)||is_dirty(&h);
                                                let err_msg = t("诊断失败，请核对所选场景", "Check the selected scenes and retry").to_string();
                                                spawn_local(async move {
                                                    let resp = Request::post("/api/route-check")
                                                        .json(&json!({"harness": h, "query": q, "draft": if preview{Some(draft.payload())}else{None}}))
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
                                                        <span class="pill accent">{format!("Scenes: {}", scenes::names(scenes,&res.resolved_scenes,lang.get()))}</span>
                                                        <span class="pill ok">{format!("{} / {} tok", res.token_budget.used, res.token_budget.max)}</span>
                                                        <span class="pill">{vault_policy_badge(&res.vault_policy,lang.get())}</span>
                                                        {res.vault_scope.into_iter().map(|(id,policy)|view!{<span class="pill">{id}" · "{vault_policy_badge(&policy,lang.get())}</span>}).collect_view()}
                                                    </div>
                                                    {res.draft.then(||view!{<p class="subtle">{move||t("按尚未应用的场景模拟，实际挂载未更改。","Simulated with the draft. No binding changed.")}</p>})}
                                                    {res.matched_items.is_empty().then(||view!{<p class="muted">{move||t("当前场景没有命中规则或偏好。试试更短的关键词。","No matching entries here. Try a shorter search term.")}</p>})}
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

                                <div class="row tools-heading">
                                    <h3>{move||format!("{} · {}", t("工具目录","Tools"), harnesses.with(Vec::len))}</h3>
                                    <div class="search-box" style="max-width:330px">
                                        {icon_search()}
                                        <input type="search" id="tool-search" aria-label=move||t("搜索全部工具","Search all tools")
                                            placeholder=move||t("搜索全部工具名称或 ID","Search all tools by name or ID")
                                            prop:value=move||tool_query.get() on:input=move|ev|set_tool_query.set(event_target_value(&ev)) />
                                    </div>
                                    <Show when=move||{ remaining_tools()>0 && tool_query.get().trim().is_empty() }>
                                        <button class="btn ghost xs" on:click=move |_|set_show_all_tools.update(|v|*v = !*v)>
                                            {move||if show_all_tools.get(){t("收起其他工具","Show fewer tools").to_string()}else{format!("{} ({})",t("显示其他工具","Other tools"),remaining_tools())}}
                                        </button>
                                    </Show>
                                </div>
                                <Show when=move||!tool_query.get().is_empty() && visible_tools().is_empty()>
                                    <p class="muted">{move||t("未找到匹配的工具。可以清空搜索或添加自定义工具。","No matches. Clear the search or add a custom tool.")}</p>
                                </Show>
                                <div class="harness-grid">
                                    <For
                                        each=visible_tools
                                        key=|h| (h.id.clone(),h.installed,h.display_name.clone(),h.source.clone(),h.capabilities.clone())
                                        children=move |h| {
                                            let hid = h.id.clone();
                                            let dname = h.display_name.clone();
                                            let (av_letter, av_cls) = harness_avatar_meta(&hid);
                                            let is_custom = h.source == "declarative";
                                            let caps = h.capabilities;
                                            let has_rules = caps.iter().any(|c| matches!(c.as_str(), "instructions" | "bundle"));
                                            let is_gemini = hid == "gemini";
                                            let initials = if av_letter == "✦" && !is_custom {
                                                dname.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase()
                                            } else { av_letter.to_string() };
                                            let installed = h.installed;

                                            let dirty_key=hid.clone();
                                            let reset_key=hid.clone();
                                            let issues_key=hid.clone();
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
                                                    // Connection status
                                                    <div class="row">
                                                        <div class="row-start" style="gap:11px;">
                                                            <span class=av_cls>{initials}</span>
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
                                                                    let vp = binding_budgets.with(|map|map.get(&b.harness).map(|entry|entry.vault_policy.clone()).unwrap_or_else(||"deny".into()));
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

                                                    <div class="subtle">{move||caps.iter().map(|c|match c.as_str(){
                                                        "instructions"=>t("指令文件","Rules"),
                                                        "bundle"=>t("按需指令包","Context skill"),
                                                        "sessions"=>t("会话提炼","Sessions"),
                                                        "skills"=>"Skills",
                                                        _=>"MCP",
                                                    }).collect::<Vec<_>>().join("  ·  ")}</div>
                                                    {is_gemini.then(||view!{<div class="issue-text">{move||t("Antigravity 也可能读取 GEMINI.md。需要隔离时，在配置中关闭写入指令文件。","Antigravity may also read GEMINI.md. Disable the instruction file in Configure for separate scopes.")}</div>})}
                                                    // Scene selection
                                                    <div>
                                                        <div class="scene-field-head">
                                                            <span class="subtle">{move || t("允许读取的场景", "Allowed scenes")}</span>
                                                            <NewScene/>
                                                        </div>
                                                        <div class="chips">
                                                            <For
                                                                each=move || scenes.get()
                                                                key=SceneDto::key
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
                                                                                    let entry = map.entry(hkey).or_insert_with(new_draft);
                                                                                    if let Some(pos) = entry.scenes.iter().position(|x| x == &sid) {
                                                                                        if entry.scenes.len() > 1 {
                                                                                            entry.scenes.remove(pos);
                                                                                entry.allowed_scenes.retain(|id|id!=&sid);
                                                                                        }
                                                                                    } else {
                                                                                        entry.scenes.push(sid);
                                                                                    }
                                                                                });
                                                                            }
                                                                            title=sc.description.clone()
                                                                         data-scene=sc.id.clone()>{sc.display(lang)}</button>
                                                                    }
                                                                }
                                                            />
                                                        </div>
                                                    </div>

                                                    <Show when=move || is_dirty(&dirty_key)>
                                                        <div class="draft-indicator row">
                                                            <span>{move || t("有未应用的更改","Unapplied changes")}</span>
                                                            <button class="btn ghost xs" on:click={
                                                                let key=reset_key.clone();move |_|{
                                                                    if let Some(b)=bindings.get().iter().find(|b|b.harness==key){
                                                                        set_harness_drafts.update(|map|{map.insert(key.clone(),HarnessDraft::from(b));});
                                                                    }
                                                                }
                                                            }>{move||t("撤销更改","Discard")}</button>
                                                        </div>
                                                    </Show>
                                                    {move||binding_budgets.get().get(&issues_key).and_then(|budget|{
                                                        if budget.issues.is_empty(){return None;}
                                                        let issues=budget.issues.join(" · ");
                                                        let conflicts=issues.contains("Skill conflict");
                                                        let issues=if lang.get()==Lang::Zh {issues.replace("Skill conflict: ","同名技能未同步 · ").replace("File changed: ","文件待更新 · ").replace("Stale link: ","旧链接 · ").replace("Missing link: ","链接缺失 · ")}else{issues};
                                                        Some(view!{<div class="issue-text">
                                                            <span>{issues}</span>
                                                            {conflicts.then(||view!{<button class="btn ghost xs" on:click=move |_|{set_assets_subtab.set(AssetsSubTab::Skills);set_active_tab.set(Tab::Assets);}>
                                                                {move||t("处理同名技能","Review skills")}</button>})}
                                                        </div>})
                                                    })}
                                                    // Token budget of the last applied configuration.
                                                    {move || binding_budgets.get().get(&hid_bud).filter(|_| has_rules && get_draft(&hid_bud).static_instructions).cloned().map(|bud| {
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
                                                                        format!("首屏 {} · 手写已有 {} · 按需 {}", bud.included_items, bud.existing_items, bud.omitted_items)
                                                                    } else {
                                                                        format!("Inline {} · Existing {} · MCP {}", bud.included_items, bud.existing_items, bud.omitted_items)
                                                                    }}</span>
                                                                </div>
                                                                <div class="budget-bar">
                                                                    <div class=cls style=format!("width:{pct}%;")></div>
                                                                </div>
                                                            </div>
                                                        }
                                                    })}

                                                    // Actions for the current draft
                                                    <div class="harness-footer">
                                                        {move || {
                                                            let is_bound = bindings.get().iter().any(|b| b.harness == hid_bound_act);
                                                                let quick_distill = !demo.get() && NATIVE_TOOLS.contains(&hid_bound_act.as_str()) && bindings.with(|all|all.iter().any(|b|b.enabled && b.harness==hid_bound_act));
                                                                let via_id=hid_bound_act.clone();
                                                            let is_stale = binding_budgets.get().get(&hid_bound_act).map(|b| b.out_of_sync).unwrap_or(false);
                                                            let dirty=is_dirty(&hid_bound_act);
                                                            let working=pending_harness.get().is_some();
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
                                                                                <button class="btn sm" disabled=working on:click=move |_| run_preview_harness(id_a.clone())>
                                                                                    {move || t("接入此工具", "Attach")}
                                                                                </button>
                                                                            }.into_any()
                                                                        } else if dirty {
                                                                            view! {<button class="btn sm" disabled=working on:click=move |_|run_attach_harness(id_a.clone())>{move||t("应用更改","Apply changes")}</button>}.into_any()
                                                                        } else if is_stale {
                                                                            view! {
                                                                                <button class="btn sm" disabled=working on:click=move |_| run_attach_harness(id_a.clone())>
                                                                                    {move || t("同步更新", "Sync Update")}
                                                                                </button>
                                                                            }.into_any()
                                                                        } else {
                                                                            view! {
                                                                                <button class="btn secondary sm" disabled=working on:click=move |_| run_attach_harness(id_a.clone())>
                                                                                    {move || t("重新同步", "Resync")}
                                                                                </button>
                                                                            }.into_any()
                                                                        }}

                                                                        <button class="btn secondary sm" on:click=move |_| {
                                                                            set_config_snapshot.set(Some((id_c.clone(),get_draft(&id_c))));
                                                                            set_config_harness_modal.set(Some((id_c.clone(), dn_c.clone())));
                                                                        }>{move || t("配置", "Configure")}</button>

                                                                        <button class="btn ghost sm" on:click=move |_| run_preview_harness(id_p.clone())>
                                                                            {move || t("预览", "Preview")}
                                                                        </button>
                                                                        {quick_distill.then(||view!{
                                                                            <button class="btn ghost sm dispatch-shortcut" disabled=working on:click=move |_|{
                                                                                shortcut.set(via_id.clone());
                                                                                set_active_tab.set(Tab::Inbox);
                                                                            }>{icon_sparkles()}{move||t("用它提炼","Distill with tool")}</button>
                                                                        })}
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
                                                                                                if let Err(e)=ux::post(&format!("/api/harnesses/{target}/detach"),json!({})).await{set_toast.set(Some(e));return;}
                                                                                                set_harness_drafts.update(|d|{d.remove(&target);});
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
                                                                                                    if let Err(e)=crate::ux::read_response(Request::delete(&format!("/api/adapters/{tid}")).send().await).await{set_toast.set(Some(e));return;}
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
                                                "大模型提出建议，你对照原话决定是否长期保留。",
                                                "Review suggested rules and preferences against the original messages. Only approved entries enter your library."
                                            )}
                                        </div>
                                    </div>
                                </div>
                                <sync_panel::SyncPanel lang=lang scenes=scenes sources=harvest_sources saved=saved_distill demo=demo demo_tools=demo_tools vault_unlocked=vault_unlocked
                                    bindings=bindings budgets=binding_budgets shortcut=shortcut native_status=native_status
                                    on_settings=Callback::new(move |_|set_active_tab.set(Tab::Settings))
                                    on_done=Callback::new(move |_|{fetch_inbox();fetch_overview();}) />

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

                                    <Show when=move || !inbox_show_all.get() && inbox.with(|rows|rows.iter().any(InboxCandidateDto::batchable))>
                                        <div class="row-start">
                                            <button class="btn ghost sm" on:click=move |_| {
                                                let all_ids: HashSet<String> = inbox
                                                    .get()
                                                    .into_iter()
                                                    .filter(InboxCandidateDto::batchable)
                                                    .map(|c| c.id)
                                                    .collect();
                                                set_inbox_selected.set(all_ids);
                                            }>{move || t("全选", "Select All")}</button>
                                            <Show when=move || !inbox_selected.get().is_empty()>
                                                <button class="btn ok sm" on:click=move |_|batch("approve")>
                                                    {move||format!("{} ({})",if batch_confirm.get().as_deref()==Some("approve"){t("确认批量批准","Confirm approval")}else{t("批量批准","Approve")},inbox_selected.get().len())}
                                                </button>
                                                <button class="btn danger sm" on:click=move |_|batch("dismiss")>
                                                    {move||if batch_confirm.get().as_deref()==Some("dismiss"){t("确认批量忽略","Confirm dismissal")}else{t("批量忽略","Dismiss")}}
                                                </button>
                                                <button class="btn ghost xs" on:click=move |_|set_inbox_selected.set(HashSet::new())>{move||t("取消选择","Clear")}</button>
                                            </Show>
                                        </div>
                                    </Show>
                                </div>

                                <div class="card card-flush">
                                    <Show when=move || inbox.get().is_empty()>
                                        <div class="empty-state">
                                            <div class="empty-icon">{icon_inbox()}</div>
                                            <div class="empty-title">{move || t("暂无待审内容", "Nothing to review")}</div>
                                            <div class="empty-sub">
                                                {move || t(
                                                    "送审的建议会出现在这里。你可以核对原话、修改或忽略，再决定哪些内容要长期保留。",
                                                    "When suggestions arrive, check the evidence, edit or dismiss them and decide what to keep."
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
                                                trigger:c.guidance.trigger.clone(),rationale:c.guidance.rationale.clone(),except:c.guidance.except.clone(),
                                                share_across_projects:false,project_dir:String::new(),
                                                title: c.title.clone(),
                                                body: c.body.clone(),
                                                scenes: c.scenes.clone(),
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
                                            let cid_compare=cid.clone();
                                            let cid_replace=cid.clone();
                                            let d_replace=init_draft.clone();
                                            let cid_dis = cid.clone();
                                            let cid_hint = cid.clone(); let body_hint = c.body.clone();
                                            let is_project=c.guidance.project.is_some();
                                            let needs_scope=c.guidance.project.as_ref().is_some_and(|p|p.unassigned());
                                            let scope_key=StoredValue::new(cid.clone());
                                            let scope_default=StoredValue::new(init_draft.clone());
                                            let scope_draft=move || get_ed(&scope_key.get_value(),&scope_default.get_value());
                                            let library_only=move || {
                                                let ed=scope_draft();
                                                needs_scope && !ed.share_across_projects && ed.assigned_project().is_none()
                                            };
                                            let is_flow=c.guidance.origin=="workflow";
                                            let is_shared=c.guidance.origin=="cross-project";

                                            view! {
                                                <div class=if is_hint { "list-row vault-hint-row" } else { "list-row" } style="flex-direction:column; gap:10px;">
                                                    <div class="row" style="width:100%; align-items:flex-start;">
                                                        <div class="list-row-left">
                                                            {c.batchable().then(|| view! {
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
                                                                        view! { <span class="pill accent">{move|| if k=="methodology"{t("行为准则","Rule")}else{t("偏好","Preference")}}</span> }.into_any()
                                                                    }}
                                                                    <span class="pill">{crate::ux::priority(&c.priority,lang.get())}</span>
                                                                    {(!is_pending).then(|| view! { <span class="pill ok">{c.status.clone()}</span> })}
                                                                    <strong style="font-size:13.5px;">{if is_hint{format!("{} · {}",t("检测到敏感信息","Sensitive data detected"),c.proposed_by.trim_start_matches("scrubber:"))}else{c.title.clone()}}</strong>
                                                                </div>
                                                                {if is_hint{
                                                                    view!{<div class="muted">{move||t("已过滤原值。如需保留，请在保险库中重新填写。","The original value was removed. Enter it in the vault to keep it.")}</div>}.into_any()
                                                                }else if c.body!=c.title{
                                                                    view!{<ReadMore text=c.body.clone() lang=lang/>}.into_any()
                                                                }else{().into_any()}}
                                                                <div class="subtle mono" style="margin-top:5px;">
                                                                    {format!("{} · {}{}", scenes::names(scenes,&c.scenes,lang.get()), if c.proposed_by=="distill:preview" {t("试提炼","Passage")} else {c.proposed_by.trim_start_matches("distill:")}, c.source_model.as_ref().map(|m|format!(" · {m}")).unwrap_or_default())}
                                                                </div>
                                                                <div class="pc-evidence">
                                                                    {c.guidance.project.as_ref().filter(|p|!p.unassigned()).map(|project|view!{<span class="pill accent">{t("仅项目","Project only")} " · " {project.label()}</span>})}
                                                                    {(needs_scope && !is_pending).then(||view!{<span class="pill">{t("待关联项目","Project not assigned")}</span>})}
                                                                    {c.guidance.reviewed.then(||view!{<span class="pill ok">{t("模型已复核","Model reviewed")}</span>})}
                                                                    {is_flow.then(||view!{<span class="pill warn">{t("根据操作推断","From activity")}</span>})}
                                                                    {is_shared.then(||view!{<span class="pill warn">{t("跨项目共享建议","Proposed across projects")}</span>})}
                                                                </div>
                                                                {(!c.guidance.trigger.is_empty()).then(||view!{<div class="muted">{t("适用于","Use when")} " · " {c.guidance.trigger.clone()}</div>})}
                                                                {(!c.guidance.except.is_empty()).then(||view!{<div class="muted">{t("例外","Except")} " · " {c.guidance.except.clone()}</div>})}
                                                                {(!c.guidance.rationale.is_empty()).then(||view!{<div class="muted">{t("依据","Reason")} " · " {c.guidance.rationale.clone()}</div>})}
                                                                <div>{c.source_quote.clone().map(|quote|view!{
                                                                    <details class="source-quote"><summary>{if is_flow{t("核对操作记录","Review steps")}else{t("核对原话","View evidence")}}</summary><blockquote>{quote}</blockquote></details>
                                                                })}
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
                                                                            set_vault_prefill_hint.set(Some((hid.clone(),hbody.clone())));
                                                                            set_vault_subtab.set(VaultSubTab::Items);
                                                                            set_active_tab.set(Tab::Vault);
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
                                                                                let id = ca.clone();
                                                                                let msg = if library_only(){t("已收藏。可在「经验与调用」里指定项目。","Saved. Assign a project under Experience.")}
                                                                                else if ed.skill_slug.is_empty(){t("已批准入库","Approved")}else{t("已保存为 Skill","Saved as Skill")}.to_string();
                                                                                spawn_local(async move {
                                                                                    if let Err(e)=crate::ux::read_response(Request::post(&format!("/api/inbox/{id}/approve"))
                                                                                        .json(&json!({"trigger":ed.trigger,"except":ed.except,"rationale":ed.rationale,"project_dir":ed.assigned_project(),"share_across_projects":ed.share_across_projects,"title": ed.title, "body": ed.body, "scenes": ed.scenes, "kind": ed.kind, "priority": ed.priority,"promote_as_skill":ed.skill_slug}))
                                                                                        .unwrap()
                                                                                        .send()
                                                                                        .await).await{set_toast.set(Some(e));return;}
                                                                                    set_inbox_expanded_edit.set(None);
                                                                                    set_toast.set(Some(msg));
                                                                                    fetch_inbox();
                                                                                    fetch_overview();
                                                                                });
                                                                            }>{move || if library_only(){t("仅收藏","Save locally")}else{t("批准", "Approve")}}</button>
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
                                                                                let slug = if ed.skill_slug.trim().is_empty() { ed.title.clone() } else { ed.skill_slug.clone() };
                                                                                let id = cs.clone();
                                                                                let msg = t("已沉淀为 Skill", "Saved as Skill").to_string();
                                                                                spawn_local(async move {
                                                                                    if let Err(e)=crate::ux::read_response(Request::post(&format!("/api/inbox/{id}/approve"))
                                                                                        .json(&json!({"trigger":ed.trigger,"except":ed.except,"rationale":ed.rationale,"project_dir":ed.assigned_project(),"share_across_projects":ed.share_across_projects,"title": ed.title, "body": ed.body, "scenes": ed.scenes, "promote_as_skill": slug}))
                                                                                        .unwrap()
                                                                                        .send()
                                                                                        .await).await{set_toast.set(Some(e));return;}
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
                                                                        if let Err(e)=crate::ux::read_response(Request::post(&format!("/api/inbox/{id}/dismiss")).json(&EmptyJson {}).unwrap().send().await).await{set_toast.set(Some(e));return;}
                                                                        fetch_inbox();
                                                                        fetch_overview();
                                                                    });
                                                                }>{move || t("忽略", "Dismiss")}</button>
                                                            </div>
                                                        })}
                                                    </div>

                                                    {(needs_scope && is_pending && !is_hint).then(||view!{
                                                        <div class="pc-pick-project">
                                                            <div>
                                                                <strong>{move||t("适用范围","Where to use this")}</strong>
                                                                <div class="subtle">{move||{
                                                                    let draft=scope_draft();
                                                                    if draft.share_across_projects {
                                                                        t("批准后，接入所选场景的工具可以在所有项目中使用这条建议。","After approval, tools in these scenes can use this in all projects.")
                                                                    } else if draft.assigned_project().is_some() {
                                                                        t("批准后仅用于这个项目，目录不会发给模型。","Use in this project only. The directory stays local.")
                                                                    } else {
                                                                        t("请确认项目范围。留空仅收藏，工具暂时无法使用。","Check the project scope. Leave blank to save without sharing with tools.")
                                                                    }
                                                                }}</div>
                                                            </div>
                                                            <div class="pc-pick-controls">
                                                                <Show when=move||!demo.get()>
                                                                    <input type="text" aria-label=move||t("项目绝对路径","Absolute project path")
                                                                        placeholder=move||t("粘贴项目目录的绝对路径","Paste the absolute project path")
                                                                        prop:value=move||scope_draft().project_dir disabled=move||scope_draft().share_across_projects
                                                                        on:input=move|ev|set_inbox_edits.update(|m|m.entry(scope_key.get_value()).or_insert_with(||scope_default.get_value()).project_dir=event_target_value(&ev))/>
                                                                </Show>
                                                                <label class="row-start">
                                                                    <input type="checkbox" prop:checked=move||scope_draft().share_across_projects
                                                                        on:change=move|ev|set_inbox_edits.update(|m|m.entry(scope_key.get_value()).or_insert_with(||scope_default.get_value()).share_across_projects=event_target_checked(&ev))/>
                                                                    {move||t("允许跨项目共享","Share across projects")}
                                                                    <span class="pill">{move||scenes::names(scenes,&scope_draft().scenes,lang.get())}</span>
                                                                </label>
                                                            </div>
                                                        </div>
                                                    })}

                                                    {move||matches.get().get(&cid_compare).cloned().map(|old|{
                                                        let old_id=old["id"].as_str().unwrap_or_default().to_string();
                                                        let when=old["updated_at"].clone();
                                                        let original=old["body"].as_str().unwrap_or_default().to_string();
                                                        let name=old["title"].as_str().unwrap_or_default().to_string();
                                                        let target=cid_replace.clone();
                                                        let draft=d_replace.clone();
                                                        let review=move|action:&str|{
                                                            let edit=get_ed(&target,&draft);
                                                            let scenes=&edit.scenes;
                                                            let data=json!({"target_id":old_id,"expected_updated_at":when,"action":action,"project_dir":edit.assigned_project(),"share_across_projects":edit.share_across_projects,
                                                                "trigger":edit.trigger,"except":edit.except,"rationale":edit.rationale,"title":edit.title,"kind":edit.kind,"priority":edit.priority,"body":edit.body,"scenes":scenes});
                                                            let id=target.clone();
                                                            let ok=t("已更新，旧版已保留","Updated. Previous version retained.").to_string();
                                                            spawn_local(async move{
                                                                match ux::post(&format!("/api/inbox/{id}/approve"),data).await{
                                                                    Ok(_)=>{set_inbox_expanded_edit.set(None);set_toast.set(Some(ok));fetch_inbox();fetch_overview();}
                                                                    Err(e)=>set_toast.set(Some(e)),
                                                                }
                                                            });
                                                        };
                                                        let update=review.clone();
                                                        view!{
                                                            <details class="related-entry">
                                                                <summary>{format!("{} · {name}",t("发现相似规则，查看原文","Related entry · compare original"))}</summary>
                                                                <div class="muted plain-text">{original}</div>
                                                                <div class="row-start">
                                                                    <button class="btn secondary xs" on:click=move |_|update("update")>{move||t("保留原 ID 更新","Update original")}</button>
                                                                    <button class="btn secondary xs" on:click=move |_|review("supersede")>{move||t("归档原条目并替代","Archive and replace")}</button>
                                                                    <span class="subtle">{move||t("直接批准会保留两条","Approve keeps both")}</span>
                                                                </div>
                                                            </details>
                                                        }
                                                    })}
                                                    // On-Demand Inline Editor (Collapsed by default!)
                                                    <Show when=move || inbox_expanded_edit.get().as_deref() == Some(cid_exp_chk.as_str())>
                                                        {
                                                            let id_k = cid.clone(); let fb_k = init_draft.clone();
                                                            let id_p = cid.clone(); let fb_p = init_draft.clone();
                                                            let id_t = cid.clone(); let fb_t = init_draft.clone();

                                                            let id_b = cid.clone(); let fb_b = init_draft.clone();
                                                            let id_k2 = id_k.clone(); let fb_k2 = fb_k.clone();
                                                            let id_p2 = id_p.clone(); let fb_p2 = fb_p.clone();
                                                            let id_t2 = id_t.clone(); let fb_t2 = fb_t.clone();

                                                            let id_b2 = id_b.clone(); let fb_b2 = fb_b.clone();
                                                            let edit_key=StoredValue::new(cid.clone());
                                                            let fallback=StoredValue::new(init_draft.clone());
                                                            let draft=move || get_ed(&edit_key.get_value(),&fallback.get_value());
                                                            let selected_kind=Signal::derive(move||get_ed(&id_k,&fb_k).kind);
                                                            let selected_priority=Signal::derive(move||get_ed(&id_p,&fb_p).priority);
                                                            view! {
                                                                <div style="width:100%; padding:12px; background:var(--bg-subtle); border:1px solid var(--border); border-radius:9px;">
                                                                    <div class="form-grid">
                                                                        <select
                                                                            prop:value=move || selected_kind.get()
                                                                            on:change=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_k2.clone()).or_insert_with(|| fb_k2.clone()).kind = v; });
                                                                            }
                                                                        >
                                                                            <option value="methodology" selected=move||selected_kind.get()=="methodology">{move || t("行为准则 (L2)", "Methodology (L2)")}</option>
                                                                            <option value="memory" selected=move||selected_kind.get()=="memory">{move || t("长期偏好 (L1)", "Preference (L1)")}</option>
                                                                        </select>
                                                                        <select
                                                                            prop:value=move || selected_priority.get()
                                                                            on:change=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_p2.clone()).or_insert_with(|| fb_p2.clone()).priority = v; });
                                                                            }
                                                                        >
                                                                            <option value="critical" selected=move||selected_priority.get()=="critical">"Critical"</option>
                                                                            <option value="high" selected=move||selected_priority.get()=="high">"High"</option>
                                                                            <option value="normal" selected=move||selected_priority.get()=="normal">"Normal"</option>
                                                                            <option value="low" selected=move||selected_priority.get()=="low">"Low"</option>
                                                                        </select>
                                                                        <input
                                                                            type="text"
                                                                            prop:value=move || get_ed(&id_t, &fb_t).title
                                                                            on:input=move |ev| {
                                                                                let v = event_target_value(&ev);
                                                                                set_inbox_edits.update(|m| { m.entry(id_t2.clone()).or_insert_with(|| fb_t2.clone()).title = v; });
                                                                            }
                                                                        />
                                                                    </div>
                                                                    <div class="scene-field-head">
                                                                        <span class="field-label">{move||t("归属场景","Scenes")}</span>
                                                                        <NewScene/>
                                                                    </div>
                                                                    <div class="chips inbox-scenes">
                                                                        <For each=move||scenes.get() key=SceneDto::key children=move|s|{
                                                                            let sid=s.id.clone();
                                                                            let active=Signal::derive(move||draft().scenes.contains(&sid));
                                                                            let choose=s.id.clone();
                                                                            view!{
                                                                                <button class="chip" class:selected=move||active.get() aria-pressed=move||active.get()
                                                                                    on:click=move |_|set_inbox_edits.update(|m|{
                                                                                        let edit=m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value());
                                                                                        if edit.scenes.contains(&choose){
                                                                                            if edit.scenes.len()>1 {edit.scenes.retain(|id|id!=&choose);}
                                                                                        }else{edit.scenes.push(choose.clone());}
                                                                                    })>{s.display(lang)}</button>
                                                                            }
                                                                        }/>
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
                                                                    <div class="form-grid pc-edit-meta">
                                                                    <label class="field-group">{move||t("适用条件","Use when")}
                                                                     <input type="text" prop:value=move||draft().trigger on:input=move|ev|set_inbox_edits.update(|m|m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value()).trigger=event_target_value(&ev))/>
                                                                     </label>
                                                                    <label class="field-group">{move||t("例外条件","Exceptions")}
                                                                     <input type="text" prop:value=move||draft().except on:input=move|ev|set_inbox_edits.update(|m|m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value()).except=event_target_value(&ev))/>
                                                                     </label>
                                                                    <label class="field-group">{move||t("原因","Rationale")}
                                                                     <input type="text" prop:value=move||draft().rationale on:input=move|ev|set_inbox_edits.update(|m|m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value()).rationale=event_target_value(&ev))/>
                                                                     </label>
                                                                    </div>
                                                                    <Show when=move||!demo.get() && !needs_scope>
                                                                        <label class="field-group">{move||t("指定项目目录 · 留空保留现状","Project path · blank keeps current scope")}
                                                                            <input type="text" placeholder="/path/to/project" prop:value=move||draft().project_dir disabled=move||draft().share_across_projects
                                                                                on:input=move|ev|set_inbox_edits.update(|m|m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value()).project_dir=event_target_value(&ev))/>
                                                                        </label>
                                                                    </Show>
                                                                    {(is_project && !needs_scope).then(||view!{<label class="row-start">
                                                                        <input type="checkbox" prop:checked=move||draft().share_across_projects on:change=move|ev|set_inbox_edits.update(|m|m.entry(edit_key.get_value()).or_insert_with(||fallback.get_value()).share_across_projects=event_target_checked(&ev))/>
                                                                        {move||t("解除项目限制，批准后对所选场景的所有项目生效","On approval, share this across every project in the selected scenes")}
                                                                    </label>})}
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
                            <Show when=move||active_tab.get()==Tab::Moments && (!demo.get() || demo_memories.get())>
                                <moments_view::Memories lang=lang demo=demo_memories initialized=vault_initialized unlocked=vault_unlocked
                                    unlock_mode=unlock_mode set_toast=set_toast scenes=scenes bindings=bindings budgets=binding_budgets
                                    saved=saved_distill installed=native_status sources=harvest_sources tick=memory_tick
                                    refresh=Callback::new(move |_|refresh_active())
                                    settings=Callback::new(move |_|set_active_tab.set(Tab::Settings))/>
                            </Show>
                            <Show when=move||active_tab.get()==Tab::Learning>
                                <learning_view::LearningView lang=lang demo=demo
                                    changed=Callback::new(move |_|fetch_overview())
                                    on_tools=Callback::new(move |_|set_active_tab.set(Tab::Overview))
                                    on_inbox=Callback::new(move |_|set_active_tab.set(Tab::Inbox))/>
                            </Show>
                            // TAB 3: CONTEXT & SKILLS ASSETS
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Assets>
                                <AssetsView
                                    lang=lang
                                    subtab=assets_subtab
                                    filter_scene=asset_scene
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
                                    drafts=file_drafts
                                    lang=lang
                                    scenes=scenes
                                    set_toast=set_toast
                                    on_hub_changed=Callback::new(move |_| refresh_active())
                                />
                            </Show>

                            // =================================================
                            // TAB 5: L0 VAULT & AUDIT
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Vault && !demo.get()>
                                <VaultView
                                    lang=lang
                                    subtab=vault_subtab
                                    set_subtab=set_vault_subtab
                                    vault_initialized=vault_initialized
                                    vault_unlocked=vault_unlocked
                                    auto_lock_minutes=vault_auto_lock_mins
                                    scenes=scenes
                                    vault_items=vault_items
                                    binding_budgets=binding_budgets
                                    audit_events=audit_events
                                    unlock_mode=unlock_mode
                                    prefill_hint=vault_prefill_hint
                                    set_prefill_hint=set_vault_prefill_hint
                                    set_toast=set_toast
                                    on_hub_changed=Callback::new(move |_| refresh_active())
                                />
                            </Show>

                            // =================================================
                            // TAB 6: SETTINGS
                            // =================================================
                            <Show when=move || active_tab.get() == Tab::Settings && !demo.get()>
                                <div class="page-header">
                                    <div>
                                        <h2 class="page-title">{move || t("系统设置", "Settings")}</h2>
                                        <div class="page-desc">
                                            {move || t("配置自动提炼模型、后台采集频率与 L0 安全锁策略。", "Configure LLM distiller, background sync cadence, and vault auto-lock.")}
                                        </div>
                                    </div>
                                    <button class="btn sm" disabled=move||settings_busy.get() on:click=move |_| {
                                        let data=json!({"distill":distill_cfg.get(),"vault_auto_lock_minutes":vault_auto_lock_mins.get(),
                                            "auto_reproject":auto_reproject.get(),"api_key":new_key.get(),"clear_key":remove_key.get()});
                                        let msg=t("设置已保存","Settings saved").to_string();
                                        set_settings_busy.set(true);
                                        spawn_local(async move{
                                            let result=ux::post("/api/settings",data).await;
                                            set_settings_busy.set(false);
                                            match result{
                                                Ok(_)=>{set_new_key.set(String::new());set_remove_key.set(false);set_settings_dirty.set(false);set_toast.set(Some(msg));refresh_active();}
                                                Err(e)=>set_toast.set(Some(e))
                                            }
                                        });
                                    }>{move ||if settings_dirty.get(){t("保存更改","Save changes")}else{t("保存设置", "Save Settings")}}</button>
                                </div>

                                <div class="card">
                                    <div class="row" style="margin-bottom:14px;">
                                        <div>
                                            <h3 style="margin:0;">{move || t("选择默认提炼方式", "Default distillation method")}</h3>
                                            <div class="subtle">{move || t("选择用于整理经验的模型。只有批准后的建议才会用于后续任务。", "Choose how to distill experience. Only approved suggestions are used in future tasks.")}</div>
                                        </div>
                                        <div class="row-start" style="gap:5px;" class:pc-hidden=move||distill_cfg.get().cli()>
                                            <button class="chip" on:click=move |_| {
                                                set_settings_dirty.set(true);set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "https://api.deepseek.com/v1".into();
                                                    c.model = "deepseek-chat".into();
                                                    c.api_key_env = "DEEPSEEK_API_KEY".into();
                                                });
                                            }>"DeepSeek"</button>
                                            <button class="chip" on:click=move |_| {
                                                set_settings_dirty.set(true);set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "http://127.0.0.1:3425/v1".into();
                                                    c.model = "deepseek-chat".into();
                                                    c.api_key_env = String::new();
                                                });
                                            }>"Magpie"</button>
                                            <button class="chip" on:click=move |_| {
                                                set_settings_dirty.set(true);set_distill_cfg.update(|c| {
                                                    c.enabled = true;
                                                    c.base_url = "http://127.0.0.1:11434/v1".into();
                                                    c.model = "qwen2.5:7b".into();
                                                    c.api_key_env = String::new();
                                                });
                                            }>"Ollama"</button>
                                            <button class="chip" on:click=move |_| {
                                                set_settings_dirty.set(true);set_distill_cfg.update(|c| {
                                                    c.enabled=true;
                                                    c.base_url="http://127.0.0.1:8080/v1".into();
                                                    c.model="default_model".into();
                                                    c.api_key_env.clear();
                                                });
                                            }>"MLX"</button>
                                        </div>
                                    </div>

                                    <div class="model-modes" role="group" aria-label=move||t("提炼方式","Distillation method")>
                                        {["api","codex","claude-code","antigravity"].into_iter().map(|id|{
                                            view!{<button type="button" data-provider=id class="model-mode" class:selected=move||distill_cfg.get().provider==id
                                                aria-pressed=move||if distill_cfg.get().provider==id{"true"}else{"false"}
                                                on:click=move |_|{
                                                    set_settings_dirty.set(true);
                                                    set_new_key.set(String::new());set_remove_key.set(false);
                                                    set_distill_cfg.update(|c|{
                                                        if c.provider!=id{
                                                            c.auto_sync_interval_minutes=0;
                                                            c.via_binding=id!="api" && bindings.with_untracked(|bs|bs.iter().any(|b|b.enabled&&b.harness==id));
                                                            if id!="api"{c.cli_model.clear();c.semantic_review=true;c.enabled=true;}
                                                            else{c.enabled=false;c.semantic_review=false;}
                                                        }
                                                        c.provider=id.into();
                                                    })
                                                }>
                                                <strong>{move||if id=="api"{t("模型 API","Model API")}else{provider_name(id)}}</strong>
                                                <span class="subtle">{move||{
                                                    if id=="api"{t("本地或远程服务","Local or remote")}
                                                    else if !native_status.with(|s|s.get(id)==Some(&true)){t("未检测到命令","CLI not found")}
                                                    else if bindings.with(|bs|bs.iter().any(|b|b.enabled&&b.harness==id)){t("已挂载 · 可测试","Connected · test available")}
                                                    else{t("已检测到命令","CLI detected")}
                                                }}</span>
                                            </button>}
                                        }).collect_view()}
                                    </div>
                                    <Show when=move||distill_cfg.get().cli()>
                                        <div class="field-group pc-model-name">
                                            <label class="pc-review-opt">
                                                <input id="pc-use-binding" type="checkbox" prop:checked=move||distill_cfg.get().via_binding
                                                    disabled=move||!distill_cfg.get().via_binding && !bindings.with(|b|b.iter().any(|v|v.enabled&&v.harness==distill_cfg.get().provider))
                                                    on:change=move|ev|{
                                                        set_settings_dirty.set(true);set_distill_cfg.update(|c|{c.via_binding=event_target_checked(&ev);c.auto_sync_interval_minutes=0;});
                                                    }/>
                                                <span><strong>{move||t("跟随工具挂载","Use this connection")}</strong>
                                                <small>{move||{
                                                    let cfg=distill_cfg.get();
                                                    if bindings.with(|bs|bs.iter().any(|b|b.harness==cfg.provider&&b.enabled)){
                                                        t("只提供已授权的场景。断开后停止。定时采集只读该工具的会话。","Use authorized scenes. Detaching stops calls. Scheduled scans use only this tool.")
                                                    }else if cfg.via_binding{
                                                        t("挂载已断开。请先重新接入，或手动切换为独立命令。","Connection lost. Reconnect or explicitly choose standalone CLI mode.")
                                                    }else{
                                                        t("当前使用独立命令。接入工具后可限制提炼范围。","Standalone CLI. Connect the tool to scope its suggestions.")
                                                    }
                                                }}</small></span>
                                            </label>
                                            <label for="pc-cli-model" class="field-label">{move||t("模型 ID · 可选","Model ID · optional")}</label>
                                            <input id="pc-cli-model" type="text" prop:value=move||distill_cfg.get().cli_model
                                                placeholder=move||t("留空使用 CLI 默认模型","Use the CLI default")
                                                on:input=move|ev|{set_settings_dirty.set(true);set_distill_cfg.update(|c|c.cli_model=event_target_value(&ev));}/>
                                            <Show when=move||distill_cfg.get().provider=="antigravity"><p class="subtle">{move||t("使用 agy 或 T3 管理的 Antigravity CLI。该工具可能保留会话记录。","Uses agy or the T3-managed Antigravity CLI. It may keep a transcript.")}</p></Show>
                                            <p class="subtle">{move||t("使用工具已登录的账户创建独立任务，无需另填 API 密钥。消息会交给该工具的模型服务，可能消耗额度。","Uses your CLI sign-in. Tests and extraction may use your model quota and send data to the provider. Detection does not confirm login.")}</p>
                                        </div>
                                    </Show>
                                    <div class="form-grid provider-config" class:use-cli=move||distill_cfg.get().cli()>
                                        <div class="field-group">
                                            <label class="field-label">{move||t("服务地址","Base URL")}</label>
                                            <input
                                                type="text"
                                                placeholder="https://api.deepseek.com/v1"
                                                prop:value=move || distill_cfg.get().base_url
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_settings_dirty.set(true);set_distill_cfg.update(|c| c.base_url = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move||t("模型名称","Model")}</label>
                                            <input
                                                type="text"
                                                placeholder="deepseek-chat"
                                                prop:value=move || distill_cfg.get().model
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_settings_dirty.set(true);set_distill_cfg.update(|c| c.model = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label" for="provider-key">{move||t("API 密钥 · 系统钥匙串","API key · system keychain")}</label>
                                            <input id="provider-key" type="password" autocomplete="new-password" spellcheck="false" prop:value=move||new_key.get()
                                                placeholder=move||if keychain_ready.get(){t("已保存，留空则保留","Saved. Leave blank to keep")}else{t("输入密钥，保存后仅存入钥匙串","Save a key to the system keychain")}
                                                on:input=move|ev|{set_settings_dirty.set(true);set_new_key.set(event_target_value(&ev));set_remove_key.set(false);}/>
                                            <Show when=move||keychain_ready.get()>
                                                <label class="row-start subtle">
                                                    <input type="checkbox" class="checkbox-input" prop:checked=move||remove_key.get()
                                                        on:change=move |_|{set_settings_dirty.set(true);set_remove_key.update(|v|*v = !*v);set_new_key.set(String::new());}/>
                                                    {move||t("保存时移除原密钥","Remove stored key on save")}
                                                </label>
                                            </Show>
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("或使用环境变量名", "Or use an environment variable")}</label>
                                            <input
                                                type="text"
                                                placeholder=move || t("本地网关可留空", "Blank for local gateway")
                                                prop:value=move || distill_cfg.get().api_key_env
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_settings_dirty.set(true);set_distill_cfg.update(|c| c.api_key_env = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("后台定时采集", "Auto-Sync Cadence")}</label>
                                            <select
                                                prop:value=move || distill_cfg.get().auto_sync_interval_minutes.to_string()
                                                on:change=move |ev| {
                                                    let mins: u64 = event_target_value(&ev).parse().unwrap_or(0);
                                                    set_settings_dirty.set(true);set_distill_cfg.update(|c| c.auto_sync_interval_minutes = mins);
                                                }
                                            >
                                                <option value="0" selected=move||distill_cfg.get().auto_sync_interval_minutes==0>{move || t("仅手动触发", "Manual only")}</option>
                                                <option value="15" selected=move||distill_cfg.get().auto_sync_interval_minutes==15>{move || t("每 15 分钟", "Every 15 min")}</option>
                                                <option value="30" selected=move||distill_cfg.get().auto_sync_interval_minutes==30>{move || t("每 30 分钟", "Every 30 min")}</option>
                                                <option value="60" selected=move||distill_cfg.get().auto_sync_interval_minutes==60>{move || t("每 60 分钟", "Every 60 min")}</option>
                                            </select>
                                        </div>
                                    </div>

                                    <label class="pc-review-opt">
                                        <input type="checkbox" id="pc-semantic-review" prop:checked=move||distill_cfg.get().semantic_review on:change=move|ev|{
                                            set_settings_dirty.set(true);set_distill_cfg.update(|c|c.semantic_review=event_target_checked(&ev));
                                        }/>
                                        <span><strong>{move||t("复核建议与原话","Verify suggestions against the source")}</strong>
                                            <small>{move||t("有候选时再请求一次模型，检查范围、改口、时效和例外。","Makes one additional model call when there are suggestions, to check scope, reversals, time limits and exceptions.")}</small>
                                        </span>
                                    </label>
                                    <div class="row" style="padding-top:8px; border-top:1px solid var(--border-subtle);">
                                        <div class="row-start">
                                            <label class="row-start" style="cursor:pointer;">
                                                <input
                                                    type="checkbox"
                                                    class="checkbox-input"
                                                    prop:checked=move || distill_cfg.get().enabled
                                                    on:change=move |_| {set_settings_dirty.set(true);set_distill_cfg.update(|c| c.enabled = !c.enabled);}
                                                />
                                                <span>{move || t("启用 LLM 智能提炼", "Enable LLM distillation")}</span>
                                            </label>
                                            <span class=move || if env_key_present.get() { "pill ok" } else { "pill" }>
                                                {move || if distill_cfg.get().cli(){t("使用 CLI 登录","CLI login")}else if keychain_ready.get() && !remove_key.get(){t("已存入钥匙串","In keychain")}else if env_key_present.get() { t("环境变量可用", "Env key ready") } else { t("本地服务可免密钥","Optional for local servers") }}
                                            </span>
                                        </div>
                                        <button class="btn secondary sm" disabled=move||testing.get() on:click=move |_| {
                                            if testing.get_untracked(){return;}
                                            let cfg = distill_cfg.get_untracked();
                                            let key=if cfg.cli(){String::new()}else{new_key.get_untracked()};
                                            let request=json!({"distill":cfg,"api_key":key,"clear_key":remove_key.get_untracked()});
                                            let id=cfg.connection_id();
                                            let is_zh = lang.get_untracked() == Lang::Zh;
                                            connection_result.set(None);
                                            testing.set(true);
                                            spawn_local(async move {
                                                let result=ux::post("/api/settings/test-llm",request).await.map_err(|e|ux::model_problem(&e,if is_zh{Lang::Zh}else{Lang::En})).map(|v| {
                                                    let reply=v["reply"].as_str().unwrap_or("OK");
                                                    if is_zh {format!("LLM 连通成功 · {reply}")}else{format!("LLM OK · {reply}")}
                                                });
                                                if testing.try_set(false).is_none() && distill_cfg.get_untracked().connection_id()==id {
                                                    set_toast.set(Some(match &result {Ok(v)|Err(v)=>v.clone()}));
                                                    connection_result.set(Some((id,result)));
                                                }
                                            });
                                        }>{move || if testing.get(){t("验证中…","Testing…")}else{t("测试连通性", "Test Connection")}}</button>
                                    </div>
                                    {move||connection_result.get().filter(|(id,_)|*id==distill_cfg.get().connection_id()).map(|(_,r)|{
                                        let class=if r.is_ok(){"feedback ok pc-connection-result"}else{"feedback error pc-connection-result"};
                                        view!{<div role="status" class=class>{match r {Ok(v)|Err(v)=>v}}</div>}
                                    })}
                                </div>

                                <div class="card">
                                    <h3>{move || t("同步与安全策略", "Sync & Security")}</h3>
                                    <div class="form-grid" style="margin-bottom:0;">
                                        <div class="field-group">
                                            <label class="field-label">{move || t("L0 保险库空闲自动锁定", "L0 Vault Idle Auto-Lock")}</label>
                                            <select
                                                prop:value=move || vault_auto_lock_mins.get().to_string()
                                                on:change=move |ev| {set_settings_dirty.set(true);set_vault_auto_lock_mins.set(event_target_value(&ev).parse().unwrap_or(15));}
                                            >
                                                <option value="5" selected=move||vault_auto_lock_mins.get()==5>{move || t("5 分钟无操作后锁定", "After 5 min")}</option>
                                                <option value="15" selected=move||vault_auto_lock_mins.get()==15>{move || t("15 分钟无操作后锁定（推荐）", "After 15 min (Recommended)")}</option>
                                                <option value="30" selected=move||vault_auto_lock_mins.get()==30>{move || t("30 分钟无操作后锁定", "After 30 min")}</option>
                                                <option value="60" selected=move||vault_auto_lock_mins.get()==60>{move || t("60 分钟无操作后锁定", "After 60 min")}</option>
                                                <option value="0" selected=move||vault_auto_lock_mins.get()==0>{move || t("关闭自动锁定", "Disabled")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group" style="justify-content:flex-end;">
                                            <label class="row-start" style="cursor:pointer; padding:8px 0;">
                                                <input
                                                    type="checkbox"
                                                    class="checkbox-input"
                                                    prop:checked=move || auto_reproject.get()
                                                    on:change=move |_| {set_settings_dirty.set(true);set_auto_reproject.update(|v| *v = !*v);}
                                                />
                                                <span>{move || t("修改规则或 Skills 后自动同步全部已接入工具", "Auto-sync all bound harnesses after context edits")}</span>
                                            </label>
                                        </div>
                                    </div>
                                </div>
                                <details class="card" id="operation-history">
                                    <summary style="cursor:pointer">{move||t("最近操作","Recent operations")}</summary>
                                    <p class="subtle">{move||t("仅在本机保留最近 200 条记录。不会记录对话、文件路径和密钥。","Last 200 operations on this device. No messages, file paths or credentials.")}</p>
                                    <div style="max-height:340px;overflow:auto;">
                                        {move||match operations.get() {
                                            None=>view!{<p class="muted">{t("操作记录暂不可用","History unavailable")}</p>}.into_any(),
                                            Some(rows) if rows.is_empty()=>view!{<p class="muted">{t("暂无操作记录","No operations yet")}</p>}.into_any(),
                                            Some(rows)=>rows.into_iter().map(|row|ux::operation_row(row,lang.get())).collect_view().into_any()
                                        }}
                                    </div>
                                </details>
                                <button class="btn secondary sm" on:click=move |_|{incoming_transfer.set(false);set_active_tab.set(Tab::Transfer)}>{move||t("备份与换机","Backup and migration")}</button>
                            </Show>
                            <Show when=move||active_tab.get()==Tab::Transfer && !demo.get()>
                                <TransferView lang=lang initialized=vault_initialized unlocked=vault_unlocked incoming=incoming_transfer
                                    on_vault=Callback::new(move |_|set_active_tab.set(Tab::Vault))
                                    on_finish=Callback::new(move |_|refresh_active())
                                    on_home=Callback::new(move |_|{set_assets_subtab.set(AssetsSubTab::Context);set_active_tab.set(Tab::Assets);})/>
                            </Show>
                        </main>
                    </div>
                </div>

                // =============================================================
                // MODAL 1: Harness Mount Configuration (Clean, Uncluttered)
                // =============================================================
                <Show when=move || config_harness_modal.get().is_some()>
                    {move || config_harness_modal.get().map(|(hid, dname)| {
                        let caps = harnesses.with(|hs| hs.iter().find(|h| h.id == hid).map(|h| h.capabilities.clone()).unwrap_or_default());
                        let has_rules = caps.iter().any(|c| matches!(c.as_str(), "instructions" | "bundle"));
                        let has_mcp = caps.iter().any(|c| c == "mcp");
                        let has_events=matches!(hid.as_str(),"codex"|"claude-code")&&!demo.get_untracked();
                        let hook_id=StoredValue::new(hid.clone());
                        let hook_draft=move||get_draft(&hook_id.get_value());
                        let h_file = hid.clone();
                        let h_toggle = hid.clone();
                        let h_sc = hid.clone();
                        let h_vp = hid.clone();
                        let h_vp2 = hid.clone();
                        let h_tok = hid.clone();
                        let h_tok2 = hid.clone();
                        let h_wp = hid.clone();
                        let h_wp2 = hid.clone();
                        let h_as = hid.clone();

                        let h_ttl = hid.clone();
                        let h_ttl2 = hid.clone();
                        let h_prev = hid.clone();
                        let h_save = hid.clone();
                        let current_policy=Signal::derive(move||get_draft(&h_vp).vault_policy);
                        let current_write=Signal::derive(move||get_draft(&h_wp).write_policy);

                        view! {
                            <div class="modal-backdrop" on:click=move |_| cancel_config()>
                                <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                                    <div class="modal-header">
                                        <h3>{format!("{} · {dname}", t("挂载配置", "Configure Harness"))}</h3>
                                        <button class="btn ghost sm" on:click=move |ev|{ev.stop_propagation();cancel_config()}>"×"</button>
                                    </div>

                                    <div class="field-group" style="margin-bottom:14px;">
                                        <div class="scene-field-head"><span class="field-label">{move || t("选择挂载场景", "Mounted Scenes")}</span><NewScene/></div>
                                        <div class="chips">
                                            <For
                                                each=move || scenes.get()
                                                key=SceneDto::key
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
                                                                    let e = m.entry(hk).or_insert_with(new_draft);
                                                                    if let Some(p) = e.scenes.iter().position(|x| x == &s) {
                                                                        if e.scenes.len() > 1 { e.scenes.remove(p); e.allowed_scenes.retain(|id|id!=&s); }
                                                                    } else {
                                                                        e.scenes.push(s);
                                                                    }
                                                                });
                                                            }
                                                         data-scene=sc.id.clone()>{sc.display(lang)}</button>
                                                    }
                                                }
                                            />
                                        </div>
                                    </div>

                                    {has_events.then(||view!{
                                        <div class="pc-hook-options">
                                            <label class="pc-review-opt">
                                                <input id="pc-recall" type="checkbox" prop:checked=move||hook_draft().recall
                                                    on:change=move|ev|set_harness_drafts.update(|m|{
                                                        let d=m.entry(hook_id.get_value()).or_insert_with(new_draft);
                                                        d.recall=event_target_checked(&ev);
                                                        if !d.recall{d.learn_workflows=false;}
                                                    })/>
                                                <span><strong>{move||t("按任务调用经验","Task-aware recall")}</strong>
                                                    <small>{move||t("提问或操作前在本机匹配，最多提示 3 条。保存后重开工具，Codex 请在 /hooks 检查并信任新增事件。","Match up to three approved notes locally before a prompt or operation. Restart the host and review new Codex hooks in /hooks.")}</small>
                                                </span>
                                            </label>
                                            <Show when=move||hook_draft().recall>
                                                <label class="pc-review-opt">
                                                    <input id="pc-workflows" type="checkbox" prop:checked=move||hook_draft().learn_workflows
                                                        on:change=move|ev|set_harness_drafts.update(|m|m.entry(hook_id.get_value()).or_insert_with(new_draft).learn_workflows=event_target_checked(&ev))/>
                                                    <span><strong>{move||t("从成功操作中学习","Learn from completed work")}</strong>
                                                        <small>{move||t("仅限开发场景。记录允许的命令步骤及成败，随下一次提炼发给模型。建议需人工批准。关闭后清除待处理步骤。","Coding only. Allowlisted steps and outcomes go to the model on the next sync. Suggestions need approval. Turning off removes queued steps.")}</small>
                                                    </span>
                                                </label>
                                            </Show>
                                        </div>
                                    })}
                                    {has_rules.then(||view!{
                                        <label class="row-start muted" style="margin-bottom:14px;">
                                            <input type="checkbox" prop:checked=move||get_draft(&h_file).static_instructions
                                                on:change=move|ev|set_harness_drafts.update(|m|m.entry(h_toggle.clone()).or_insert_with(new_draft).static_instructions=event_target_checked(&ev)) />
                                            {move||t("写入指令文件","Write instruction file")}
                                        </label>
                                    })}
                                    <div class="form-grid-2">
                                        <div class="field-group">
                                            <label class="field-label">{move || t("工具的保险库权限上限", "Tool vault limit")}</label>
                                            <select
                                                disabled=!has_mcp prop:value=move || current_policy.get()
                                                on:change=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_harness_drafts.update(|m| {
                                                        let draft=m.entry(h_vp2.clone()).or_insert_with(new_draft);
                                                        if v=="deny"{draft.allowed_scenes.clear();}
                                                        draft.vault_policy=v;
                                                    });
                                                }
                                            >
                                                <option value="deny" selected=move||current_policy.get()=="deny">{move || t("禁止访问 · 完全隔离", "deny — Isolated")}</option>
                                                <option value="metadata-only" selected=move||current_policy.get()=="metadata-only">{move || t("仅可见目录 · 不含明文", "metadata-only — Catalog Only")}</option>
                                                <option value="ask-each-time" selected=move||current_policy.get()=="ask-each-time">{move || t("每次弹窗审批 (JIT)", "ask-each-time — JIT Approval")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("静态 Token 预算上限", "Max Static Tokens")}</label>
                                            <input
                                                type="number"
                                                disabled=!has_rules prop:value=move || get_draft(&h_tok).max_tokens.to_string()
                                                on:input=move |ev| {
                                                    let v: usize = event_target_value(&ev).parse().unwrap_or(2400);
                                                    set_harness_drafts.update(|m| m.entry(h_tok2.clone()).or_insert_with(new_draft).max_tokens = v);
                                                }
                                            />
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("MCP 写入策略", "MCP Write Policy")}</label>
                                            <select
                                                disabled=!has_mcp prop:value=move || current_write.get()
                                                on:change=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    set_harness_drafts.update(|m| m.entry(h_wp2.clone()).or_insert_with(new_draft).write_policy = v);
                                                }
                                            >
                                                <option value="propose" selected=move||current_write.get()=="propose">{move || t("允许提议进收件箱 (propose)", "Propose to Review Inbox")}</option>
                                                <option value="read-only" selected=move||current_write.get()=="read-only">{move || t("严格只读 (read-only)", "Read-Only")}</option>
                                            </select>
                                        </div>
                                        <div class="field-group">
                                            <label class="field-label">{move || t("临时解密文件有效期 (秒)", "Ephemeral Blob TTL (s)")}</label>
                                            <input
                                                type="number"
                                                prop:value=move || get_draft(&h_ttl).ephemeral_ttl_seconds.to_string()
                                                on:input=move |ev| {
                                                    let v: u64 = event_target_value(&ev).parse().unwrap_or(60);
                                                    set_harness_drafts.update(|m| m.entry(h_ttl2.clone()).or_insert_with(new_draft).ephemeral_ttl_seconds = v);
                                                }
                                            />
                                        </div>
                                    </div>

                                    <div class="field-group">
                                        <label class="field-label">{move || t("允许访问保险库的场景", "Scenes allowed to access vault")}</label>
                                        <div class="vault-scene-picker">
                                        {move||{
                                            let draft=get_draft(&h_as);
                                            let hid=h_as.clone();
                                            scenes.get().into_iter().filter(|s|draft.scenes.contains(&s.id)).map(|s|{
                                                let id=s.id.clone();
                                                let key=hid.clone();
                                                let enabled=draft.vault_policy!="deny" && s.defaults.vault_access!="deny";
                                                let selected=draft.allowed_scenes.contains(&id);
                                                let access=if !enabled || !selected{"deny"}else if draft.vault_policy=="metadata-only"{"metadata-only"}else{&s.defaults.vault_access};
                                                let text=vault_policy_badge(access,lang.get());
                                                view!{<button class="chip" class:selected=selected disabled=!enabled && !selected aria-pressed=selected
                                                    on:click=move |_|set_harness_drafts.update(|map|{
                                                        let draft=map.entry(key.clone()).or_insert_with(new_draft);
                                                        if draft.allowed_scenes.contains(&id){draft.allowed_scenes.retain(|x|x!=&id)}else{draft.allowed_scenes.push(id.clone());}
                                                    })>{s.label(lang.get())}" · "{text}</button>}
                                            }).collect_view()
                                        }}
                                        </div>
                                        <p class="subtle">{move||t("未选中即隔离。场景上限可在「场景管理」中修改。普通技能可继承，保险库必须直接授权。","Unselected scenes stay isolated. Edit limits in Scenes. Inherited skills never grant vault access.")}</p>
                                    </div>

                                    <div class="modal-footer">
                                        <button class="btn secondary sm" on:click=move |_| run_preview_harness(h_prev.clone())>
                                            {move || t("预览编译结果", "Preview Compiled Output")}
                                        </button>
                                        <div class="row-start">
                                            <button class="btn ghost sm" on:click=move |ev|{ev.stop_propagation();cancel_config()}>
                                                {move || t("取消", "Cancel")}
                                            </button>
                                            <button class="btn sm" on:click=move |_| {
                                                let target = h_save.clone();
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
                            <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                                <div class="modal-header">
                                    <h3>{format!("{} · {}", t("接入预览", "Preview"), pv.harness)}</h3>
                                    <button class="btn ghost sm" on:click=move |ev|{ev.stop_propagation();set_preview_modal.set(None)}>"×"</button>
                                </div>
                                <div class="row-start" style="margin-bottom:12px;">
                                    <span class="pill accent">{format!("{} · {}", t("场景","Scenes"),scenes::names(scenes,&pv.resolved_scenes,lang.get()))}</span>
                                    {pv.vault_scope.iter().map(|(id,policy)|view!{<span class="pill">{id.clone()}" · "{vault_policy_badge(policy,lang.get())}</span>}).collect_view()}
                                    <span class="pill ok">{format!("~{} tokens", pv.estimated_tokens)}</span>
                                    <span class="pill">{format!("{} {} · {} {}",t("直接写入","Inline"),pv.included_items,t("按需读取","On demand"),pv.omitted_items)}</span>
                                    {(pv.existing_items>0).then(||view!{<span class="pill ok">{format!("{} {}",t("手写已有，保留原文","Already in file"),pv.existing_items)}</span>})}
                                </div>
                                <h4 class="mini-heading">{move||t("将更新的位置","Files and links")}</h4>
                                <div class="planned-changes">
                                    {move||preview_paths.get().into_iter().map(|a|{
                                        let key=a["kind"].as_str().unwrap_or_default();
                                        let (label,warning)=match key{
                                            "update-hooks"=>if a["recall"]==true{(t("动态调用事件","Recall hooks"),false)}else{(t("移除调用事件","Remove hooks"),true)},
                                            "update-instructions"=>(t("指令文件","Instructions"),false),
                                            "upsert-mcp-config"=>(t("MCP 配置","MCP config"),false),
                                            "remove-legacy-instructions"=>(t("移除托管指令","Remove managed rules"),true),
                                            "remove-legacy-mcp"=>(t("移除旧 MCP 项","Remove old MCP entry"),true),
                                            "link-skill"=>(t("链接技能","Link skill"),false),
                                            "reuse-skill"=>(t("内容一致，沿用本机","Keep matching skill"),false),
                                            "skip-skill-conflict"=>(t("同名，跳过","Conflict · skip"),true),
                                            _=>(t("移除旧链接","Remove link"),true)
                                        };
                                        let path=a["path"].as_str().or_else(||a["link_path"].as_str()).unwrap_or("").to_string();
                                        let root=home_path.get();
                                        let display=root.strip_suffix("/.pcontext").map(|s|path.replacen(s,"~",1)).unwrap_or_else(||path.clone());
                                        view!{<div class="plan-line"><span class=if warning{"pill warn"}else{"pill"}>{label}</span>
                                            <code title=path>{display}</code>
                                        </div>}
                                    }).collect::<Vec<_>>()}
                                </div>
                                {if preview_paths.get().iter().any(|a|a["kind"]=="update-instructions") {
                                    view!{<h4 class="mini-heading">{move||t("工具将读到的内容","Context the tool will receive")}</h4>
                                        <div class="code-block">{pv.static_markdown}</div>}.into_any()
                                } else {
                                    view!{<p class="muted">{move||t("本次不写入静态指令，仅同步上方列出的内容。","No static instructions. Only the changes listed above will be applied.")}</p>}.into_any()
                                }}
                                <div class="modal-footer">
                                    <span class="subtle">{move||t("尚未写入。更新已有文件前会自动备份。","Nothing written yet. Existing files are backed up.")}</span>
                                    <div class="row-start">
                                      <button class="btn ghost sm" on:click=move |ev|{ev.stop_propagation();set_preview_modal.set(None)}>{move||t("返回","Back")}</button>
                                      <button class="btn sm" disabled=move||pending_harness.get().is_some() on:click=move |_|run_attach_harness(pv.harness.clone())>{move||t("确认应用","Apply now")}</button>
                                    </div>
                                </div>
                            </div>
                        </div>
                    })}
                </Show>

                // =============================================================
                // MODAL 3: Add / Edit Custom Harness (`adapter.toml`) + Presets
                // =============================================================
                <Show when=move || show_adapter_modal.get()>
                    <div class="modal-backdrop" on:click=move |_| set_show_adapter_modal.set(false)>
                        <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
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
                                <div class="field-group" style="margin-bottom:14px;">
                                    <label class="field-label" for="preset-paths">{move||t("自定义工具路径（已挂载的工具请先断开）","Customize paths for an unbound tool")}</label>
                                    <select id="preset-paths" on:change=move|ev|{
                                        let id=event_target_value(&ev);
                                        if let Some(spec)=harness_templates.get().into_iter().find(|s|s.id==id) {
                                            apply_adapter_spec_to_form(spec,false);
                                        } else { open_adapter_modal_for_create(); }
                                    }>
                                        <option value="">{move||t("新建自定义工具","New custom tool")}</option>
                                        <For each=move||{harness_templates.get().into_iter().filter(|s|harnesses.with(|hs|hs.iter().any(|h|h.id==s.id && h.source=="preset")) && !bindings.with(|bs|bs.iter().any(|b|b.harness==s.id))).collect::<Vec<_>>() }
                                            key=|s|s.id.clone() children=move|s|view!{<option value=s.id>{s.display_name}</option>} />
                                    </select>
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
                                        placeholder=move||t("可选，项目规则请到指令文件中管理","Optional global instruction file")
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
                                        <option value="json" selected=move||ad_fmt.get()=="json">"JSON"</option>
                                        <option value="toml" selected=move||ad_fmt.get()=="toml">"TOML"</option>
                                        <option value="yaml" selected=move||ad_fmt.get()=="yaml">"YAML"</option>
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
                <SceneDialogs/>
            </Show>
        </div>
    }
}
