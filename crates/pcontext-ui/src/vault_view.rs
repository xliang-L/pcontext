use std::collections::BTreeMap;

use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{FileReader, HtmlInputElement};

use crate::api::*;
use crate::i18n::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultSubTab {
    Items,
    Audit,
}

#[component]
pub fn VaultView(
    lang: ReadSignal<Lang>,
    subtab: ReadSignal<VaultSubTab>,
    set_subtab: WriteSignal<VaultSubTab>,
    vault_initialized: ReadSignal<bool>,
    vault_unlocked: ReadSignal<bool>,
    auto_lock_minutes: ReadSignal<u64>,
    vault_items: ReadSignal<Vec<VaultItemMetaDto>>,
    audit_events: ReadSignal<Vec<AuditEventDto>>,
    prefill_hint: ReadSignal<Option<String>>,
    set_prefill_hint: WriteSignal<Option<String>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    let (vault_pass, set_vault_pass) = signal(String::new());

    // Create / Edit record form
    let (editing_id, set_editing_id) = signal(Option::<String>::None);
    let (rec_id, set_rec_id) = signal(String::new());
    let (rec_kind, set_rec_kind) = signal("identity".to_string());
    let (rec_label, set_rec_label) = signal(String::new());
    let (rec_scenes, set_rec_scenes) = signal("life-admin".to_string());
    let (rec_policy, set_rec_policy) = signal("ask-each-time".to_string());
    let (rec_notes, set_rec_notes) = signal(String::new());
    let (rec_rows, set_rec_rows) = signal(vec![
        ("full_name".to_string(), String::new()),
        ("phone".to_string(), String::new()),
    ]);

    // Apply Vault Hint prefill when jumping from Inbox
    Effect::new(move |_| {
        if let Some(hint) = prefill_hint.get() {
            set_rec_notes.set(hint);
            set_prefill_hint.set(None);
        }
    });

    // Binary asset upload
    let (asset_id, set_asset_id) = signal(String::new());
    let (asset_label, set_asset_label) = signal(String::new());
    let (asset_scenes, set_asset_scenes) = signal("life-admin".to_string());
    let (asset_policy, set_asset_policy) = signal("ask-each-time".to_string());
    let (asset_filename, set_asset_filename) = signal(String::new());
    let (asset_b64, set_asset_b64) = signal(String::new());

    // Reveal modal + 2-step delete confirmation
    let (vault_reveal_modal, set_vault_reveal_modal) = signal(Option::<VaultRevealDto>::None);
    let (revealed_keys, set_revealed_keys) = signal(Vec::<String>::new());
    let (confirm_del_id, set_confirm_del_id) = signal(Option::<String>::None);

    let reset_record_form = move || {
        set_editing_id.set(None);
        set_rec_id.set(String::new());
        set_rec_kind.set("identity".into());
        set_rec_label.set(String::new());
        set_rec_scenes.set("life-admin".into());
        set_rec_policy.set("ask-each-time".into());
        set_rec_notes.set(String::new());
        set_rec_rows.set(vec![
            ("full_name".into(), String::new()),
            ("phone".into(), String::new()),
        ]);
    };

    view! {
        <div>
            <div class="section-header">
                <div>
                    <h2>{move || t("L0 加密保险库 · Agent JIT 授权网关", "L0 Encrypted Vault · Agent JIT Gateway")}</h2>
                    <div class="muted" style="margin-top:3px;">
                        {move || t(
                            "专用于实名身份、关键证件照与高频填表字段；绝不写进提示词，仅在人工即时审批后限时放行，且已受会话令牌与空闲自动锁定保护。",
                            "Local-first JIT credential & ID gateway for AI agents. Never injected into prompts; released only after explicit human approval with TTL auto-wipe."
                        )}
                    </div>
                </div>
                <div class="row-start">
                    <span class="pill">
                        {move || {
                            let m = auto_lock_minutes.get();
                            if m == 0 {
                                t("空闲自动锁定：已关闭", "Auto-lock: Off").to_string()
                            } else if lang.get() == Lang::Zh {
                                format!("空闲自动锁定：{m} 分钟")
                            } else {
                                format!("Auto-lock: {m} min")
                            }
                        }}
                    </span>
                    <button class="btn secondary sm" on:click=move |_| {
                        let msg = t("已发送模拟 JIT 授权弹窗", "Simulated JIT approval request sent").to_string();
                        spawn_local(async move {
                            let _ = Request::post("/api/approvals/simulate").json(&EmptyJson {}).unwrap().send().await;
                            set_toast.set(Some(msg));
                        });
                    }>{move || t("测试 JIT 审批弹窗", "Test JIT Popup")}</button>
                    <Show when=move || vault_unlocked.get()>
                        <button class="btn danger sm" on:click=move |_| {
                            let msg = t("保险库已立即锁定", "Vault locked").to_string();
                            spawn_local(async move {
                                let _ = Request::post("/api/vault/lock").json(&EmptyJson {}).unwrap().send().await;
                                set_vault_reveal_modal.set(None);
                                set_toast.set(Some(msg));
                                on_hub_changed.run(());
                            });
                        }>{move || t("立即锁定", "Lock Now")}</button>
                    </Show>
                </div>
            </div>

            // Subtabs: Vault Items / Audit Log
            <div class="subtabs">
                <button
                    class=move || if subtab.get() == VaultSubTab::Items { "subtab-btn active" } else { "subtab-btn" }
                    on:click=move |_| set_subtab.set(VaultSubTab::Items)
                >
                    <span>{move || t("加密资产目录", "Vault Catalog")}</span>
                    <span class="pill">{move || vault_items.get().len()}</span>
                </button>
                <button
                    class=move || if subtab.get() == VaultSubTab::Audit { "subtab-btn active" } else { "subtab-btn" }
                    on:click=move |_| set_subtab.set(VaultSubTab::Audit)
                >
                    <span>{move || t("访问审计日志", "Access Audit Log")}</span>
                    <span class="pill">{move || audit_events.get().len()}</span>
                </button>
            </div>

            // =================================================================
            // SUBTAB 1: Vault Items
            // =================================================================
            <Show when=move || subtab.get() == VaultSubTab::Items>
                <Show when=move || !vault_unlocked.get()>
                    <div class="card">
                        <h3>{move || if vault_initialized.get() { t("解锁 L0 加密保险库", "Unlock L0 Vault") } else { t("初始化 L0 加密保险库", "Initialize Encrypted Vault") }}</h3>
                        <p class="muted">
                            {move || t(
                                "所有记录与证件图片均采用 XChaCha20-Poly1305 独立加密落盘；本机未授权进程无法通过 localhost 拉取明文。",
                                "Every record and ID document is individually encrypted with XChaCha20-Poly1305 and gated by a per-boot session token."
                            )}
                        </p>
                        <div class="row-start" style="margin-bottom:10px;">
                            <input
                                type="password"
                                placeholder=move || t("输入主口令 / Passphrase", "Master passphrase")
                                prop:value=move || vault_pass.get()
                                on:input=move |ev| set_vault_pass.set(event_target_value(&ev))
                            />
                            <button class="btn" on:click=move |_| {
                                let pass = vault_pass.get();
                                let is_init = vault_initialized.get();
                                let ok_msg = t("保险库已解锁", "Vault unlocked").to_string();
                                let err_msg = t("口令错误或初始化失败（至少 4 位）", "Wrong passphrase or init failed (min 4 chars)").to_string();
                                spawn_local(async move {
                                    let url = if is_init { "/api/vault/unlock" } else { "/api/vault/init" };
                                    let resp = Request::post(url).json(&json!({"passphrase": pass})).unwrap().send().await;
                                    match resp {
                                        Ok(r) if r.ok() => {
                                            set_vault_pass.set(String::new());
                                            set_toast.set(Some(ok_msg));
                                        }
                                        _ => set_toast.set(Some(err_msg)),
                                    }
                                    on_hub_changed.run(());
                                });
                            }>{move || if vault_initialized.get() { t("口令解锁", "Unlock") } else { t("口令初始化", "Init with Passphrase") }}</button>
                            <button class="btn secondary" on:click=move |_| {
                                let is_init = vault_initialized.get();
                                let ok_msg = t("已通过系统钥匙串解锁", "Unlocked via OS Keychain").to_string();
                                let err_msg = t("系统钥匙串解锁未就绪，请使用主口令", "OS Keychain unavailable; use passphrase").to_string();
                                spawn_local(async move {
                                    let resp = if is_init {
                                        Request::post("/api/vault/unlock").json(&json!({})).unwrap().send().await
                                    } else {
                                        Request::post("/api/vault/init").json(&json!({"use_keychain": true})).unwrap().send().await
                                    };
                                    match resp {
                                        Ok(r) if r.ok() => set_toast.set(Some(ok_msg)),
                                        _ => set_toast.set(Some(err_msg)),
                                    }
                                    on_hub_changed.run(());
                                });
                            }>{move || if vault_initialized.get() { t("系统钥匙串解锁", "Unlock via Keychain") } else { t("系统钥匙串初始化", "Init via OS Keychain") }}</button>
                        </div>
                    </div>
                </Show>

                <Show when=move || vault_unlocked.get()>
                    <div class="card">
                        <div class="row" style="margin-bottom:10px;">
                            <h3 style="margin:0;">
                                {move || if let Some(eid) = editing_id.get() {
                                    if lang.get() == Lang::Zh {
                                        format!("编辑加密记录：{eid}")
                                    } else {
                                        format!("Edit Vault Record: {eid}")
                                    }
                                } else {
                                    t("录入结构化加密资料（支持多字段模板）", "Add Encrypted Record").to_string()
                                }}
                            </h3>
                            <div class="row-start">
                                <Show when=move || editing_id.get().is_some()>
                                    <button class="btn secondary sm" on:click=move |_| reset_record_form()>
                                        {move || t("取消编辑", "Cancel Edit")}
                                    </button>
                                </Show>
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
                            <input
                                type="text"
                                placeholder=move || t("条目 ID（如 cn-identity）", "Item ID (e.g. cn-identity)")
                                prop:disabled=move || editing_id.get().is_some()
                                prop:value=move || rec_id.get()
                                on:input=move |ev| set_rec_id.set(event_target_value(&ev))
                            />
                            <select prop:value=move || rec_kind.get() on:change=move |ev| set_rec_kind.set(event_target_value(&ev))>
                                <option value="identity">{move || t("实名身份 (Identity)", "Identity")}</option>
                                <option value="account">{move || t("账号密码 (Account)", "Account")}</option>
                                <option value="secret">{move || t("API 密钥 (Secret)", "Secret")}</option>
                            </select>
                            <input
                                type="text"
                                placeholder=move || t("名称标签", "Label")
                                prop:value=move || rec_label.get()
                                on:input=move |ev| set_rec_label.set(event_target_value(&ev))
                            />
                            <input
                                type="text"
                                placeholder=move || t("归属场景（默认 life-admin）", "Scenes (default: life-admin)")
                                prop:value=move || rec_scenes.get()
                                on:input=move |ev| set_rec_scenes.set(event_target_value(&ev))
                            />
                            <select prop:value=move || rec_policy.get() on:change=move |ev| set_rec_policy.set(event_target_value(&ev))>
                                <option value="ask-each-time">{move || t("策略: ask-each-time (按次弹窗授权)", "Policy: ask-each-time")}</option>
                                <option value="metadata-only">{move || t("策略: metadata-only (仅暴露目录)", "Policy: metadata-only")}</option>
                                <option value="deny">{move || t("策略: deny (完全禁止 Agent 读取)", "Policy: deny")}</option>
                            </select>
                        </div>

                        <For
                            each={move || rec_rows.get().into_iter().enumerate().collect::<Vec<_>>()}
                            key=|(idx, _)| *idx
                            children=move |(idx, (k, v))| view! {
                                <div class="kv-row">
                                    <input
                                        type="text"
                                        placeholder=move || t("字段名 (如 phone)", "Field key (e.g. phone)")
                                        prop:value=k
                                        on:input=move |ev| {
                                            let nv = event_target_value(&ev);
                                            set_rec_rows.update(|rows| if let Some(r) = rows.get_mut(idx) { r.0 = nv; });
                                        }
                                    />
                                    <input
                                        type="password"
                                        placeholder=move || t("敏感值（加密存储）", "Secret value (encrypted)")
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
                                <input
                                    type="text"
                                    placeholder=move || t("备注（可选）", "Notes (optional)")
                                    prop:value=move || rec_notes.get()
                                    on:input=move |ev| set_rec_notes.set(event_target_value(&ev))
                                />
                            </div>
                            <button class="btn" on:click=move |_| {
                                let ed = editing_id.get();
                                let id = rec_id.get();
                                let kind = rec_kind.get();
                                let label = rec_label.get();
                                let policy = rec_policy.get();
                                let scs: Vec<String> = rec_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                let mut fields = BTreeMap::new();
                                for (k, v) in rec_rows.get() {
                                    if !k.trim().is_empty() {
                                        fields.insert(k.trim().to_string(), v);
                                    }
                                }
                                let notes = Some(rec_notes.get()).filter(|s| !s.trim().is_empty());
                                let ok_msg = if ed.is_some() {
                                    t("已加密更新保险库记录", "Vault record updated").to_string()
                                } else {
                                    t("已加密写入 L0 保险库", "Encrypted & saved to L0 Vault").to_string()
                                };
                                let err_msg = t("保存失败，请检查小写英文 ID 与必填项", "Failed; verify lowercase ID and required fields").to_string();
                                spawn_local(async move {
                                    let resp = if let Some(eid) = ed {
                                        Request::put(&format!("/api/vault/items/{eid}"))
                                            .json(&json!({"kind": kind, "label": label, "scenes": scs, "policy": policy, "fields": fields, "notes": notes}))
                                            .unwrap()
                                            .send()
                                            .await
                                    } else {
                                        Request::post("/api/vault/items")
                                            .json(&json!({"id": id, "kind": kind, "label": label, "scenes": scs, "policy": policy, "fields": fields, "notes": notes}))
                                            .unwrap()
                                            .send()
                                            .await
                                    };
                                    if matches!(resp, Ok(r) if r.ok()) {
                                        reset_record_form();
                                        set_toast.set(Some(ok_msg));
                                    } else {
                                        set_toast.set(Some(err_msg));
                                    }
                                    on_hub_changed.run(());
                                });
                            }>{move || if editing_id.get().is_some() { t("保存加密修改", "Save Changes") } else { t("加密保存", "Encrypt & Save") }}</button>
                        </div>
                    </div>

                    <div class="card">
                        <h3>{move || t("加密上传关键证件照 / 文档（身份证、护照、签名图）", "Upload Encrypted ID Photo / Document")}</h3>
                        <div class="form-grid">
                            <input
                                type="text"
                                placeholder=move || t("资产 ID（如 cn-id-front）", "Asset ID (e.g. cn-id-front)")
                                prop:value=move || asset_id.get()
                                on:input=move |ev| set_asset_id.set(event_target_value(&ev))
                            />
                            <input
                                type="text"
                                placeholder=move || t("名称（如 身份证人像面）", "Label (e.g. ID Card Front)")
                                prop:value=move || asset_label.get()
                                on:input=move |ev| set_asset_label.set(event_target_value(&ev))
                            />
                            <input
                                type="text"
                                placeholder=move || t("场景（life-admin）", "Scenes (life-admin)")
                                prop:value=move || asset_scenes.get()
                                on:input=move |ev| set_asset_scenes.set(event_target_value(&ev))
                            />
                            <select prop:value=move || asset_policy.get() on:change=move |ev| set_asset_policy.set(event_target_value(&ev))>
                                <option value="ask-each-time">{move || t("策略: ask-each-time", "Policy: ask-each-time")}</option>
                                <option value="metadata-only">{move || t("策略: metadata-only", "Policy: metadata-only")}</option>
                                <option value="deny">{move || t("策略: deny", "Policy: deny")}</option>
                            </select>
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
                            let policy = asset_policy.get();
                            let scs: Vec<String> = asset_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                            let fname = asset_filename.get();
                            let b64 = asset_b64.get();
                            if id.trim().is_empty() || b64.is_empty() {
                                set_toast.set(Some(t("请选择本地文件并输入小写资产 ID", "Select a file and enter a lowercase Asset ID").into()));
                                return;
                            }
                            let ok_msg = t("证件文件已加密入库（原文件未明文留存）", "Document encrypted & stored").to_string();
                            let err_msg = t("上传失败，请检查 ID 格式", "Upload failed; check ID format").to_string();
                            spawn_local(async move {
                                let resp = Request::post("/api/vault/assets")
                                    .json(&json!({"id": id, "label": label, "scenes": scs, "policy": policy, "filename": fname, "content_base64": b64}))
                                    .unwrap()
                                    .send()
                                    .await;
                                if matches!(resp, Ok(r) if r.ok()) {
                                    set_asset_id.set(String::new());
                                    set_asset_label.set(String::new());
                                    set_asset_b64.set(String::new());
                                    set_toast.set(Some(ok_msg));
                                } else {
                                    set_toast.set(Some(err_msg));
                                }
                                on_hub_changed.run(());
                            });
                        }>{move || t("加密入库", "Encrypt & Store")}</button>
                    </div>

                    <div class="card">
                        <h3>{move || t("保险库资产目录（列表仅展示元数据，点击可解密查看或编辑）", "Encrypted Vault Catalog (Metadata Only)")}</h3>
                        <Show when=move || vault_items.get().is_empty()>
                            <div class="muted">{move || t("保险库暂无条目。", "No items in L0 Vault yet.")}</div>
                        </Show>
                        <For
                            each=move || vault_items.get()
                            key=|v| format!("{}:{}:{}", v.id, v.label, v.policy)
                            children=move |v| {
                                let vid_open = v.id.clone();
                                let vid_edit = v.id.clone();
                                let vid_del = v.id.clone();
                                let vid_chk = v.id.clone();
                                let vid_set = v.id.clone();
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
                                            }>{move || t("查看 / 复制", "Reveal")}</button>

                                            <button class="btn secondary sm" on:click=move |_| {
                                                let id = vid_edit.clone();
                                                let msg = t("已载入到上方表单，可直接修改并保存", "Loaded into form above for editing").to_string();
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::get(&format!("/api/vault/items/{id}/secret")).send().await {
                                                        if let Ok(dto) = r.json::<VaultRevealDto>().await {
                                                            set_editing_id.set(Some(dto.meta.id.clone()));
                                                            set_rec_id.set(dto.meta.id);
                                                            if dto.meta.kind != "asset" {
                                                                set_rec_kind.set(dto.meta.kind);
                                                            }
                                                            set_rec_label.set(dto.meta.label);
                                                            set_rec_scenes.set(dto.meta.scenes.join(","));
                                                            set_rec_policy.set(dto.meta.policy);
                                                            set_rec_notes.set(dto.secret.notes.unwrap_or_default());
                                                            let rows: Vec<(String, String)> = dto.secret.fields.into_iter().collect();
                                                            if rows.is_empty() {
                                                                set_rec_rows.set(vec![(String::new(), String::new())]);
                                                            } else {
                                                                set_rec_rows.set(rows);
                                                            }
                                                            set_toast.set(Some(msg));
                                                        }
                                                    }
                                                });
                                            }>{move || t("编辑", "Edit")}</button>

                                            {move || if confirm_del_id.get().as_deref() == Some(vid_chk.as_str()) {
                                                let id = vid_del.clone();
                                                let is_zh = lang.get() == Lang::Zh;
                                                view! {
                                                    <div class="row-start">
                                                        <button class="btn danger sm" on:click=move |_| {
                                                            let id2 = id.clone();
                                                            set_confirm_del_id.set(None);
                                                            spawn_local(async move {
                                                                let _ = Request::delete(&format!("/api/vault/items/{id2}")).send().await;
                                                                let msg = if is_zh {
                                                                    format!("已覆零销毁 '{id2}'")
                                                                } else {
                                                                    format!("Zeroized & destroyed '{id2}'")
                                                                };
                                                                set_toast.set(Some(msg));
                                                                on_hub_changed.run(());
                                                            });
                                                        }>{move || t("确认覆零销毁", "Confirm Destroy")}</button>
                                                        <button class="btn secondary sm" on:click=move |_| set_confirm_del_id.set(None)>
                                                            {move || t("取消", "Cancel")}
                                                        </button>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                let id = vid_set.clone();
                                                view! {
                                                    <button class="btn danger sm" on:click=move |_| set_confirm_del_id.set(Some(id.clone()))>
                                                        {move || t("销毁", "Destroy")}
                                                    </button>
                                                }.into_any()
                                            }}
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </Show>
            </Show>

            // =================================================================
            // SUBTAB 2: Immutable Vault Audit Log (moved from Settings!)
            // =================================================================
            <Show when=move || subtab.get() == VaultSubTab::Audit>
                <div class="card">
                    <div class="row" style="margin-bottom:10px;">
                        <h3 style="margin:0;">{move || t("不可篡改 L0 保险库访问审计记录", "Immutable Vault Access Audit Log")}</h3>
                        <button class="btn secondary sm" on:click=move |_| on_hub_changed.run(())>
                            {move || t("刷新", "Refresh")}
                        </button>
                    </div>
                    <Show when=move || audit_events.get().is_empty()>
                        <div class="muted">{move || t("暂无保险库访问审计记录。", "No vault audit events recorded yet.")}</div>
                    </Show>
                    <Show when=move || !audit_events.get().is_empty()>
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
                    </Show>
                </div>
            </Show>

            // =================================================================
            // MODAL: Vault Secret Reveal + 1-Click Copy + In-Memory ID Preview
            // =================================================================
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
                                            let k_copy = k.clone();
                                            let v_show = v.clone();
                                            let v_copy = v.clone();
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
                                                    <div class="row-start">
                                                        <button class="btn secondary sm" on:click=move |_| {
                                                            let val = v_copy.clone();
                                                            let key_lbl = k_copy.clone();
                                                            let is_zh = lang.get() == Lang::Zh;
                                                            if let Some(win) = web_sys::window() {
                                                                let _ = win.navigator().clipboard().write_text(&val);
                                                                let msg = if is_zh {
                                                                    format!("已复制 '{key_lbl}' 到剪贴板（请及时清理）")
                                                                } else {
                                                                    format!("Copied '{key_lbl}' to clipboard")
                                                                };
                                                                set_toast.set(Some(msg));
                                                            }
                                                        }>{move || t("复制", "Copy")}</button>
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
