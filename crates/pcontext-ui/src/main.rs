use std::collections::BTreeMap;

use gloo_net::http::Request;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{EventSource, FileReader, HtmlInputElement, MessageEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Inbox,
    Context,
    Vault,
    Audit,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct OverviewCounts {
    scenes: usize,
    memories: usize,
    methodologies: usize,
    skills: usize,
    pending_inbox: usize,
    bindings: usize,
    vault_items: usize,
}

#[derive(Debug, Clone, Deserialize)]
struct HarnessDto {
    id: String,
    display_name: String,
    installed: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct BindingDto {
    harness: String,
    scenes: Vec<String>,
    vault: VaultPolicyDto,
}

#[derive(Debug, Clone, Deserialize)]
struct VaultPolicyDto {
    policy: String,
}

#[derive(Debug, Clone, Deserialize)]
struct PendingApprovalDto {
    request_id: String,
    harness: String,
    scene: String,
    item_id: String,
    item_label: String,
    fields: Vec<String>,
    include_blob: bool,
    reason: String,
}

#[derive(Debug, Clone, Deserialize)]
struct InboxCandidateDto {
    id: String,
    kind: String,
    title: String,
    body: String,
    scenes: Vec<String>,
    priority: String,
    proposed_by: String,
}

#[derive(Debug, Clone, Deserialize)]
struct SceneDto {
    id: String,
    name: String,
    description: String,
    inherits: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ContextItemDto {
    id: String,
    kind: String,
    title: String,
    scenes: Vec<String>,
    priority: String,
    body: String,
}

#[derive(Debug, Clone, Deserialize)]
struct VaultItemMetaDto {
    id: String,
    kind: String,
    label: String,
    scenes: Vec<String>,
    field_names: Vec<String>,
    has_blob: bool,
    blob_filename: Option<String>,
    blob_mime: Option<String>,
    policy: String,
}

#[derive(Debug, Clone, Deserialize)]
struct AuditEventDto {
    id: String,
    timestamp: String,
    harness: String,
    scene: String,
    item_id: String,
    fields: Vec<String>,
    reason: String,
    outcome: String,
}

#[derive(Debug, Serialize)]
struct EmptyJson {}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (active_tab, set_active_tab) = signal(Tab::Overview);
    let (toast, set_toast) = signal(Option::<String>::None);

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
    let (vault_items, set_vault_items) = signal(Vec::<VaultItemMetaDto>::new());
    let (audit_events, set_audit_events) = signal(Vec::<AuditEventDto>::new());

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
                        set_bindings.set(bs);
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
        });
    };

    // Initial load + live SSE subscription for real-time JIT approval cards
    Effect::new(move |_| {
        refresh_all();
        if let Ok(es) = EventSource::new("/api/events") {
            let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |_ev: MessageEvent| {
                refresh_all();
            });
            let _ =
                es.add_event_listener_with_callback("pcontext", on_msg.as_ref().unchecked_ref());
            on_msg.forget();
            // Keep EventSource alive for the page lifecycle
            std::mem::forget(es);
        }
    });

    // Harness quick-attach form state
    let (attach_scenes, set_attach_scenes) = signal("core,coding".to_string());
    let (attach_vault, set_attach_vault) = signal("deny".to_string());

    // Context item add form state
    let (item_kind, set_item_kind) = signal("methodology".to_string());
    let (item_title, set_item_title) = signal(String::new());
    let (item_scenes, set_item_scenes) = signal("coding".to_string());
    let (item_body, set_item_body) = signal(String::new());

    // Vault auth & record form state
    let (vault_pass, set_vault_pass) = signal(String::new());
    let (rec_id, set_rec_id) = signal(String::new());
    let (rec_kind, set_rec_kind) = signal("identity".to_string());
    let (rec_label, set_rec_label) = signal(String::new());
    let (rec_scenes, set_rec_scenes) = signal("life-admin".to_string());
    let (rec_key, set_rec_key) = signal("username".to_string());
    let (rec_val, set_rec_val) = signal(String::new());

    // Vault asset upload state
    let (asset_id, set_asset_id) = signal(String::new());
    let (asset_label, set_asset_label) = signal(String::new());
    let (asset_scenes, set_asset_scenes) = signal("life-admin".to_string());
    let (asset_filename, set_asset_filename) = signal(String::new());
    let (asset_b64, set_asset_b64) = signal(String::new());

    view! {
        <div class="app-shell">
            <aside class="sidebar">
                <div class="brand">
                    <h1>"PContext"</h1>
                    <div class="sub">"Local-First Personal Context Hub"</div>
                </div>

                <button
                    class=move || if active_tab.get() == Tab::Overview { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Overview)
                >
                    <span>"Overview & Harnesses"</span>
                    <span class="pill">{move || counts.get().bindings}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Inbox { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Inbox)
                >
                    <span>"Review Inbox & Sync"</span>
                    <span class="pill warn">{move || counts.get().pending_inbox}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Context { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Context)
                >
                    <span>"Context & Scenes"</span>
                    <span class="pill">{move || counts.get().memories + counts.get().methodologies}</span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Vault { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Vault)
                >
                    <span>"L0 Encrypted Vault"</span>
                    <span class=move || if vault_unlocked.get() { "pill ok" } else { "pill danger" }>
                        {move || if vault_unlocked.get() { "Open" } else { "Locked" }}
                    </span>
                </button>

                <button
                    class=move || if active_tab.get() == Tab::Audit { "nav-btn active" } else { "nav-btn" }
                    on:click=move |_| set_active_tab.set(Tab::Audit)
                >
                    <span>"Audit Trail"</span>
                    <span class="pill">{move || audit_events.get().len()}</span>
                </button>

                <div style="margin-top:auto; padding:10px; border-top:1px solid var(--border);">
                    <div class="muted mono" style="word-break:break-all;">{move || home_path.get()}</div>
                </div>
            </aside>

            <main class="main">
                // Real-time JIT Vault Approval Banner (pops up automatically on SSE events)
                <For
                    each=move || approvals.get()
                    key=|a| a.request_id.clone()
                    children=move |ap| {
                        let req_id_ok = ap.request_id.clone();
                        let req_id_deny = ap.request_id.clone();
                        view! {
                            <div class="approval-banner">
                                <h3>"JIT Vault Approval Requested"</h3>
                                <div style="margin-bottom:8px;">
                                    <strong>{ap.harness.clone()}</strong>
                                    " ("<span class="mono">{ap.scene.clone()}</span>") requests "
                                    <strong>{ap.item_label.clone()}</strong>
                                    " ("<span class="mono">{ap.item_id.clone()}</span>")"
                                </div>
                                <div class="muted" style="margin-bottom:10px;">
                                    "Reason: " {ap.reason.clone()}
                                    " · Fields: " {if ap.fields.is_empty() { "(none)".to_string() } else { ap.fields.join(", ") }}
                                    {if ap.include_blob { " · + Ephemeral Document Image (60s auto-wipe)" } else { "" }}
                                </div>
                                <div class="row" style="justify-content:flex-start;">
                                    <button class="btn ok" on:click=move |_| {
                                        let id = req_id_ok.clone();
                                        spawn_local(async move {
                                            let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                .json(&json!({"approved": true, "ttl_seconds": 60}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            set_toast.set(Some("Approved once (60s TTL lease)".into()));
                                            refresh_all();
                                        });
                                    }>"Allow Once (60s)"</button>
                                    <button class="btn danger" on:click=move |_| {
                                        let id = req_id_deny.clone();
                                        spawn_local(async move {
                                            let _ = Request::post(&format!("/api/approvals/{id}/decide"))
                                                .json(&json!({"approved": false}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            set_toast.set(Some("Denied vault request".into()));
                                            refresh_all();
                                        });
                                    }>"Deny"</button>
                                </div>
                            </div>
                        }
                    }
                />

                <Show when=move || toast.get().is_some()>
                    <div class="toast row">
                        <span>{move || toast.get().unwrap_or_default()}</span>
                        <button class="btn secondary" on:click=move |_| set_toast.set(None)>"Dismiss"</button>
                    </div>
                </Show>

                // TAB 1: Overview & Harnesses
                <Show when=move || active_tab.get() == Tab::Overview>
                    <div class="section-header">
                        <h2>"Overview & Harness Bindings"</h2>
                        <button class="btn secondary" on:click=move |_| refresh_all()>"Refresh"</button>
                    </div>

                    <div class="stats-grid">
                        <div class="stat-card"><div class="label">"Scenes"</div><div class="value">{move || counts.get().scenes}</div></div>
                        <div class="stat-card"><div class="label">"Methodologies"</div><div class="value">{move || counts.get().methodologies}</div></div>
                        <div class="stat-card"><div class="label">"Memories"</div><div class="value">{move || counts.get().memories}</div></div>
                        <div class="stat-card"><div class="label">"Skills"</div><div class="value">{move || counts.get().skills}</div></div>
                        <div class="stat-card"><div class="label">"Pending Inbox"</div><div class="value">{move || counts.get().pending_inbox}</div></div>
                        <div class="stat-card"><div class="label">"Vault Items"</div><div class="value">{move || counts.get().vault_items}</div></div>
                    </div>

                    <div class="card">
                        <h3>"Mount Policy for Quick Attach"</h3>
                        <div class="form-grid">
                            <input
                                type="text"
                                placeholder="Scenes (e.g. core,coding)"
                                prop:value=move || attach_scenes.get()
                                on:input=move |ev| set_attach_scenes.set(event_target_value(&ev))
                            />
                            <select
                                prop:value=move || attach_vault.get()
                                on:change=move |ev| set_attach_vault.set(event_target_value(&ev))
                            >
                                <option value="deny">"Vault: deny (recommended for coding)"</option>
                                <option value="metadata-only">"Vault: metadata-only"</option>
                                <option value="ask-each-time">"Vault: ask-each-time (JIT approval)"</option>
                            </select>
                        </div>
                    </div>

                    <div class="card">
                        <h3>"AI Harnesses (Claude Code / Codex / Antigravity / DeepSeek Harness)"</h3>
                        <For
                            each=move || harnesses.get()
                            key=|h| h.id.clone()
                            children=move |h| {
                                let hid_attach = h.id.clone();
                                let hid_detach = h.id.clone();
                                let hid_lookup = h.id.clone();
                                view! {
                                    <div class="list-item row">
                                        <div>
                                            <strong>{h.display_name.clone()}</strong>
                                            " "<span class="mono muted">{h.id.clone()}</span>
                                            " "
                                            <span class=if h.installed { "pill ok" } else { "pill" }>
                                                {if h.installed { "Detected" } else { "Not Installed" }}
                                            </span>
                                            <div class="muted" style="margin-top:4px;">
                                                {move || {
                                                    if let Some(b) = bindings.get().into_iter().find(|b| b.harness == hid_lookup) {
                                                        format!("Mounted scenes: [{}] · vault: {}", b.scenes.join(", "), b.vault.policy)
                                                    } else {
                                                        "Not attached yet".to_string()
                                                    }
                                                }}
                                            </div>
                                        </div>
                                        <div class="row">
                                            <button class="btn" on:click=move |_| {
                                                let id = hid_attach.clone();
                                                let scs: Vec<String> = attach_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                                let vp = attach_vault.get();
                                                spawn_local(async move {
                                                    let resp = Request::post(&format!("/api/harnesses/{id}/attach"))
                                                        .json(&json!({"scenes": scs, "vault": vp}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    match resp {
                                                        Ok(r) if r.ok() => set_toast.set(Some(format!("Attached '{id}' successfully"))),
                                                        Ok(r) => set_toast.set(Some(format!("Attach failed: HTTP {}", r.status()))),
                                                        Err(e) => set_toast.set(Some(format!("Attach error: {e}"))),
                                                    }
                                                    refresh_all();
                                                });
                                            }>"Attach / Update"</button>
                                            <button class="btn secondary" on:click=move |_| {
                                                let id = hid_detach.clone();
                                                spawn_local(async move {
                                                    let _ = Request::post(&format!("/api/harnesses/{id}/detach"))
                                                        .json(&EmptyJson {})
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    set_toast.set(Some(format!("Detached '{id}' cleanly")));
                                                    refresh_all();
                                                });
                                            }>"Detach"</button>
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // TAB 2: Review Inbox & Cross-Harness Sync
                <Show when=move || active_tab.get() == Tab::Inbox>
                    <div class="section-header">
                        <h2>"Review Inbox & Session Distillation"</h2>
                        <div class="row">
                            <button class="btn" on:click=move |_| {
                                spawn_local(async move {
                                    set_toast.set(Some("Harvesting & scrubbing sessions across harnesses...".into()));
                                    let resp = Request::post("/api/sync")
                                        .json(&json!({"offline_only": true}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    if let Ok(r) = resp {
                                        if let Ok(v) = r.json::<Value>().await {
                                            let scanned = v["report"]["sessions_scanned"].as_u64().unwrap_or(0);
                                            let queued = v["report"]["candidates_queued"].as_u64().unwrap_or(0);
                                            let scrubbed = v["report"]["secrets_scrubbed"].as_u64().unwrap_or(0);
                                            set_toast.set(Some(format!(
                                                "Sync complete: {scanned} sessions scanned, {scrubbed} secrets scrubbed, {queued} new candidates queued."
                                            )));
                                        }
                                    }
                                    refresh_all();
                                });
                            }>"Sync Sessions (Offline Scrub)"</button>
                            <button class="btn secondary" on:click=move |_| {
                                spawn_local(async move {
                                    set_toast.set(Some("Running LLM-assisted session distillation...".into()));
                                    let _ = Request::post("/api/sync")
                                        .json(&json!({"offline_only": false}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    set_toast.set(Some("LLM sync finished.".into()));
                                    refresh_all();
                                });
                            }>"Sync with LLM"</button>
                        </div>
                    </div>

                    <div class="card">
                        <h3>"Pending Candidates (Human Approval Required Before Committing)"</h3>
                        <Show when=move || inbox.get().is_empty()>
                            <div class="muted">"Review Inbox is clear. Run Sync Sessions or let a bound harness call `pcontext_memory_propose`."</div>
                        </Show>
                        <For
                            each=move || inbox.get()
                            key=|c| c.id.clone()
                            children=move |c| {
                                let cid_ok = c.id.clone();
                                let cid_no = c.id.clone();
                                view! {
                                    <div class="list-item">
                                        <div class="row">
                                            <div>
                                                <span class="pill warn">{c.kind.clone()}</span>
                                                " "<strong>{c.title.clone()}</strong>
                                                " "<span class="muted mono">{format!("[{}]", c.scenes.join(", "))}</span>
                                            </div>
                                            <div class="row">
                                                <button class="btn ok" on:click=move |_| {
                                                    let id = cid_ok.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/inbox/{id}/approve"))
                                                            .json(&json!({}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        set_toast.set(Some(format!("Approved '{id}' into canonical context")));
                                                        refresh_all();
                                                    });
                                                }>"Approve"</button>
                                                <button class="btn danger" on:click=move |_| {
                                                    let id = cid_no.clone();
                                                    spawn_local(async move {
                                                        let _ = Request::post(&format!("/api/inbox/{id}/dismiss"))
                                                            .json(&EmptyJson {})
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        set_toast.set(Some(format!("Dismissed '{id}'")));
                                                        refresh_all();
                                                    });
                                                }>"Dismiss"</button>
                                            </div>
                                        </div>
                                        <div style="margin-top:6px;">{c.body.clone()}</div>
                                        <div class="muted mono" style="margin-top:4px;">
                                            "Source: " {c.proposed_by.clone()} " · Priority: " {c.priority.clone()}
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>

                // TAB 3: Context & Scenes
                <Show when=move || active_tab.get() == Tab::Context>
                    <div class="section-header">
                        <h2>"Scenes, Methodologies & Long-Term Memory"</h2>
                    </div>

                    <div class="card">
                        <h3>"Scenes"</h3>
                        <For
                            each=move || scenes.get()
                            key=|s| s.id.clone()
                            children=move |s| view! {
                                <div class="list-item">
                                    <strong>{s.name}</strong>
                                    " "<span class="pill">{s.id}</span>
                                    {if !s.inherits.is_empty() { format!(" (inherits: {})", s.inherits.join(", ")) } else { String::new() }}
                                    <div class="muted">{s.description}</div>
                                </div>
                            }
                        />
                    </div>

                    <div class="card">
                        <h3>"Add Memory or Methodology"</h3>
                        <div class="form-grid">
                            <select
                                prop:value=move || item_kind.get()
                                on:change=move |ev| set_item_kind.set(event_target_value(&ev))
                            >
                                <option value="methodology">"Methodology / Rule (L2)"</option>
                                <option value="memory">"Long-Term Memory (L1)"</option>
                            </select>
                            <input
                                type="text"
                                placeholder="Title"
                                prop:value=move || item_title.get()
                                on:input=move |ev| set_item_title.set(event_target_value(&ev))
                            />
                            <input
                                type="text"
                                placeholder="Scenes (e.g. coding)"
                                prop:value=move || item_scenes.get()
                                on:input=move |ev| set_item_scenes.set(event_target_value(&ev))
                            />
                        </div>
                        <textarea
                            rows="3"
                            style="width:100%; margin-bottom:10px;"
                            placeholder="Write reusable methodology or long-term personal fact..."
                            prop:value=move || item_body.get()
                            on:input=move |ev| set_item_body.set(event_target_value(&ev))
                        ></textarea>
                        <button class="btn" on:click=move |_| {
                            let kind = item_kind.get();
                            let title = item_title.get();
                            let body = item_body.get();
                            let scs: Vec<String> = item_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                            if title.trim().is_empty() || body.trim().is_empty() {
                                set_toast.set(Some("Title and body are required".into()));
                                return;
                            }
                            spawn_local(async move {
                                let _ = Request::post("/api/items")
                                    .json(&json!({"kind": kind, "title": title, "body": body, "scenes": scs, "priority": "high"}))
                                    .unwrap()
                                    .send()
                                    .await;
                                set_item_title.set(String::new());
                                set_item_body.set(String::new());
                                set_toast.set(Some("Saved context item & re-indexed FTS5".into()));
                                refresh_all();
                            });
                        }>"Save Context Item"</button>
                    </div>

                    <div class="card">
                        <h3>"Active Memories & Methodologies"</h3>
                        <For
                            each=move || items.get()
                            key=|i| i.id.clone()
                            children=move |i| view! {
                                <div class="list-item">
                                    <span class="pill">{i.kind}</span>
                                    " "<span class="pill warn">{i.priority}</span>
                                    " "<strong>{i.title}</strong>
                                    " "<span class="muted mono">{format!("[{}]", i.scenes.join(", "))}</span>
                                    <div style="margin-top:4px;">{i.body}</div>
                                </div>
                            }
                        />
                    </div>
                </Show>

                // TAB 4: L0 Encrypted Vault
                <Show when=move || active_tab.get() == Tab::Vault>
                    <div class="section-header">
                        <h2>"L0 Encrypted Vault (Accounts, Identity & ID Assets)"</h2>
                        <Show when=move || vault_unlocked.get()>
                            <button class="btn danger" on:click=move |_| {
                                spawn_local(async move {
                                    let _ = Request::post("/api/vault/lock").json(&EmptyJson {}).unwrap().send().await;
                                    set_toast.set(Some("Vault locked".into()));
                                    refresh_all();
                                });
                            }>"Lock Vault"</button>
                        </Show>
                    </div>

                    <Show when=move || !vault_unlocked.get()>
                        <div class="card">
                            <h3>{move || if vault_initialized.get() { "Unlock Encrypted Vault" } else { "Initialize L0 Encrypted Vault" }}</h3>
                            <p class="muted">"Encrypted at rest with XChaCha20-Poly1305 + Argon2id / OS Keychain. Never injected into LLM prompts."</p>
                            <div class="row" style="justify-content:flex-start;">
                                <input
                                    type="password"
                                    placeholder="Vault passphrase"
                                    prop:value=move || vault_pass.get()
                                    on:input=move |ev| set_vault_pass.set(event_target_value(&ev))
                                />
                                <button class="btn" on:click=move |_| {
                                    let pass = vault_pass.get();
                                    let is_init = vault_initialized.get();
                                    spawn_local(async move {
                                        let url = if is_init { "/api/vault/unlock" } else { "/api/vault/init" };
                                        let resp = Request::post(url)
                                            .json(&json!({"passphrase": pass}))
                                            .unwrap()
                                            .send()
                                            .await;
                                        match resp {
                                            Ok(r) if r.ok() => {
                                                set_vault_pass.set(String::new());
                                                set_toast.set(Some("Vault unlocked".into()));
                                            }
                                            _ => set_toast.set(Some("Failed to unlock/init vault (check passphrase)".into())),
                                        }
                                        refresh_all();
                                    });
                                }>{move || if vault_initialized.get() { "Unlock" } else { "Initialize Vault" }}</button>
                            </div>
                        </div>
                    </Show>

                    <Show when=move || vault_unlocked.get()>
                        <div class="card">
                            <h3>"Add Encrypted Account / Identity Record"</h3>
                            <div class="form-grid">
                                <input type="text" placeholder="Item ID (e.g. cn-identity)" prop:value=move || rec_id.get() on:input=move |ev| set_rec_id.set(event_target_value(&ev)) />
                                <select prop:value=move || rec_kind.get() on:change=move |ev| set_rec_kind.set(event_target_value(&ev))>
                                    <option value="identity">"Identity Info"</option>
                                    <option value="account">"Account / Password"</option>
                                    <option value="secret">"API Key / Secret"</option>
                                </select>
                                <input type="text" placeholder="Label" prop:value=move || rec_label.get() on:input=move |ev| set_rec_label.set(event_target_value(&ev)) />
                                <input type="text" placeholder="Scenes (life-admin)" prop:value=move || rec_scenes.get() on:input=move |ev| set_rec_scenes.set(event_target_value(&ev)) />
                                <input type="text" placeholder="Field name (e.g. phone)" prop:value=move || rec_key.get() on:input=move |ev| set_rec_key.set(event_target_value(&ev)) />
                                <input type="password" placeholder="Secret value" prop:value=move || rec_val.get() on:input=move |ev| set_rec_val.set(event_target_value(&ev)) />
                            </div>
                            <button class="btn" on:click=move |_| {
                                let id = rec_id.get();
                                let kind = rec_kind.get();
                                let label = rec_label.get();
                                let scs: Vec<String> = rec_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                let mut fields = BTreeMap::new();
                                if !rec_key.get().trim().is_empty() {
                                    fields.insert(rec_key.get().trim().to_string(), rec_val.get());
                                }
                                spawn_local(async move {
                                    let resp = Request::post("/api/vault/items")
                                        .json(&json!({"id": id, "kind": kind, "label": label, "scenes": scs, "policy": "ask-each-time", "fields": fields}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    match resp {
                                        Ok(r) if r.ok() => {
                                            set_rec_val.set(String::new());
                                            set_toast.set(Some("Encrypted record saved to L0 Vault".into()));
                                        }
                                        _ => set_toast.set(Some("Failed to save vault record (check lowercase slug ID)".into())),
                                    }
                                    refresh_all();
                                });
                            }>"Encrypt & Save Record"</button>
                        </div>

                        <div class="card">
                            <h3>"Upload Encrypted ID Photo / Document Asset"</h3>
                            <div class="form-grid">
                                <input type="text" placeholder="Asset ID (e.g. cn-id-front)" prop:value=move || asset_id.get() on:input=move |ev| set_asset_id.set(event_target_value(&ev)) />
                                <input type="text" placeholder="Label (e.g. ID Card Front)" prop:value=move || asset_label.get() on:input=move |ev| set_asset_label.set(event_target_value(&ev)) />
                                <input type="text" placeholder="Scenes (life-admin)" prop:value=move || asset_scenes.get() on:input=move |ev| set_asset_scenes.set(event_target_value(&ev)) />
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
                                if id.is_empty() || b64.is_empty() {
                                    set_toast.set(Some("Choose a file and enter a valid lowercase Asset ID".into()));
                                    return;
                                }
                                spawn_local(async move {
                                    let resp = Request::post("/api/vault/assets")
                                        .json(&json!({"id": id, "label": label, "scenes": scs, "policy": "ask-each-time", "filename": fname, "content_base64": b64}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    match resp {
                                        Ok(r) if r.ok() => {
                                            set_asset_b64.set(String::new());
                                            set_toast.set(Some("Encrypted binary asset stored in L0 Vault".into()));
                                        }
                                        _ => set_toast.set(Some("Asset upload failed".into())),
                                    }
                                    refresh_all();
                                });
                            }>"Encrypt & Store Document"</button>
                        </div>

                        <div class="card">
                            <h3>"Stored Encrypted Vault Catalog (Metadata Only)"</h3>
                            <Show when=move || vault_items.get().is_empty()>
                                <div class="muted">"No items in L0 Vault yet."</div>
                            </Show>
                            <For
                                each=move || vault_items.get()
                                key=|v| v.id.clone()
                                children=move |v| {
                                    let del_id = v.id.clone();
                                    view! {
                                        <div class="list-item row">
                                            <div>
                                                <span class="pill warn">{v.kind}</span>
                                                " "<strong>{v.label}</strong>
                                                " "<span class="mono muted">{v.id}</span>
                                                <div class="muted mono" style="margin-top:4px;">
                                                    "Scenes: [" {v.scenes.join(", ")} "] · Fields: [" {v.field_names.join(", ")} "] · Policy: " {v.policy}
                                                    {if v.has_blob { format!(" · Encrypted Blob: {} ({})", v.blob_filename.unwrap_or_default(), v.blob_mime.unwrap_or_default()) } else { String::new() }}
                                                </div>
                                            </div>
                                            <button class="btn danger" on:click=move |_| {
                                                let id = del_id.clone();
                                                spawn_local(async move {
                                                    let _ = Request::delete(&format!("/api/vault/items/{id}")).send().await;
                                                    set_toast.set(Some(format!("Deleted & zeroized '{id}'")));
                                                    refresh_all();
                                                });
                                            }>"Delete"</button>
                                        </div>
                                    }
                                }
                            />
                        </div>
                    </Show>
                </Show>

                // TAB 5: Audit Trail
                <Show when=move || active_tab.get() == Tab::Audit>
                    <div class="section-header">
                        <h2>"Immutable Vault Audit Trail"</h2>
                        <button class="btn secondary" on:click=move |_| refresh_all()>"Refresh"</button>
                    </div>
                    <div class="card">
                        <table>
                            <thead>
                                <tr>
                                    <th>"Time (UTC)"</th>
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
                                        let badge_cls = if e.outcome == "approved" { "pill ok" } else { "pill danger" };
                                        view! {
                                            <tr>
                                                <td class="mono">{e.timestamp}</td>
                                                <td class="mono">{e.harness}</td>
                                                <td class="mono">{e.scene}</td>
                                                <td class="mono">{e.item_id}</td>
                                                <td class="mono">{e.fields.join(", ")}</td>
                                                <td>{e.reason}</td>
                                                <td>
                                                    <span class=badge_cls>
                                                        {e.outcome}
                                                    </span>
                                                </td>
                                            </tr>
                                        }
                                    }
                                />
                            </tbody>
                        </table>
                    </div>
                </Show>
            </main>
        </div>
    }
}
