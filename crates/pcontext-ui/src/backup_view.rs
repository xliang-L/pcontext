use crate::{i18n::Lang, ux};
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;

#[component]
pub fn BackupView(
    lang: ReadSignal<Lang>,
    initialized: ReadSignal<bool>,
    unlocked: ReadSignal<bool>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let (restore, set_restore) = signal(false);
    let (path, set_path) = signal(String::from("~/pcontext.pctx.enc"));
    let (dest, set_dest) = signal(String::from("~/.pcontext-restored"));
    let (include, set_include) = signal(true);
    let (pass, set_pass) = signal(String::new());
    let (repeat, set_repeat) = signal(String::new());
    let (busy, set_busy) = signal(false);
    let (feedback, set_feedback) = signal(Option::<(bool, String)>::None);
    let (verified, set_verified) = signal(false);
    let switch = move |restore_mode| {
        set_restore.set(restore_mode);
        set_pass.set(String::new());
        set_repeat.set(String::new());
        set_feedback.set(None);
        set_verified.set(false);
    };
    let run = move |action: &'static str| {
        if busy.get() {
            return;
        }
        let password = pass.get();
        if password.chars().count() < 8 || (action == "export" && password != repeat.get()) {
            set_feedback.set(Some((
                false,
                t(
                    "请使用至少 8 个字符的口令，导出时两次输入需一致。",
                    "Use at least eight characters. Both entries must match for export.",
                )
                .into(),
            )));
            return;
        }
        if action == "export" && include.get() && initialized.get() && !unlocked.get() {
            set_feedback.set(Some((
                false,
                t(
                    "请先解锁保险库，或取消勾选「包含保险库」。",
                    "Unlock the vault first or uncheck Include vault.",
                )
                .into(),
            )));
            return;
        }
        let data = json!({"path":path.get(),"destination":dest.get(),"passphrase":password,"action":action,"include_vault":include.get() && initialized.get()});
        set_busy.set(true);
        set_feedback.set(None);
        let zh = lang.get() == Lang::Zh;
        spawn_local(async move {
            let result = ux::post("/api/backup", data).await;
            set_busy.set(false);
            match result {
                Ok(v) => {
                    let n = v["report"]["file_count"].as_u64().unwrap_or_default();
                    let with_vault = v["report"]["with_vault"].as_bool().unwrap_or_default();
                    let msg = match (action, zh) {
                        ("verify", true) => format!("已验证 {n} 个文件。确认目录后可恢复。"),
                        ("verify", false) => {
                            format!("Verified {n} files. Check the new directory before restoring.")
                        }
                        ("restore", true) => format!("已恢复 {n} 个文件到新目录。当前数据未变更。"),
                        ("restore", false) => format!(
                            "{n} files restored into a new folder. Your active hub is unchanged."
                        ),
                        (_, true) => format!("已导出 {n} 个文件。请将备份和口令分开保管。"),
                        _ => format!("Exported {n} files. Keep the passphrase separate."),
                    };
                    let vault_msg = if with_vault {
                        t(
                            " 包含保险库，恢复后用备份口令解锁。",
                            " Vault included. Use the backup passphrase after restore.",
                        )
                    } else {
                        t(" 不含保险库。", " No vault included.")
                    };
                    let count = v["report"]["personal_memories"]
                        .as_u64()
                        .unwrap_or_default();
                    let photos = v["report"]["memory_photos"].as_u64().unwrap_or_default();
                    let album = if !with_vault {
                        String::new()
                    } else if zh {
                        format!(" 其中个人记忆 {count} 条，记忆照片 {photos} 张。")
                    } else {
                        format!(" Personal memories {count} · Photos {photos}.")
                    };
                    set_feedback.set(Some((true, format!("{msg}{vault_msg}{album}"))));
                    set_verified.set(action == "verify");
                    if action != "verify" {
                        set_pass.set(String::new());
                        set_repeat.set(String::new());
                    }
                }
                Err(e) => {
                    set_verified.set(false);
                    set_feedback.set(Some((false, e)));
                }
            }
        });
    };
    view! {
        <section class="card backup-card">
            <div class="row">
                <h3>{move||t("加密备份与换机","Encrypted backup and transfer")}</h3>
                <div class="segmented">
                    <button class=move||if !restore.get(){"seg-btn active"}else{"seg-btn"} disabled=move||busy.get() on:click=move |_|switch(false)>{move||t("导出","Export")}</button>
                    <button class=move||if restore.get(){"seg-btn active"}else{"seg-btn"} disabled=move||busy.get() on:click=move |_|switch(true)>{move||t("验证与恢复","Verify and restore")}</button>
                </div>
            </div>
            <p class="muted">{move||t("包含场景、规则、记忆、技能和收件箱。恢复到独立目录，不会自动接入工具或替换当前数据。","Includes scenes, rules, memories, skills and inbox. Restoring creates a separate hub without activating any tools.")}</p>
            <div class="form-grid">
                <div class="field-group">
                    <label class="field-label" for="archive-file">{move||t("本机文件路径","Local archive path")}</label>
                    <input id="archive-file" type="text" disabled=move||busy.get() prop:value=move||path.get()
                        on:input=move|e|{set_verified.set(false);set_path.set(event_target_value(&e));set_feedback.set(None);}/>
                </div>
                <Show when=move||restore.get()>
                    <div class="field-group">
                        <label class="field-label" for="archive-dir">{move||t("新的恢复目录","New restore folder")}</label>
                        <input id="archive-dir" disabled=move||busy.get() type="text" prop:value=move||dest.get() on:input=move|e|set_dest.set(event_target_value(&e))/>
                    </div>
                </Show>
                <div class="field-group">
                    <label class="field-label" for="archive-pass">{move||t("备份口令","Backup passphrase")}</label>
                    <input id="archive-pass" autocomplete="new-password" disabled=move||busy.get() type="password" prop:value=move||pass.get()
                        placeholder=move||t("至少 8 个字符","At least 8 characters") on:input=move|e|{set_verified.set(false);set_pass.set(event_target_value(&e));}/>
                </div>
                <Show when=move||!restore.get()>
                    <div class="field-group">
                        <label class="field-label" for="archive-repeat">{move||t("确认备份口令","Repeat passphrase")}</label>
                        <input id="archive-repeat" type="password" autocomplete="new-password" disabled=move||busy.get() prop:value=move||repeat.get() on:input=move|e|set_repeat.set(event_target_value(&e))/>
                    </div>
                </Show>
            </div>
            <div class="row-start">
                <Show when=move||!restore.get() && initialized.get()>
                    <label class="row-start muted"><input type="checkbox" class="checkbox-input" prop:checked=move||include.get() on:change=move |_|set_include.update(|v|*v = !*v)/>
                        {move||t("包含保险库、个人记忆与照片","Include vault, personal memories and photos")}</label>
                </Show>
                <button class="btn secondary sm" disabled=move||busy.get() on:click=move |_|run(if restore.get(){"verify"}else{"export"})>
                    {move||if busy.get(){t("处理中…","Working…")}else if restore.get(){t("验证备份","Verify backup")}else{t("导出加密备份","Export encrypted backup")}}
                </button>
                <Show when=move||restore.get() && verified.get()>
                    <button class="btn sm" disabled=move||busy.get() on:click=move |_|run("restore")>{move||t("恢复到新目录","Restore to new folder")}</button>
                </Show>
                {move||feedback.get().map(|(ok,msg)|view!{<span class=if ok{"feedback ok"}else{"feedback error"} role="status">{msg}</span>})}
            </div>
        </section>
    }
}
