use crate::{backup_view::BackupView, i18n::Lang, ux};
use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlInputElement;

async fn inspect(file: web_sys::File, pass: &str) -> Result<Value, String> {
    let bad = |_| "无法读取所选文件 / Cannot open the selected file".to_owned();
    let form = web_sys::FormData::new().map_err(bad)?;
    form.append_with_str("passphrase", pass).map_err(bad)?;
    form.append_with_blob_and_filename("file", &file, &file.name())
        .map_err(bad)?;
    let request = Request::post("/api/backup/inspect")
        .body(form)
        .map_err(|e| e.to_string())?;
    ux::read_response(request.send().await).await
}

#[component]
pub fn TransferView(
    lang: ReadSignal<Lang>,
    initialized: ReadSignal<bool>,
    unlocked: ReadSignal<bool>,
    incoming: RwSignal<bool>,
    on_vault: Callback<()>,
    on_finish: Callback<()>,
    on_home: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let pass = RwSignal::new(String::new());
    let repeat = RwSignal::new(String::new());
    let selected = RwSignal::new_local(None::<web_sys::File>);
    let include = RwSignal::new(true);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let outcome = RwSignal::new(None::<Value>);
    let review =
        move || outcome.with(|data| data.as_ref().is_some_and(|v| v["transfer_id"].is_string()));
    let done = move || outcome.with(|data| data.as_ref().is_some_and(|v| v["path"].is_string()));
    let can_activate =
        move || outcome.with(|data| data.as_ref().is_some_and(|v| v["can_activate"] == true));
    let reset = move |mode| {
        pass.set(String::new());
        repeat.set(String::new());
        include.set(true);
        selected.set(None);
        error.set(String::new());
        outcome.set(None);
        incoming.set(mode);
    };
    let run = move || {
        if busy.get_untracked() {
            return;
        }
        let password = pass.get_untracked();
        let receive = incoming.get_untracked();
        let previous = outcome.get_untracked();
        let send_vault = include.get_untracked() && initialized.get_untracked();
        if !receive && send_vault && !unlocked.get_untracked() {
            error.set(
                t(
                    "请先解锁保险库，或取消包含保险库。",
                    "Unlock the vault first or exclude it.",
                )
                .into(),
            );
            return;
        }
        if password.chars().count() < 8
            || password.trim().is_empty()
            || password.len() > 4096
            || (!receive && repeat.get_untracked() != password)
        {
            error.set(
                t(
                    "口令至少 8 个字符，生成时两次输入需一致。",
                    "Use at least eight characters and match both entries when exporting.",
                )
                .into(),
            );
            return;
        }
        let file = selected.get_untracked();
        if receive && file.is_none() {
            error.set(t("请选择 .pctx.enc 换机包", "Choose a .pctx.enc archive").into());
            return;
        }
        busy.set(true);
        error.set(String::new());
        spawn_local(async move {
            let response = if let Some(v) = previous.filter(|v| v["transfer_id"].is_string()) {
                ux::post("/api/backup/receive",json!({"transfer_id":v["transfer_id"],"passphrase":password,"activate":v["can_activate"]})).await
            } else if receive {
                inspect(file.unwrap(), &password).await
            } else {
                ux::post(
                    "/api/backup/send",
                    json!({"passphrase":password,"include_vault":send_vault}),
                )
                .await
            };
            if busy.try_set(false).is_some() {
                return;
            }
            match response {
                Ok(v) => {
                    if v["path"].is_string() {
                        pass.set(String::new());
                        repeat.set(String::new());
                        selected.set(None);
                    }
                    if v["active"] == true {
                        on_finish.run(());
                    }
                    outcome.set(Some(v));
                }
                Err(e) => {
                    outcome.set(None);
                    error.set(e);
                }
            }
        });
    };
    view! {
        <div class="page-header"><div>
            <h2 class="page-title">{move||t("备份与换机","Backup and migration")}</h2>
            <div class="page-desc">{move||t("带走规则、记忆、技能和待审记录。工具授权与模型密钥留在原机。","Bring your rules, memories, skills and inbox. Tool permissions and API keys stay on this device.")}</div>
        </div></div>
        <section class="transfer-card card">
            <div class="transfer-mode">
                <button class:selected=move||!incoming.get() disabled=move||busy.get() on:click=move |_|if incoming.get(){reset(false)}>
                    <strong>{move||t("旧电脑 · 生成换机包","Old computer · Export")}</strong>
                    <span>{move||t("加密、打包并自动校验","Encrypt and verify a portable file")}</span>
                </button>
                <button class:selected=move||incoming.get() disabled=move||busy.get() on:click=move |_|if !incoming.get(){reset(true)}>
                    <strong>{move||t("新电脑 · 从文件迁入","New computer · Import")}</strong>
                    <span>{move||t("先核对内容，再决定是否启用","Inspect the contents before restoring")}</span>
                </button>
            </div>
            <Show when=move||!done()>
                <Show when=move||incoming.get()>
                    <div class="field-group">
                        <label for="transfer-file" class="field-label">{move||t("选择换机包","Select your .pctx.enc file")}</label>
                        <div class="file-picker">
                        <span class="btn secondary sm">{move||t("选择文件","Choose file")}</span>
                        <span class="subtle">{move||selected.get().map(|f|f.name()).unwrap_or_else(||"PContext-….pctx.enc".into())}</span>
                        <input id="transfer-file" type="file" accept=".enc,.pctx.enc" disabled=move||busy.get()
                            on:change=move|ev|{
                                outcome.set(None);error.set(String::new());
                                let input=event_target::<HtmlInputElement>(&ev);
                                selected.set(input.files().and_then(|files|files.get(0)));
                            }/>
                        </div>
                    </div>
                </Show>
                <div class="form-grid">
                    <div class="field-group">
                        <label class="field-label" for="transfer-pass">{move||t("换机口令","Transfer passphrase")}</label>
                        <input type="password" autocomplete="new-password" id="transfer-pass" disabled=move||busy.get() prop:value=move||pass.get()
                            placeholder=move||t("至少 8 个字符","At least 8 characters")
                            on:input=move |ev|{outcome.set(None);error.set(String::new());pass.set(event_target_value(&ev))}/>
                    </div>
                    <Show when=move||!incoming.get()>
                        <div class="field-group"><label class="field-label" for="transfer-repeat">{move||t("确认口令","Repeat passphrase")}</label>
                            <input type="password" autocomplete="new-password" id="transfer-repeat" disabled=move||busy.get() prop:value=move||repeat.get()
                                on:input=move |ev|{error.set(String::new());repeat.set(event_target_value(&ev))}/>
                        </div>
                    </Show>
                </div>
                <Show when=move||!incoming.get() && initialized.get()>
                    <div class="row-start">
                        <label class="row-start"><input class="checkbox-input" type="checkbox" disabled=move||busy.get() prop:checked=move||include.get() on:change=move|ev|include.set(event_target_checked(&ev))/>
                            {move||t("包含保险库、个人记忆与照片","Include the vault, personal memories and photos")}</label>
                        <Show when=move||include.get() && !unlocked.get()>
                            <button class="btn secondary xs" on:click=move |_|on_vault.run(())>{move||t("去解锁","Unlock vault")}</button>
                        </Show>
                    </div>
                </Show>
                <Show when=move||!incoming.get()>
                    <p class="muted">{move||t("请单独保管换机口令。新电脑上的保险库也用它解锁。","Keep this passphrase separate from the archive. It also unlocks the restored vault.")}</p>
                </Show>
            </Show>
            {move||outcome.get().map(|data|{
                let output=data["path"].as_str().unwrap_or_default().to_owned();
                let active=data["active"]==true;
                let report=&data["report"];
                let counts=[("memories","长期偏好","Preferences"),("rules","规则","Rules"),("skills","技能","Skills"),("scenes","场景","Scenes"),("inbox","收件箱","Inbox"),("vault_items","保险库资料","Vault items"),("personal_memories","个人记忆","Personal memories"),("memory_photos","记忆照片","Photos")];
                let title=if review(){t("校验通过，请确认内容","Verified. Review before importing.")}
                    else if active{t("迁入完成，资料库已启用","Your library is active")}
                    else if incoming.get(){t("已恢复到独立目录","Restored separately")}else{t("换机包已生成并校验","Archive created and verified")};
                view!{
                    <div class="transfer-report" role="status">
                        <strong>{title}</strong>
                        <div class="transfer-counts">
                            {counts.into_iter().map(|(key,zh,en)|view!{<div><b>{report[key].as_u64().unwrap_or(0)}</b><span>{t(zh,en)}</span></div>}).collect_view()}
                        </div>
                        <div class="muted">{if report["with_vault"]==true{t("含加密保险库。迁入后请使用换机口令解锁。","Includes the vault. Use your transfer passphrase to unlock it.")}else{t("此包不含保险库。","Vault not included.")}}</div>
                        {if review(){
                            view!{<p>{if can_activate(){t("当前资料库为空。确认后立即启用，工具仍需单独接入。","Your empty library can receive this data. Connect tools separately after import.")}else{t("这台电脑已有资料或工具绑定。仅恢复到新目录，现有资料保持不变。","Existing data or connections detected. The import will use a separate folder.")}}</p>}.into_any()
                        }else{
                            view!{
                                <code class="transfer-path">{output.clone()}</code>
                                <p>{if active{t("在工具与挂载中预览后，选择要重新接入的工具。","Preview and connect your tools in Workspace.")}else if incoming.get(){t("用下方命令打开独立资料库，当前配置保持不变。","The current profile is unchanged. Open the restored copy with the command below.")}else{t("把这个文件复制到新电脑，在 PContext 打开「备份与换机」并选择「从文件迁入」。","Copy the file to the new computer, open Backup and migration and choose Import.")}}</p>
                                {(incoming.get()&&!active).then(||view!{<code class="transfer-path">{format!("pcontext --home '{}' web --port 0",output.replace('\'',"'\\''"))}</code>})}
                            }.into_any()
                        }}
                    </div>
                }
            })}
            <Show when=move||!error.get().is_empty()><div class="feedback error" role="alert">{move||error.get()}</div></Show>
            <div class="row-start">
                <Show when=move||!done()>
                    <button class="btn sm" disabled=move||busy.get() on:click=move |_|run()>
                        {move||if busy.get(){t("处理中…","Working…")}else if review(){if can_activate(){t("导入并启用","Import and activate")}else{t("恢复到独立目录","Restore separately")}}else if incoming.get(){t("校验并查看内容","Verify and inspect")}else{t("生成加密换机包","Create transfer file")}}
                    </button>
                </Show>
                <Show when=move||done()||review()><button class="btn secondary sm" disabled=move||busy.get() on:click=move |_|reset(incoming.get())>{move||t("重新选择","Start over")}</button></Show>
                <Show when=move||done()&&incoming.get()&&outcome.with(|x|x.as_ref().is_some_and(|v|v["active"]==true))>
                    <button class="btn sm" on:click=move |_|on_home.run(())>{move||t("查看迁入的资料","Open imported library")}</button>
                </Show>
            </div>
        </section>
        <details class="transfer-advanced">
            <summary>{move||t("高级选项 · 自选本机路径或恢复目录","Advanced · Custom file and restore paths")}</summary>
            <BackupView lang=lang initialized=initialized unlocked=unlocked/>
        </details>
    }
}
