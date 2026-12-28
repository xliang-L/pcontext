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
use crate::icons::*;
use crate::ux;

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
    unlock_mode: ReadSignal<String>,
    prefill_hint: ReadSignal<Option<(String, String)>>,
    set_prefill_hint: WriteSignal<Option<(String, String)>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    let (vault_pass, set_vault_pass) = signal(String::new());
    let (confirm_pass, set_confirm_pass) = signal(String::new());
    let (unlocking, set_unlocking) = signal(false);
    let (from_hint, set_from_hint) = signal(Option::<String>::None);

    // Modals: Record Create/Edit & Asset Upload
    let (show_record_modal, set_show_record_modal) = signal(false);
    let (show_asset_modal, set_show_asset_modal) = signal(false);

    let (edit_version, set_edit_version) = signal(Option::<String>::None);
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

    // Binary asset upload modal state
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

    let open_new_record_modal = move || {
        set_edit_version.set(None);
        set_from_hint.set(None);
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
        set_show_record_modal.set(true);
    };

    Effect::new(move |_| {
        if vault_unlocked.get() {
            if let Some((id, _)) = prefill_hint.get() {
                open_new_record_modal();
                set_from_hint.set(Some(id));
                set_rec_kind.set("secret".into());
                set_rec_rows.set(vec![
                    ("api_key".into(), String::new()),
                    ("provider".into(), String::new()),
                ]);
                set_prefill_hint.set(None);
            }
        } else {
            set_edit_version.set(None);
            set_from_hint.set(None);
            set_confirm_del_id.set(None);
            set_show_record_modal.set(false);
            set_show_asset_modal.set(false);
            set_vault_reveal_modal.set(None);
            set_revealed_keys.set(vec![]);
            set_rec_rows.set(vec![]);
            set_rec_notes.set(String::new());
            set_asset_b64.set(String::new());
        }
    });
    let close_record = move || {
        set_show_record_modal.set(false);
        set_from_hint.set(None);
        set_rec_rows.set(vec![]);
        set_rec_notes.set(String::new());
    };
    let close_asset = move || {
        set_show_asset_modal.set(false);
        set_asset_b64.set(String::new());
    };
    let unlock = move |keychain: bool| {
        if unlocking.get() {
            return;
        }
        let init = !vault_initialized.get();
        let pass = vault_pass.get();
        if !keychain && init && (pass.chars().count() < 8 || pass != confirm_pass.get()) {
            set_toast.set(Some(
                t(
                    "请使用至少 8 个字符的口令，两次输入需一致",
                    "Use at least 8 characters and confirm the same passphrase",
                )
                .into(),
            ));
            return;
        }
        let body = if keychain {
            json!({"use_keychain":true})
        } else {
            json!({"passphrase":pass})
        };
        let msg = t("保险库已解锁", "Vault unlocked").to_string();
        let bad = t("口令错误，请重试", "Incorrect passphrase. Try again.").to_string();
        set_unlocking.set(true);
        spawn_local(async move {
            let result = ux::post(
                if init {
                    "/api/vault/init"
                } else {
                    "/api/vault/unlock"
                },
                body,
            )
            .await;
            set_unlocking.set(false);
            match result {
                Ok(_) => {
                    set_vault_pass.set(String::new());
                    set_confirm_pass.set(String::new());
                    set_toast.set(Some(msg));
                    on_hub_changed.run(());
                }
                Err(e) => set_toast.set(Some(
                    if !keychain && !init && e.contains("decryption failed") {
                        bad
                    } else {
                        e
                    },
                )),
            }
        });
    };

    let open_new_asset_modal = move || {
        set_asset_id.set(String::new());
        set_asset_label.set(String::new());
        set_asset_scenes.set("life-admin".into());
        set_asset_policy.set("ask-each-time".into());
        set_asset_filename.set(String::new());
        set_asset_b64.set(String::new());
        set_show_asset_modal.set(true);
    };

    view! {
        <div>
            <div class="page-header vault-header">
                <div>
                    <h2 class="page-title">{move || t("L0 加密保险库", "L0 Encrypted Vault")}</h2>
                    <div class="page-desc">
                        {move || t(
                            "资料在本机加密。工具申请资料时，由你逐次决定是否提供。",
                            "Stored on this device. Review each request before sharing."
                        )}
                    </div>
                </div>
                <div class="row-start">
                    <span class="pill">
                        {move || {
                            let m = auto_lock_minutes.get();
                            if m == 0 {
                                t("自动锁定：关闭", "Auto-lock: Off").to_string()
                            } else if lang.get() == Lang::Zh {
                                format!("空闲 {m} 分钟自动锁定")
                            } else {
                                format!("Auto-lock {m}m")
                            }
                        }}
                    </span>
                    <Show when=move || vault_unlocked.get()>
                        <button class="btn secondary sm" on:click=move |_| open_new_asset_modal()>
                            {icon_plus()}
                            <span>{move || t("上传证件照", "Upload ID")}</span>
                        </button>
                        <button class="btn sm" on:click=move |_| open_new_record_modal()>
                            {icon_plus()}
                            <span>{move || t("新增记录", "New Record")}</span>
                        </button>
                        <button class="btn danger sm" on:click=move |_| {
                            let msg = t("保险库已锁定", "Vault locked").to_string();
                            spawn_local(async move {
                                if let Err(e)=crate::ux::read_response(Request::post("/api/vault/lock").json(&EmptyJson {}).unwrap().send().await).await{set_toast.set(Some(e));return;}
                                set_vault_reveal_modal.set(None);
                                set_toast.set(Some(msg));
                                on_hub_changed.run(());
                            });
                        }>{move || t("锁定", "Lock")}</button>
                    </Show>
                </div>
            </div>

            // Segmented Subtabs + Self-Test Link
            <div class="row" style="margin-bottom:16px;">
                <div class="segmented" style="margin-bottom:0;">
                    <button
                        class=move || if subtab.get() == VaultSubTab::Items { "seg-btn active" } else { "seg-btn" }
                        on:click=move |_| set_subtab.set(VaultSubTab::Items)
                    >
                        <span>{move || t("加密资产", "Vault Catalog")}</span>
                        <Show when=move ||vault_unlocked.get()><span class="pill">{move || vault_items.get().len()}</span></Show>
                    </button>
                    <button
                        class=move || if subtab.get() == VaultSubTab::Audit { "seg-btn active" } else { "seg-btn" }
                        on:click=move |_| set_subtab.set(VaultSubTab::Audit)
                    >
                        <span>{move || t("访问审计日志", "Audit Trail")}</span>
                        <span class="pill">{move || audit_events.get().len()}</span>
                    </button>
                </div>

                <button class="btn ghost xs" on:click=move |_| {
                    let msg = t("已触发一条模拟 JIT 审批弹窗", "Simulated JIT approval triggered").to_string();
                    spawn_local(async move {
                        if let Err(e)=crate::ux::read_response(Request::post("/api/approvals/simulate").json(&EmptyJson {}).unwrap().send().await).await{set_toast.set(Some(e));return;}
                        set_toast.set(Some(msg));
                    });
                }>{move || t("模拟 JIT 审批演练", "Simulate JIT Request")}</button>
            </div>

            // =================================================================
            // SUBTAB 1: VAULT CATALOG OR CENTERED LOCK HERO
            // =================================================================
            <Show when=move || subtab.get() == VaultSubTab::Items>
                // 1Password-grade Centered Lock / Init Hero
                <Show when=move || !vault_unlocked.get()>
                    <div class="vault-hero">
                        <div class="vault-hero-icon">{icon_lock()}</div>
                        <h3 style="margin:0 0 6px; font-size:17px;">
                            {move || if vault_initialized.get() {
                                t("L0 保险库已锁定", "L0 Vault is Locked")
                            } else {
                                t("开启本地 L0 加密保险库", "Set Up Local L0 Vault")
                            }}
                        </h3>
                        <p class="muted" style="margin:0;">
                            {move || if vault_initialized.get() {
                                t("解锁后即可查看、编辑资产或响应 AI 工具的按次授权请求。", "Unlock to manage encrypted records or approve agent JIT requests.")
                            } else {
                                t("选择系统钥匙串（推荐，免记口令）或设置主口令完成初始化。", "Use OS Keychain (recommended) or a master passphrase to initialize.")
                            }}
                        </p>

                        <div class="vault-features">
                            <div class="vault-feat">
                                <strong>{move || t("独立强加密", "XChaCha20")}</strong>
                                {move || t("每条记录与证件照独立密文落盘", "Per-item AEAD encryption at rest")}
                            </div>
                            <div class="vault-feat">
                                <strong>{move || t("独立于提示词", "Separate from prompts")}</strong>
                                {move || t("绝不注入系统提示词，隔离会话", "Never injected into system prompts")}
                            </div>
                            <div class="vault-feat">
                                <strong>{move || t("按次审批 + 覆零", "JIT + Auto-Wipe")}</strong>
                                {move || t("临时文件到期后自动清理", "Temporary files expire automatically")}
                            </div>
                        </div>

                        <Show when=move||prefill_hint.get().is_some()>
                            <p class="hint-copy">{move||t("原提示会留在收件箱，直至你保存记录。","The reminder stays in your inbox until you save a record.")}</p>
                        </Show>
                        <Show when=move||!vault_initialized.get() || unlock_mode.get()!="keychain">
                            <div class="vault-pass">
                                <input type="password" data-enter="vault-submit" aria-label=move||t("主口令","Passphrase")
                                    placeholder=move||if vault_initialized.get(){t("输入主口令","Master passphrase")}else{t("设置主口令，至少 8 个字符","New passphrase, 8+ characters")}
                                    prop:value=move||vault_pass.get() on:input=move|e|set_vault_pass.set(event_target_value(&e))/>
                                <Show when=move||!vault_initialized.get()>
                                    <input type="password" data-enter="vault-submit" autocomplete="new-password" placeholder=move||t("再次输入主口令","Repeat passphrase")
                                      prop:value=move||confirm_pass.get() on:input=move|e|set_confirm_pass.set(event_target_value(&e))/>
                                </Show>
                                <button id="vault-submit" class="btn" disabled=move||unlocking.get()||vault_pass.get().is_empty()
                                    on:click=move |_|unlock(false)>{move||if vault_initialized.get(){t("口令解锁","Unlock")}else{t("用口令创建保险库","Create vault")}}</button>
                            </div>
                        </Show>
                        <Show when=move||!vault_initialized.get() || unlock_mode.get()=="keychain">
                            <button class="btn secondary sm" style="width:100%;max-width:340px;" disabled=move||unlocking.get() on:click=move |_|unlock(true)>
                                {move||if vault_initialized.get(){t("使用系统钥匙串解锁","Unlock with keychain")}else{t("使用系统钥匙串创建","Create with system keychain")}}
                            </button>
                        </Show>
                    </div>
                </Show>

                // Unlocked Clean Catalog List (No Giant Forms Blocking View!)
                <Show when=move || vault_unlocked.get()>
                    <div class="card card-flush">
                        <div class="card-header">
                            <h3>{move || t("加密资产目录（仅展示元数据）", "Encrypted Catalog (Metadata Only)")}</h3>
                            <span class="subtle">{move || t("点击「查看」在内存解密并支持一键复制", "Click Reveal to decrypt in-memory")}</span>
                        </div>

                        <Show when=move || vault_items.get().is_empty()>
                            <div class="empty-state">
                                <div class="empty-icon">{icon_shield()}</div>
                                <div class="empty-title">{move || t("保险库中还没有资料", "Your Vault is Empty")}</div>
                                <div class="empty-sub">
                                    {move || t(
                                        "可录入实名身份信息、高频账号密码，或上传身份证/护照图片，在需要填表时通过 JIT 弹窗安全授权给 AI。",
                                        "Store legal identity fields, credentials, or ID document photos for JIT agent handoff."
                                    )}
                                </div>
                                <div class="row-start">
                                    <button class="btn sm" on:click=move |_| open_new_record_modal()>
                                        {icon_plus()}
                                        <span>{move || t("新增结构化资料", "Add Record")}</span>
                                    </button>
                                    <button class="btn secondary sm" on:click=move |_| open_new_asset_modal()>
                                        {icon_plus()}
                                        <span>{move || t("上传证件照", "Upload ID Photo")}</span>
                                    </button>
                                </div>
                            </div>
                        </Show>

                        <For
                            each=move || vault_items.get()
                            key=|v| format!("{}:{}", v.id, v.updated_at)
                            children=move |v| {
                                let vid_open = v.id.clone();
                                let vid_edit = v.id.clone();
                                let vid_del = v.id.clone();
                                let vid_chk = v.id.clone();
                                let vid_set = v.id.clone();
                                view! {
                                    <div class="list-row">
                                        <div class="list-row-body">
                                            <div class="row-start" style="gap:6px; margin-bottom:4px;">
                                                <span class="pill warn">{v.kind}</span>
                                                <strong style="font-size:13.5px;">{v.label}</strong>
                                                <span class="subtle mono">{v.id}</span>
                                            </div>
                                            <div class="subtle mono">
                                                "Scenes: [" {v.scenes.join(", ")} "] · Policy: " {v.policy}
                                                {(!v.field_names.is_empty()).then(|| format!(" · Fields: {}", v.field_names.join(", ")))}
                                                {if v.has_blob {
                                                    format!(" · File: {} ({} B)", v.blob_filename.unwrap_or_default(), v.blob_size.unwrap_or(0))
                                                } else {
                                                    String::new()
                                                }}
                                            </div>
                                        </div>
                                        <div class="list-row-actions">
                                            <button class="btn secondary xs" on:click=move |_| {
                                                let id = vid_open.clone();
                                                set_revealed_keys.set(Vec::new());
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::get(&format!("/api/vault/items/{id}/secret")).send().await {
                                                        if let Ok(dto) = r.json::<VaultRevealDto>().await {
                                                            set_vault_reveal_modal.set(Some(dto));
                                                        }
                                                    }
                                                });
                                            }>{move || t("查看", "Reveal")}</button>

                                            <button class="btn ghost xs" on:click=move |_| {
                                                let id = vid_edit.clone();
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::get(&format!("/api/vault/items/{id}/secret")).send().await {
                                                        if let Ok(dto) = r.json::<VaultRevealDto>().await {
                                                            set_editing_id.set(Some(dto.meta.id.clone()));
                                                            set_rec_id.set(dto.meta.id);
                                                            set_edit_version.set(Some(dto.meta.updated_at));
                                                            set_from_hint.set(None);
                                                            set_rec_kind.set(dto.meta.kind);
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
                                                            set_show_record_modal.set(true);
                                                        }
                                                    }
                                                });
                                            }>{move || t("编辑", "Edit")}</button>

                                            {move || if confirm_del_id.get().as_deref() == Some(vid_chk.as_str()) {
                                                let id = vid_del.clone();
                                                let is_zh = lang.get() == Lang::Zh;
                                                view! {
                                                    <div class="row-start" style="gap:4px;">
                                                        <button class="btn danger xs" on:click=move |_| {
                                                            let id2 = id.clone();
                                                            set_confirm_del_id.set(None);
                                                            spawn_local(async move {
                                                                if let Err(e)=crate::ux::read_response(Request::delete(&format!("/api/vault/items/{id2}")).send().await).await{set_toast.set(Some(e));return;}
                                                                set_toast.set(Some(if is_zh { format!("已删除 {id2}") } else { format!("Deleted {id2}") }));
                                                                on_hub_changed.run(());
                                                            });
                                                        }>{move || t("确认销毁", "Confirm")}</button>
                                                        <button class="btn ghost xs" on:click=move |_| set_confirm_del_id.set(None)>
                                                            {move || t("取消", "Cancel")}
                                                        </button>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                let id = vid_set.clone();
                                                view! {
                                                    <button class="btn ghost xs" on:click=move |_| set_confirm_del_id.set(Some(id.clone()))>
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
            // SUBTAB 2: AUDIT LOG
            // =================================================================
            <Show when=move || subtab.get() == VaultSubTab::Audit>
                <div class="card card-flush">
                    <div class="card-header">
                        <h3>{move || t("不可篡改访问审计记录", "Immutable Vault Audit Log")}</h3>
                        <button class="btn ghost xs" on:click=move |_| on_hub_changed.run(())>
                            {icon_refresh()}
                            <span>{move || t("刷新", "Refresh")}</span>
                        </button>
                    </div>
                    <Show when=move || audit_events.get().is_empty()>
                        <div class="empty-state" style="padding:34px;">
                            <div class="empty-title">{move || t("暂无访问记录", "No Audit Events Yet")}</div>
                            <div class="empty-sub">{move || t("每次 AI 工具发起的 L0 敏感资料访问（批准、拒绝、超时或被策略拦截）都会永久记录于此。", "Every vault request—approved, denied, expired, or blocked—is permanently logged here.")}</div>
                        </div>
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
                                                <td class="mono subtle">{e.timestamp}</td>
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
            // MODAL: Create / Edit Encrypted Record
            // =================================================================
            <Show when=move || show_record_modal.get()>
                <div class="modal-backdrop" on:click=move |_|close_record()>
                    <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>
                                {move || if let Some(eid) = editing_id.get() {
                                    format!("{} · {eid}", t("编辑加密记录", "Edit Vault Record"))
                                } else {
                                    t("新增结构化加密资料", "New Encrypted Record").to_string()
                                }}
                            </h3>
                            <button class="btn ghost sm" on:click=move |_|close_record()>"×"</button>
                        </div>

                        <Show when=move||from_hint.get().is_some()>
                            <p class="subtle">{move||t("会话中的敏感值已过滤，请重新填写。保存后才会关闭提醒。","The original value was filtered. Enter it here to save and resolve the reminder.")}</p>
                        </Show>
                        <Show when=move || editing_id.get().is_none()>
                            <div class="preset-bar">
                                <span class="subtle">{move || t("快速模板：", "Templates:")}</span>
                                <button class="chip" on:click=move |_| {
                                    set_rec_kind.set("identity".into());
                                    set_rec_rows.set(vec![
                                        ("full_name".into(), String::new()),
                                        ("id_number".into(), String::new()),
                                        ("phone".into(), String::new()),
                                        ("email".into(), String::new()),
                                        ("address".into(), String::new()),
                                    ]);
                                }>{move || t("实名身份", "Identity")}</button>
                                <button class="chip" on:click=move |_| {
                                    set_rec_kind.set("account".into());
                                    set_rec_rows.set(vec![
                                        ("service".into(), String::new()),
                                        ("username".into(), String::new()),
                                        ("password".into(), String::new()),
                                        ("url".into(), String::new()),
                                    ]);
                                }>{move || t("账号密码", "Account")}</button>
                                <button class="chip" on:click=move |_| {
                                    set_rec_kind.set("secret".into());
                                    set_rec_rows.set(vec![
                                        ("provider".into(), String::new()),
                                        ("api_key".into(), String::new()),
                                    ]);
                                }>{move || t("API 密钥", "Secret")}</button>
                            </div>
                        </Show>

                        <div class="form-grid">
                            <div class="field-group">
                                <label class="field-label">{move || t("条目 ID", "Item ID")}</label>
                                <input
                                    type="text"
                                    placeholder="cn-identity"
                                    prop:disabled=move || editing_id.get().is_some()
                                    prop:value=move || rec_id.get()
                                    on:input=move |ev| set_rec_id.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("类别", "Kind")}</label>
                                <select disabled=move || rec_kind.get()=="asset" prop:value=move || rec_kind.get() on:change=move |ev| set_rec_kind.set(event_target_value(&ev))>
                                    <Show when=move || rec_kind.get()=="asset"><option value="asset" selected=move||rec_kind.get()=="asset">{move||t("附件","Attachment")}</option></Show>
                                    <option value="identity" selected=move||rec_kind.get()=="identity">{move || t("实名身份", "Identity")}</option>
                                    <option value="account" selected=move||rec_kind.get()=="account">{move || t("账号密码", "Account")}</option>
                                    <option value="secret" selected=move||rec_kind.get()=="secret">{move || t("API 密钥", "Secret")}</option>
                                </select>
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("显示名称", "Label")}</label>
                                <input
                                    type="text"
                                    placeholder=move || t("个人实名资料", "Legal Identity")
                                    prop:value=move || rec_label.get()
                                    on:input=move |ev| set_rec_label.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("归属场景", "Scenes")}</label>
                                <input
                                    type="text"
                                    placeholder="life-admin"
                                    prop:value=move || rec_scenes.get()
                                    on:input=move |ev| set_rec_scenes.set(event_target_value(&ev))
                                />
                            </div>
                        </div>

                        <div class="field-group" style="margin-bottom:12px;">
                            <label class="field-label">{move || t("授权策略", "Access Policy")}</label>
                            <select prop:value=move || rec_policy.get() on:change=move |ev| set_rec_policy.set(event_target_value(&ev))>
                                <option value="ask-each-time" selected=move||rec_policy.get()=="ask-each-time">{move || t("每次弹窗审批 (ask-each-time)", "JIT Approval (ask-each-time)")}</option>
                                <option value="metadata-only" selected=move||rec_policy.get()=="metadata-only">{move || t("仅可见目录 (metadata-only)", "Catalog Only (metadata-only)")}</option>
                                <option value="deny" selected=move||rec_policy.get()=="deny">{move || t("禁止任何 Agent 读取 (deny)", "Deny All Agents (deny)")}</option>
                            </select>
                        </div>

                        <div class="field-label" style="margin-bottom:6px;">{move || t("加密字段", "Encrypted Fields")}</div>
                        <For
                            each={move || rec_rows.get().into_iter().enumerate().collect::<Vec<_>>()}
                            key=|(idx, _)| *idx
                            children=move |(idx, _)| view! {
                                <div class="kv-row">
                                    <input
                                        type="text"
                                        placeholder="field_name"
                                        prop:value=move||rec_rows.with(|rows|rows.get(idx).map(|x|x.0.clone()).unwrap_or_default())
                                        on:input=move |ev| {
                                            let nv = event_target_value(&ev);
                                            set_rec_rows.update(|rows| if let Some(r) = rows.get_mut(idx) { r.0 = nv; });
                                        }
                                    />
                                    <input
                                        type="password"
                                        placeholder=move || t("敏感值（加密存储）", "Secret value")
                                        prop:value=move||rec_rows.with(|rows|rows.get(idx).map(|x|x.1.clone()).unwrap_or_default())
                                        on:input=move |ev| {
                                            let nv = event_target_value(&ev);
                                            set_rec_rows.update(|rows| if let Some(r) = rows.get_mut(idx) { r.1 = nv; });
                                        }
                                    />
                                    <button class="btn ghost xs" on:click=move |_| {
                                        set_rec_rows.update(|rows| if rows.len() > 1 && idx < rows.len() { rows.remove(idx); });
                                    }>"×"</button>
                                </div>
                            }
                        />
                        <div class="row-start" style="margin:8px 0 12px;">
                            <button class="btn secondary xs" on:click=move |_| {
                                set_rec_rows.update(|rows| rows.push((String::new(), String::new())));
                            }>
                                {icon_plus()}
                                <span>{move || t("添加字段", "Add Field")}</span>
                            </button>
                            <input
                                type="text"
                                style="flex:1;"
                                placeholder=move || t("备注（可选）", "Notes (optional)")
                                prop:value=move || rec_notes.get()
                                on:input=move |ev| set_rec_notes.set(event_target_value(&ev))
                            />
                        </div>

                        <div class="modal-footer">
                            <span class="subtle">{move || t("XChaCha20-Poly1305 独立加密落盘", "Encrypted with XChaCha20-Poly1305")}</span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_|close_record()>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" on:click=move |_| {
                                    let ed = editing_id.get();
                                    let version=edit_version.get();
                                    let id = rec_id.get();
                                    let kind = rec_kind.get();
                                    let label = rec_label.get();
                                    let policy = rec_policy.get();
                                    let scs: Vec<String> = rec_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                    let mut fields = BTreeMap::new();
                                    for (k, v) in rec_rows.get() {
                                        if ed.is_some() && !k.trim().is_empty() && v.is_empty(){
                                            set_toast.set(Some(t("请补全字段值，或用删除按钮移除该行","Enter a value or explicitly remove this field").into()));return;
                                        }
                                        if k.trim().is_empty() && !v.is_empty(){
                                            set_toast.set(Some(t("请补全字段名称","Enter a name for every value").into()));return;
                                        }
                                        if !k.trim().is_empty() && !v.is_empty() && fields.insert(k.trim().to_string(),v).is_some() {
                                            set_toast.set(Some(t("字段名重复，请修改后再保存","Use unique field names").into()));return;
                                        }
                                    }
                                    let notes = Some(rec_notes.get()).filter(|s| !s.trim().is_empty());
                                    let ok_msg = t("已加密保存至 L0 保险库", "Encrypted & saved").to_string();
                                    if scs.is_empty(){set_toast.set(Some(t("请先选择归属场景","Choose a scene").into()));return;}
                                    if id.trim().is_empty()||label.trim().is_empty()||(kind!="asset" && fields.is_empty() && notes.is_none()){
                                        set_toast.set(Some(t("请填写 ID、显示名称和至少一项资料","Enter ID, label and at least one field").into()));return;
                                    }
                                    let hint=from_hint.get();
                                    spawn_local(async move {
                                        let resp = if let Some(eid) = ed {
                                            Request::put(&format!("/api/vault/items/{eid}"))
                                                .json(&json!({"expected_updated_at":version,"kind": kind, "label": label, "scenes": scs, "policy": policy, "fields": fields, "notes": notes}))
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
                                        match ux::read_response(resp).await{
                                            Ok(_)=>{
                                                close_record();
                                                if let Some(candidate)=hint{
                                                    if let Err(e)=ux::post(&format!("/api/inbox/{candidate}/dismiss"),json!({})).await{
                                                        set_toast.set(Some(format!("{ok_msg} · {e}")));on_hub_changed.run(());return;
                                                    }
                                                }
                                                set_toast.set(Some(ok_msg));on_hub_changed.run(());
                                            }
                                            Err(e)=>set_toast.set(Some(e)),
                                        }
                                    });
                                }>{move || t("加密保存", "Encrypt & Save")}</button>
                            </div>
                        </div>
                    </div>
                </div>
            </Show>

            // =================================================================
            // MODAL: Upload Encrypted ID Photo / Binary Asset
            // =================================================================
            <Show when=move || show_asset_modal.get()>
                <div class="modal-backdrop" on:click=move |_|close_asset()>
                    <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>{move || t("加密上传证件照 / 文档", "Upload Encrypted ID / Document")}</h3>
                            <button class="btn ghost sm" on:click=move |_|close_asset()>"×"</button>
                        </div>
                        <div class="form-grid">
                            <div class="field-group">
                                <label class="field-label">{move || t("资产 ID", "Asset ID")}</label>
                                <input type="text" placeholder="cn-id-front" prop:value=move || asset_id.get() on:input=move |ev| set_asset_id.set(event_target_value(&ev)) />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("名称", "Label")}</label>
                                <input type="text" placeholder=move || t("身份证人像面", "ID Card Front") prop:value=move || asset_label.get() on:input=move |ev| set_asset_label.set(event_target_value(&ev)) />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("归属场景", "Scenes")}</label>
                                <input type="text" placeholder="life-admin" prop:value=move || asset_scenes.get() on:input=move |ev| set_asset_scenes.set(event_target_value(&ev)) />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("授权策略", "Policy")}</label>
                                <select prop:value=move || asset_policy.get() on:change=move |ev| set_asset_policy.set(event_target_value(&ev))>
                                    <option value="ask-each-time" selected=move||asset_policy.get()=="ask-each-time">{move || t("每次弹窗审批 (ask-each-time)", "ask-each-time")}</option>
                                    <option value="metadata-only" selected=move||asset_policy.get()=="metadata-only">{move || t("仅可见目录 (metadata-only)", "metadata-only")}</option>
                                    <option value="deny" selected=move||asset_policy.get()=="deny">{move || t("禁止读取 (deny)", "deny")}</option>
                                </select>
                            </div>
                        </div>
                        <div class="field-group">
                            <label class="field-label">{move || t("选择图片或 PDF，最大 16 MB", "Image or PDF, up to 16 MB")}</label>
                            <input type="file" accept="image/png,image/jpeg,image/webp,application/pdf" on:change=move |ev| {
                                set_asset_b64.set(String::new());
                                if let Some(input) = ev.target().and_then(|t| t.dyn_into::<HtmlInputElement>().ok()) {
                                    if let Some(files) = input.files() {
                                        if let Some(file) = files.get(0) {
                                            if file.size()>16.*1024.*1024. {
                                                input.set_value("");set_toast.set(Some(t("文件不能超过 16 MB","File must be 16 MB or smaller").into()));return;
                                            }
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
                        <div class="modal-footer">
                            <span class="subtle">{move || t("上传后仅以密文存储，绝不明文留盘", "Stored strictly encrypted at rest")}</span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_|close_asset()>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" on:click=move |_| {
                                    let id = asset_id.get();
                                    let label = asset_label.get();
                                    let policy = asset_policy.get();
                                    let scs: Vec<String> = asset_scenes.get().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                                    let fname = asset_filename.get();
                                    let b64 = asset_b64.get();
                                    if id.trim().is_empty() || b64.is_empty() {
                                        set_toast.set(Some(t("请选择文件并输入小写 ID", "Select a file and enter a lowercase ID").into()));
                                        return;
                                    }
                                    let ok_msg = t("证件文件已加密入库", "Document encrypted & stored").to_string();

                                    spawn_local(async move {
                                        let resp = Request::post("/api/vault/assets")
                                            .json(&json!({"id": id, "label": label, "scenes": scs, "policy": policy, "filename": fname, "content_base64": b64}))
                                            .unwrap()
                                            .send()
                                            .await;
                                        match ux::read_response(resp).await{
                                            Ok(_)=>{close_asset();set_toast.set(Some(ok_msg));on_hub_changed.run(());}
                                            Err(e)=>set_toast.set(Some(e)),
                                        }
                                    });
                                }>{move || t("加密入库", "Encrypt & Store")}</button>
                            </div>
                        </div>
                    </div>
                </div>
            </Show>

            // =================================================================
            // MODAL: Secret Reveal + 1-Click Copy + In-Memory Preview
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
                            <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                                <div class="modal-header">
                                    <div class="row-start">
                                        <span class="pill warn">{dto.meta.kind}</span>
                                        <h3 style="margin:0;">{dto.meta.label}</h3>
                                        <span class="subtle mono">{dto.meta.id}</span>
                                    </div>
                                    <button class="btn ghost sm" on:click=move |_| set_vault_reveal_modal.set(None)>"×"</button>
                                </div>

                                {has_fields.then(|| view! {
                                    <div class="card card-flush" style="margin-bottom:12px;">
                                        {fields_vec.clone().into_iter().map(|(k, v)| {
                                            let k_toggle = k.clone();
                                            let k_check = k.clone();
                                            let k_copy = k.clone();
                                        let k_state=k.clone();
                                            let v_show = v.clone();
                                            let v_copy = v.clone();
                                            view! {
                                                <div class="list-row" style="padding:11px 14px;">
                                                    <div>
                                                        <div class="subtle mono">{k.clone()}</div>
                                                        <div class="mono" style="margin-top:2px; font-size:13px;">
                                                            {move || if revealed_keys.get().contains(&k_check) {
                                                                v_show.clone()
                                                            } else {
                                                                "••••••••••••".to_string()
                                                            }}
                                                        </div>
                                                    </div>
                                                    <div class="list-row-actions">
                                                        <button class="btn secondary xs" on:click=move |_| {
                                                            let val = v_copy.clone();
                                                            let key_lbl = k_copy.clone();
                                                            let is_zh = lang.get() == Lang::Zh;
                                                            if let Some(win) = web_sys::window() {
                                                                let promise=win.navigator().clipboard().write_text(&val);
                                                                spawn_local(async move{
                                                                    let ok=wasm_bindgen_futures::JsFuture::from(promise).await.is_ok();
                                                                    let msg=match (is_zh,ok){
                                                                        (true,true)=>format!("已复制 {key_lbl}"),
                                                                        (false,true)=>format!("Copied {key_lbl}"),
                                                                        (true,false)=>"剪贴板不可用，请手动复制".into(),
                                                                        _=>"Clipboard unavailable. Copy manually.".into()
                                                                    };
                                                                    set_toast.set(Some(msg));
                                                                });
                                                            }
                                                        }>{move || t("复制", "Copy")}</button>
                                                        <button class="btn ghost xs" on:click=move |_| {
                                                            let key = k_toggle.clone();
                                                            set_revealed_keys.update(|list| {
                                                                if let Some(p) = list.iter().position(|x| x == &key) {
                                                                    list.remove(p);
                                                                } else {
                                                                    list.push(key);
                                                                }
                                                            });
                                                        }>{move ||if revealed_keys.get().contains(&k_state){t("隐藏","Hide")}else{ t("显示", "Reveal")}}</button>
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
                                        <div style="border-top:1px solid var(--border-subtle); padding-top:12px;">
                                            <div class="subtle">
                                                {move || t("内存直出解密预览（no-store，不明文写盘）", "In-memory decrypted preview (no-store, zero disk writes)")}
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
