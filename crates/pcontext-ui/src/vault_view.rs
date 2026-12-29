use std::collections::{BTreeMap, HashMap};

use base64::{engine::general_purpose::STANDARD, Engine};
use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;

use crate::api::*;
use crate::i18n::Lang;
use crate::icons::*;
use crate::ux;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultSubTab {
    Items,
    Audit,
}

fn kind_label(kind: &str, lang: Lang) -> &'static str {
    match kind {
        "account" => lang.t("账号密码", "Password"),
        "asset" => lang.t("图片资料", "Images & PDFs"),
        "preference" => lang.t("生活偏好", "Personal preference"),
        "identity" => lang.t("个人资料", "Personal record"),
        _ => lang.t("自定义", "Custom"),
    }
}
fn field_label(key: &str, lang: Lang) -> &str {
    match key {
        "username" => lang.t("用户名", "Username"),
        "password" => lang.t("密码", "Password"),
        "preference" => lang.t("偏好内容", "Preference"),
        "api_key" => lang.t("API 密钥", "API key"),
        _ => key,
    }
}
fn template(kind: &str) -> Vec<(String, String)> {
    let keys: &[&str] = match kind {
        "account" => &["username", "password"],
        "asset" => &[],
        "preference" => &["preference"],
        _ => &["api_key"],
    };
    keys.iter()
        .map(|k| (k.to_string(), String::new()))
        .collect()
}

// Show the already compiled, per-scene limits rather than the tool's requested policy.
pub(crate) fn tool_visibility(
    policy: &str,
    scenes: &[String],
    bindings: &HashMap<String, TokenBudgetDto>,
    lang: Lang,
) -> String {
    let mut readers = Vec::new();
    for (tool, binding) in bindings {
        let access = scenes
            .iter()
            .filter_map(|id| binding.vault_scope.get(id))
            .map(|s| match (policy, s.as_str()) {
                ("ask-each-time", "ask-each-time") => 2,
                ("metadata-only" | "ask-each-time", "metadata-only" | "ask-each-time") => 1,
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        if access > 0 {
            let limit = if access == 2 {
                lang.t("逐次申请", "Ask each time")
            } else {
                lang.t("仅目录", "Directory only")
            };
            readers.push(format!("{tool} · {limit}"));
        }
    }
    readers.sort();
    if readers.is_empty() {
        lang.t("当前没有工具可见", "Hidden from all tools")
            .to_owned()
    } else {
        readers.join("  /  ")
    }
}

#[component]
pub fn VaultView(
    lang: ReadSignal<Lang>,
    subtab: ReadSignal<VaultSubTab>,
    set_subtab: WriteSignal<VaultSubTab>,
    vault_initialized: ReadSignal<bool>,
    vault_unlocked: ReadSignal<bool>,
    auto_lock_minutes: ReadSignal<u64>,
    scenes: ReadSignal<Vec<SceneDto>>,
    vault_items: ReadSignal<Vec<VaultItemMetaDto>>,
    binding_budgets: ReadSignal<HashMap<String, TokenBudgetDto>>,
    audit_events: ReadSignal<Vec<AuditEventDto>>,
    unlock_mode: ReadSignal<String>,
    prefill_hint: ReadSignal<Option<(String, String)>>,
    set_prefill_hint: WriteSignal<Option<(String, String)>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    let (from_hint, set_from_hint) = signal(Option::<String>::None);

    // One editor for all encrypted items.
    let (show_record_modal, set_show_record_modal) = signal(false);
    let selected_file = RwSignal::new_local(None::<web_sys::File>);
    let saving = RwSignal::new(false);
    let draft_fields = RwSignal::new(BTreeMap::<String, Vec<(String, String)>>::new());

    let (edit_version, set_edit_version) = signal(Option::<String>::None);
    let (editing_id, set_editing_id) = signal(Option::<String>::None);
    let (rec_id, set_rec_id) = signal(String::new());
    let (rec_kind, set_rec_kind) = signal("account".to_string());
    let (rec_label, set_rec_label) = signal(String::new());
    let (rec_scenes, set_rec_scenes) = signal(Vec::<String>::new());
    let (rec_policy, set_rec_policy) = signal("ask-each-time".to_string());
    let (rec_notes, set_rec_notes) = signal(String::new());
    let (rec_rows, set_rec_rows) = signal(template("account"));
    let choose_kind = move |kind: &'static str| {
        if rec_kind.get_untracked() == kind {
            return;
        }
        draft_fields.update(|drafts| {
            drafts.insert(rec_kind.get_untracked(), rec_rows.get_untracked());
        });
        set_rec_kind.set(kind.to_owned());
        set_rec_rows.set(
            draft_fields
                .with_untracked(|m| m.get(kind).cloned())
                .unwrap_or_else(|| template(kind)),
        );
    };
    let clear_draft = move || {
        selected_file.set(None);
        draft_fields.set(BTreeMap::new());
        set_editing_id.set(None);
        set_rec_label.set(String::new());
        set_rec_id.set(String::new());
        set_rec_rows.set(Vec::new());
        set_rec_notes.set(String::new());
    };

    // Reveal modal + 2-step delete confirmation
    let (vault_reveal_modal, set_vault_reveal_modal) = signal(Option::<VaultRevealDto>::None);
    let (revealed_keys, set_revealed_keys) = signal(Vec::<String>::new());
    let (confirm_del_id, set_confirm_del_id) = signal(Option::<String>::None);

    let open_new_record_modal = move || {
        set_edit_version.set(None);
        set_from_hint.set(None);
        clear_draft();
        set_rec_kind.set("account".into());
        set_rec_scenes.set(
            scenes
                .get_untracked()
                .iter()
                .filter(|s| s.id == "life-admin")
                .map(|s| s.id.clone())
                .collect(),
        );
        set_rec_policy.set("deny".into());
        set_rec_rows.set(template("account"));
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
            clear_draft();
            set_vault_reveal_modal.set(None);
            set_revealed_keys.set(vec![]);
            set_rec_rows.set(vec![]);
            set_rec_notes.set(String::new());
        }
    });
    let close_record = move || {
        if saving.get_untracked() {
            return;
        }
        set_show_record_modal.set(false);
        set_from_hint.set(None);
        clear_draft();
    };
    view! {
        <div>
            <div class="page-header vault-header">
                <div>
                    <h2 class="page-title">{move || t("个人保险库","Personal vault")}</h2>
                    <div class="page-desc">
                        {move || t(
                            "工具只看到获准的资产目录和使用方法。具体字段和图片由你逐次批准。",
                            "Tools see a scoped directory and how to ask. Approve each release of fields or images."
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
                        <button class="btn sm" on:click=move |_| open_new_record_modal()>
                            {icon_plus()}
                            <span>{move || t("添加资料", "Add item")}</span>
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
                        <span>{move || t("保险库资料", "Vault items")}</span>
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
                                t("保险库已锁定", "Vault is locked")
                            } else {
                                t("开启个人保险库", "Set up your vault")
                            }}
                        </h3>
                        <p class="muted" style="margin:0;">
                            {move || if vault_initialized.get() {
                                t("解锁后管理密码、图片和生活偏好，逐次处理工具的读取申请。", "Unlock to manage passwords, images and preferences, or review access requests.")
                            } else {
                                t("选择系统钥匙串（推荐，免记口令）或设置主口令完成初始化。", "Use OS Keychain (recommended) or a master passphrase to initialize.")
                            }}
                        </p>

                        <div class="vault-features">
                            <div class="vault-feat">
                                <strong>{move || t("独立强加密", "XChaCha20")}</strong>
                                {move || t("字段和图片在本机加密", "Per-item AEAD encryption at rest")}
                            </div>
                            <div class="vault-feat">
                                <strong>{move || t("提示词可见目录", "Asset directory")}</strong>
                                {move || t("只显示授权类别、数量与用法", "Permitted categories, counts and usage only")}
                            </div>
                            <div class="vault-feat">
                                <strong>{move || t("按次审批", "Approve each request")}</strong>
                                {move || t("临时文件到期后自动清理", "Temporary files expire automatically")}
                            </div>
                        </div>

                        <Show when=move||prefill_hint.get().is_some()>
                            <p class="hint-copy">{move||t("原提示会留在收件箱，直至你保存记录。","The reminder stays in your inbox until you save a record.")}</p>
                        </Show>
                        <VaultUnlock lang=lang vault_initialized=vault_initialized unlock_mode=unlock_mode set_toast=set_toast on_hub_changed=on_hub_changed/>
                    </div>
                </Show>

                // Unlocked Clean Catalog List (No Giant Forms Blocking View!)
                <Show when=move || vault_unlocked.get()>
                    <VaultDirectory lang=lang budgets=binding_budgets/>
                    <div class="card card-flush">
                        <div class="card-header">
                            <h3>{move || t("我的加密资料", "My encrypted items")}</h3>
                            <span class="subtle">{move || t("点击「查看」在内存解密并支持一键复制", "Click Reveal to decrypt in-memory")}</span>
                        </div>

                        <Show when=move || vault_items.get().is_empty()>
                            <div class="empty-state">
                                <div class="empty-icon">{icon_shield()}</div>
                                <div class="empty-title">{move || t("还没添加密码、图片或偏好", "No passwords, images or preferences yet")}</div>
                                <div class="empty-sub">
                                    {move || t(
                                        "新资料默认仅自己可见。生活经历和随附的照片可在「个人记忆」中查看。",
                                        "New items are private by default. Find experiences and their photos under Personal memories."
                                    )}
                                </div>
                            </div>
                        </Show>

                        <For
                            each=move || vault_items.get()
                            key=|v| format!("{}:{}", v.id, v.updated_at)
                            children=move |v| {
                                let item_policy = v.policy.clone();
                                let item_scenes = v.scenes.clone();
                                let vid_open = v.id.clone();
                                let vid_edit = v.id.clone();
                                let vid_del = v.id.clone();
                                let vid_chk = v.id.clone();
                                let vid_set = v.id.clone();
                                view! {
                                    <div class="list-row">
                                        <div class="list-row-body">
                                            <div class="row-start" style="gap:6px; margin-bottom:4px;">
                                                <span class="pill accent">{kind_label(&v.kind,lang.get())}</span>
                                                <strong style="font-size:13.5px;">{v.label}</strong>
                                                <span class="pill">{if v.policy=="deny"{t("仅自己可见","Only me")}else{super::vault_policy_badge(&v.policy,lang.get())}}</span>
                                            </div>
                                            <div class="vault-readers">{move||binding_budgets.with(|b|tool_visibility(&item_policy,&item_scenes,b,lang.get()))}</div>
                                            <div class="subtle mono">
                                                {crate::scenes::display_names(&v.scenes)}
                                                {(!v.field_names.is_empty()).then(|| format!(" · {} {}", t("字段","Fields"),v.field_names.iter().map(|k|field_label(k,lang.get())).collect::<Vec<_>>().join(", ")))}
                                                {if v.has_blob {
                                                    format!(" · {} ({} B)", v.blob_filename.unwrap_or_default(), v.blob_size.unwrap_or(0))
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
                                                            set_rec_scenes.set(dto.meta.scenes);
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
                    <div class="modal-panel vault-editor" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>
                                {move || if let Some(eid) = editing_id.get() {
                                    format!("{} · {eid}", t("编辑加密记录", "Edit Vault Record"))
                                } else {
                                    t("添加资料", "Add item").to_string()
                                }}
                            </h3>
                            <button class="btn ghost sm" on:click=move |_|close_record()>"×"</button>
                        </div>

                        <Show when=move||from_hint.get().is_some()>
                            <p class="subtle">{move||t("会话中的敏感值已过滤，请重新填写。保存后才会关闭提醒。","The original value was filtered. Enter it here to save and resolve the reminder.")}</p>
                        </Show>
                        <div class="vault-form">
                            <Show when=move || editing_id.get().is_none() fallback=move||view!{
                                <span class="pill accent">{move||kind_label(&rec_kind.get(),lang.get())}</span>
                            }>
                                <div class="vault-choices">
                                    {["account","asset","preference","secret"].into_iter().map(|kind|view!{
                                        <button type="button" class="vault-choice" class:selected=move||rec_kind.get()==kind
                                            aria-pressed=move||rec_kind.get()==kind disabled=move||saving.get()
                                            on:click=move |_|choose_kind(kind)>{move||kind_label(kind,lang.get())}</button>
                                    }).collect_view()}
                                </div>
                            </Show>
                            <div class="field-group">
                                <label for="vault-label" class="field-label">{move||t("资料名称","Label")}</label>
                                <input id="vault-label" type="text" placeholder=move||match rec_kind.get().as_str() {
                                        "account"=>t("例如，常用邮箱","e.g. Personal email"),
                                        "asset"=>t("例如，旅行资料","e.g. Travel documents"),
                                        "preference"=>t("例如，出行习惯","e.g. Travel preferences"),
                                        _=>t("取一个容易识别的名字","Choose a recognizable name")
                                    }
                                    prop:value=move||rec_label.get() on:input=move|ev|set_rec_label.set(event_target_value(&ev))/>
                                <span class="subtle">{move||t("名称和场景以明文保存，请勿填写敏感内容。","Names and scenes are plaintext. Keep private details out of them.")}</span>
                            </div>
                            <Show when=move||rec_kind.get()=="asset" && editing_id.get().is_none()>
                                <div class="field-group vault-file">
                                    <label class="field-label" for="vault-upload">{move||t("选择图片或 PDF，最大 16 MB","Choose an image or PDF, up to 16 MB")}</label>
                                    <div class="file-picker">
                                    <span class="btn secondary sm">{move||t("选择文件","Choose file")}</span>
                                    <input id="vault-upload" type="file" accept="image/png,image/jpeg,image/webp,application/pdf" on:change=move|ev|{
                                        let input=event_target::<HtmlInputElement>(&ev);
                                        selected_file.set(None);
                                        if let Some(file)=input.files().and_then(|files|files.get(0)){
                                            if file.size()==0.0 || file.size()>16.*1024.*1024. || !matches!(file.type_().as_str(),"image/png"|"image/jpeg"|"image/webp"|"application/pdf"){
                                                input.set_value("");
                                                set_toast.set(Some(t("请选择 16 MB 内的 PNG、JPEG、WebP 或 PDF","Choose a PNG, JPEG, WebP or PDF up to 16 MB").into()));return;
                                            }
                                            selected_file.set(Some(file));
                                        }
                                    }/>
                                    <span class="subtle">{move||selected_file.get().map(|f|format!("{} · {} KB",f.name(),(f.size()/1024.0).ceil())).unwrap_or_else(||"PNG · JPEG · WebP · PDF".into())}</span>
                                    </div>
                                </div>
                            </Show>
                            <Show when=move||editing_id.get().is_none() && rec_kind.get()=="account">
                                <div class="form-grid vault-password-fields">
                                    <div class="field-group"><label class="field-label" for="vault-account">{move||t("账号（可选）","Username (optional)")}</label>
                                        <input id="vault-account" autocomplete="off" prop:value=move||rec_rows.with(|rows|rows.first().map(|r|r.1.clone()).unwrap_or_default())
                                            on:input=move|ev|set_rec_rows.update(|rows|if let Some(row)=rows.first_mut(){row.1=event_target_value(&ev)})/>
                                    </div>
                                    <div class="field-group"><label class="field-label" for="vault-password">{move||t("密码","Password")}</label>
                                        <input type="password" id="vault-password" autocomplete="new-password" prop:value=move||rec_rows.with(|rows|rows.get(1).map(|r|r.1.clone()).unwrap_or_default())
                                            on:input=move|ev|set_rec_rows.update(|rows|if let Some(row)=rows.get_mut(1){row.1=event_target_value(&ev)})/>
                                    </div>
                                </div>
                            </Show>
                            <Show when=move||editing_id.get().is_none() && rec_kind.get()=="preference">
                                <div class="field-group">
                                    <label class="field-label" for="vault-preference">{move||t("私人偏好或习惯","Private preference or habit")}</label>
                                    <textarea id="vault-preference" rows="3" placeholder=move||t("例如，长途出行尽量坐直达列车。","For example, book direct trains when possible.")
                                        prop:value=move||rec_rows.with(|rows|rows.first().map(|r|r.1.clone()).unwrap_or_default())
                                        on:input=move|ev|set_rec_rows.update(|rows|if let Some(row)=rows.first_mut(){row.1=event_target_value(&ev)})></textarea>
                                    <span class="subtle">{move||t("偏好作为加密字段保存，不进入普通记忆或常驻指令。","Stored as an encrypted field, separate from memories and agent instructions.")}</span>
                                </div>
                            </Show>
                            <Show when=move||editing_id.get().is_some() || rec_kind.get()=="secret">
                                <div class="field-group"><label class="field-label">{move||t("加密字段","Encrypted fields")}</label>
                                <For each={move||rec_rows.get().into_iter().enumerate().collect::<Vec<_>>()} key=|(idx,_)|*idx children=move|(idx,_)|view!{
                                    <div class="kv-row">
                                        <input type="text" placeholder="field_name" aria-label=move||t("字段名","Field name")
                                            prop:value=move||rec_rows.with(|rows|rows.get(idx).map(|r|r.0.clone()).unwrap_or_default())
                                            on:input=move|ev| set_rec_rows.update(|rows| if let Some(row)=rows.get_mut(idx){row.0=event_target_value(&ev)})/>
                                        <input type="password" autocomplete="new-password" placeholder=move||t("字段值","Field value")
                                            prop:value=move||rec_rows.with(|rows|rows.get(idx).map(|r|r.1.clone()).unwrap_or_default())
                                            on:input=move|ev|set_rec_rows.update(|rows|if let Some(row)=rows.get_mut(idx){row.1=event_target_value(&ev)})/>
                                        <button class="btn ghost xs" aria-label=move||t("移除字段","Remove field") on:click=move |_|set_rec_rows.update(|rows|if idx<rows.len(){rows.remove(idx);})>"×"</button>
                                    </div>
                                }/>
                                <div><button class="btn secondary xs" on:click=move |_|set_rec_rows.update(|rows|rows.push((String::new(),String::new())))>{icon_plus()}{move||t("添加字段","Add field")}</button></div>
                                </div>
                            </Show>
                            <div class="field-group">
                                <label class="field-label" for="vault-policy">{move||t("允许 AI 工具如何使用","Agent access")}</label>
                                <select id="vault-policy" prop:value=move||rec_policy.get() on:change=move|ev|set_rec_policy.set(event_target_value(&ev))>
                                    <option value="deny" selected=move||rec_policy.get()=="deny">{move||t("仅自己可见","Only me")}</option>
                                    <option value="metadata-only" selected=move||rec_policy.get()=="metadata-only">{move||t("仅可查看目录","Catalog only")}</option>
                                    <option value="ask-each-time" selected=move||rec_policy.get()=="ask-each-time">{move||t("每次读取都需我批准","Ask me before each request")}</option>
                                </select>
                            </div>
                            <div class="field-group">
                                <div class="scene-field-head"><span class="field-label">{move||t("所属场景与权限上限","Scenes and access limits")}</span><crate::scenes::NewScene/></div>
                                <div class="vault-scene-picker">
                                    <For each=move||scenes.get() key=SceneDto::key children=move|s|{
                                        let id=s.id.clone();
                                        let selected=Signal::derive(move||rec_scenes.with(|v|v.contains(&id)));
                                        let click=s.id.clone();
                                        let display=s.display(lang);
                                        view!{
                                            <button class="chip" class:selected=move||selected.get() aria-pressed=move||selected.get() on:click=move |_|set_rec_scenes.update(|v|{
                                                if v.contains(&click){v.retain(|key|key!=&click)}else{v.push(click.clone())}
                                            })>{display}" · "{move||super::vault_policy_badge(&s.defaults.vault_access,lang.get())}</button>
                                        }
                                    }/>
                                </div>
                                <span class="subtle">{move||t("工具须直接挂载所选场景。工具、场景和资料取最严格的权限。","Access requires a direct mount. Tool, scene and item limits all apply.")}</span>
                            </div>
                            <details class="vault-other" open=move||editing_id.get().is_some()&&!rec_notes.get_untracked().is_empty()>
                                <summary>{move||t("备注与标识","Notes and ID")}</summary>
                                <div class="form-grid">
                                    <div class="field-group"><label class="field-label" for="vault-notes">{move||t("加密备注（可选）","Encrypted notes (optional)")}</label>
                                    <input id="vault-notes" prop:value=move||rec_notes.get() on:input=move|ev|set_rec_notes.set(event_target_value(&ev))/></div>
                                    <div class="field-group"><label class="field-label" for="vault-id">{move||t("条目 ID","Item ID")}</label>
                                    <input id="vault-id" placeholder=move||t("留空自动生成","Generated if empty") prop:disabled=move||editing_id.get().is_some()
                                        prop:value=move||rec_id.get() on:input=move|ev|set_rec_id.set(event_target_value(&ev))/></div>
                                </div>
                            </details>
                        </div>
                        <div class="modal-footer">
                            <span class="subtle">{move||t("名称、字段名和场景属于明文目录。","Labels, field names and scenes are plaintext metadata.")}</span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_|close_record()>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" disabled=move||saving.get() on:click=move |_| {
                                    let ed = editing_id.get();
                                    let version=edit_version.get();
                                    let id = rec_id.get();
                                    let kind = rec_kind.get();
                                    let label = rec_label.get();
                                    let policy = rec_policy.get();
                                    let scs=rec_scenes.get();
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
                                    let ok_msg = t("已加密保存至个人保险库", "Encrypted & saved").to_string();
                                    if scs.is_empty(){set_toast.set(Some(t("请先选择归属场景","Choose a scene").into()));return;}
                                    if label.trim().is_empty()||(kind!="asset" && fields.is_empty() && notes.is_none()){
                                        set_toast.set(Some(t("请填写资料名称和内容","Enter a label and the contents").into()));return;
                                    }
                                    if ed.is_none() && ((kind=="account" && !fields.contains_key("password"))||(kind=="preference" && !fields.contains_key("preference"))){
                                        set_toast.set(Some(t("请填写密码或偏好内容","Enter the password or preference").into()));return;
                                    }
                                    let file=selected_file.get();
                                    if ed.is_none()&&kind=="asset"&&file.is_none(){
                                        set_toast.set(Some(t("请先选择文件","Select a file first").into()));return;
                                    }
                                    let hint=from_hint.get();
                                    saving.set(true);
                                    spawn_local(async move {
                                        let resp = if let Some(eid) = ed {
                                            Request::put(&format!("/api/vault/items/{eid}"))
                                                .json(&json!({"expected_updated_at":version,"kind": kind, "label": label, "scenes": scs, "policy": policy, "fields": fields, "notes": notes}))
                                                .unwrap()
                                                .send()
                                                .await
                                        } else if let Some(file)=file.filter(|_|kind=="asset"){
                                            let Ok(buffer)=wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await else {
                                                saving.try_set(false);set_toast.set(Some(t("无法读取文件","Cannot read file").into()));return;
                                            };
                                            if !vault_unlocked.try_get_untracked().unwrap_or(false){saving.try_set(false);return;}
                                            let content=STANDARD.encode(js_sys::Uint8Array::new(&buffer).to_vec());
                                            let name=match file.type_().as_str(){"image/png"=>"image.png","image/jpeg"=>"image.jpg","image/webp"=>"image.webp",_=>"document.pdf"};
                                            Request::post("/api/vault/assets").json(&json!({"id":id,"label":label,"scenes":scs,"policy":policy,"filename":name,"content_base64":content,"fields":fields,"notes":notes})).unwrap().send().await
                                        } else {
                                            Request::post("/api/vault/items")
                                                .json(&json!({"id": id, "kind": kind, "label": label, "scenes": scs, "policy": policy, "fields": fields, "notes": notes}))
                                                .unwrap()
                                                .send()
                                                .await
                                        };
                                        let result=ux::read_response(resp).await;
                                        // Keep the modal in its saving state until a pending hint has
                                        // also been dismissed. A fast SSE refresh can already show the
                                        // stored item while the inbox is still being updated.
                                        let dismissed=match (result.is_ok(),hint) {
                                            (true,Some(candidate))=>ux::post(&format!("/api/inbox/{candidate}/dismiss"),json!({})).await.err(),
                                            _=>None
                                        };
                                        if saving.try_set(false).is_some(){return;}
                                        match result{
                                            Ok(_)=>{
                                                close_record();
                                                set_toast.set(Some(match dismissed{
                                                    Some(e)=>format!("{ok_msg} · {e}"),None=>ok_msg
                                                }));
                                                on_hub_changed.run(());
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
                                        <span class="pill accent">{kind_label(&dto.meta.kind,lang.get())}</span>
                                        <h3 style="margin:0;" title=dto.meta.id>{dto.meta.label}</h3>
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
                                                        <div class="subtle">{field_label(&k,lang.get()).to_owned()}</div>
                                                        <div class="mono" style="margin-top:5px;font-size:14px;line-height:1.65;white-space:pre-wrap;overflow-wrap:anywhere;">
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
                                    <div class="muted" style="margin-bottom:10px;">{t("备注","Notes")}" · " {n}</div>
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

#[component]
pub fn VaultUnlock(
    lang: ReadSignal<Lang>,
    vault_initialized: ReadSignal<bool>,
    unlock_mode: ReadSignal<String>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let (vault_pass, set_vault_pass) = signal(String::new());
    let (confirm_pass, set_confirm_pass) = signal(String::new());
    let (unlocking, set_unlocking) = signal(false);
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
            set_unlocking.try_set(false);
            match result {
                Ok(_) => {
                    set_vault_pass.try_set(String::new());
                    set_confirm_pass.try_set(String::new());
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

    view! {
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

    }
}

#[component]
pub(crate) fn VaultDirectory(
    lang: ReadSignal<Lang>,
    budgets: ReadSignal<HashMap<String, TokenBudgetDto>>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let selected = RwSignal::new(String::new());
    let options = move || {
        let mut tools = budgets.with(|map| {
            map.iter()
                .map(|(id, b)| (id.clone(), b.vault_policy == "deny"))
                .collect::<Vec<_>>()
        });
        tools.sort_by_key(|(id, denied)| (*denied, id.clone()));
        tools
    };
    let current = move || {
        let selected = selected.get();
        let tools = options();
        if tools.iter().any(|(id, _)| id == &selected) {
            selected
        } else {
            tools.first().map(|(id, _)| id.clone()).unwrap_or_default()
        }
    };
    view! {
        <div class="card pc-asset-directory">
            <div class="row">
                <div class="row-start">{icon_shield()}<strong>{move||t("工具能看到什么","What a tool can see")}</strong></div>
                <Show when=move||!options().is_empty()>
                    <select aria-label=move||t("按工具预览目录","Preview directory by tool") id="vault-directory-tool"
                        prop:value=current on:change=move|ev|selected.set(event_target_value(&ev))>
                        {move||options().into_iter().map(|(id,_)|{
                            let value=id.clone();
                            view!{<option value=value.clone() selected=move||current()==value>{id}</option>}
                        }).collect_view()}
                    </select>
                </Show>
            </div>
            {move||{
                let b=budgets.with(|m|m.get(&current()).cloned()).unwrap_or_default();
                let denied=b.vault_policy=="deny"||current().is_empty();
                let ask=b.vault_policy=="ask-each-time";
                let description=if denied{
                    t("该工具看不到任何条目或数量。要开放目录，请在「工具与挂载」配置保险库和场景权限。","No items or counts are visible. To share a directory, configure vault access and scenes in Workspace.")
                }else if b.private_assets.unavailable{
                    t("目录暂时不可用，请稍后刷新。","The directory is unavailable. Refresh and try again.")
                }else if b.private_assets.categories.is_empty(){
                    t("当前场景没有已授权资料。仅自己可见的条目不计入目录。","No shared assets in these scenes. Private items are excluded.")
                }else{
                    t("常驻指令只列授权类别、数量和调用方法。资料名称、字段值、经历原文和照片不会写入提示词。","Instructions include these categories, counts and usage. Labels, quotes, values and photos stay out of the prompt.")
                };
                view!{
                    <p>{description}</p>
                    <div class="pc-asset-counts">{b.private_assets.categories.into_iter().map(|c|{
                        let name=match c.kind.as_str() {
                            "memories"=>t("个人记忆","Memories"),"images"=>t("图片","Images"),
                            "accounts"=>t("账号密码","Accounts"),"preferences"=>t("生活偏好","Preferences"),
                            "identity"=>t("个人资料","Personal details"),"files"=>t("文件","Files"),_=>t("自定义","Custom")
                        };
                        let label=if c.requestable>0 {format!("{} {}",c.requestable,t("项可申请","by request"))}else{t("仅目录","Directory only").to_owned()};
                        view!{<span><strong>{name}" × "{c.total}</strong><small>{label}</small></span>}
                    }).collect_view()}</div>
                    {(!denied).then(||view!{
                        <details><summary>{t("查看工具调用方式","How tools use it")}</summary>
                            <p><code>"pcontext_scenes"</code>{t(" 查看最新目录，"," refreshes counts. ")}<code>"pcontext_vault_list"</code>{t(" 可查授权资料的名称和字段名。"," lists permitted labels and field names.")}</p>
                            {ask.then(||view!{<p><code>"pcontext_vault_request"</code>{t(" 申请指定字段或临时文件。"," requests fields or a temporary file. ")}<code>"pcontext_moments_request"</code>{t(" 申请回忆，由你逐条勾选。"," asks you to choose memories to share.")}</p>})}
                        </details>
                    })}
                    {(!b.asset_instructions.is_empty()).then(||view!{
                        <details class="pc-prompt-preview">
                            <summary>{t("预览工具收到的指令","Preview tool instructions")}</summary>
                            {(!b.short_asset_instructions.is_empty()).then(||view!{
                                <p>{t("同步后的短指令","Short form in the synced file")}</p>
                                <pre>{b.short_asset_instructions.trim().to_string()}</pre>
                            })}
                            <p>{if b.asset_in_file{
                                t("以下片段用于同步后的工具指令和 MCP 初始化。","Used in synced instructions and MCP initialization.")
                            }else{
                                t("MCP 初始化时会提供以下完整说明。","MCP initialization supplies the full instructions below.")
                            }}</p>
                            <pre>{b.asset_instructions.trim().to_string()}</pre>
                        </details>
                    })}
                    {b.out_of_sync.then(||view!{<p class="pc-dir-stale">{t("这是最新权限下的目录。请到「工具与挂载」同步更新旧指令文件。","These are current permissions. Sync in Workspace to refresh stale instruction files.")}</p>})}
                }
            }}
        </div>
    }
}
