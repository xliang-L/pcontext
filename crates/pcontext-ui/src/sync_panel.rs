use crate::{
    api::{DistillSettingsDto, SyncReportDto},
    i18n::Lang,
    icons::icon_sparkles,
    ux,
};
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;

#[component]
pub fn SyncPanel(
    lang: ReadSignal<Lang>,
    sources: ReadSignal<Vec<(String, String)>>,
    provider: ReadSignal<DistillSettingsDto>,
    on_settings: Callback<()>,
    on_done: Callback<()>,
) -> impl IntoView {
    let source = RwSignal::new(String::new());
    let rescan = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let result = RwSignal::new(Option::<Result<SyncReportDto, String>>::None);
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let chosen = move || {
        let id = source.get();
        sources
            .get()
            .into_iter()
            .filter(|(key, _)| id.is_empty() || *key == id)
            .collect::<Vec<_>>()
    };
    let run = move |offline: bool| {
        let ids: Vec<_> = chosen().into_iter().map(|(id, _)| id).collect();
        if busy.get_untracked() || ids.is_empty() {
            return;
        }
        let cfg = provider.get_untracked();
        let data = json!({"offline_only":offline,"rescan":rescan.get_untracked(),"harnesses":ids,
            "expected_endpoint":(!offline).then_some(cfg.base_url),"expected_model":(!offline).then_some(cfg.model)});
        confirm.set(false);
        busy.set(true);
        result.set(None);
        spawn_local(async move {
            let response = ux::post("/api/sync", data).await.and_then(|v| {
                serde_json::from_value::<SyncReportDto>(v["report"].clone())
                    .map_err(|e| e.to_string())
            });
            if busy.try_set(false).is_none() {
                if response.is_ok() {
                    on_done.run(());
                }
                rescan.set(false);
                result.set(Some(response));
            }
        });
    };
    view! {
        <section class="sync-panel">
            <div class="sync-controls">
                <select id="sync-source" aria-label=move||t("会话来源","Session source") disabled=move||busy.get()||confirm.get()
                    prop:value=move||source.get() on:change=move|ev|source.set(event_target_value(&ev))>
                    <option value="">{move||if sources.get().is_empty(){t("未发现会话来源","No sources found")}else{t("全部会话来源","All session sources")}}</option>
                    <For each=move||sources.get() key=|(id,_)|id.clone() children=move|(id,name)|view!{<option value=id>{name}</option>} />
                </select>
                <label class="row-start muted"><input type="checkbox" id="sync-rescan" prop:checked=move||rescan.get() disabled=move||busy.get()||confirm.get()
                    on:change=move|ev|rescan.set(event_target_checked(&ev)) />{move||t("包含已扫描的会话","Include previously scanned")}</label>
                <div class="row-start sync-actions">
                    <button class="btn sm" disabled=move||busy.get()||chosen().is_empty()||confirm.get()
                        on:click=move |_|run(true)>{move||t("离线采集","Sync Offline")}</button>
                    <button class="btn secondary sm regular-only" disabled=move||busy.get()||confirm.get()||(provider.get().enabled && chosen().is_empty())
                        on:click=move |_|{if provider.get().enabled{confirm.set(true);}else{on_settings.run(());}}>
                        {icon_sparkles()}
                        {move||if provider.get().enabled{t("LLM 智能提炼","Distill with LLM")}else{t("配置提炼模型","Configure model")}}
                    </button>
                </div>
            </div>
            <Show when=move||confirm.get()>
                <div class="sync-report">
                    <strong>{move||t("确认发送会话片段","Confirm sending excerpts")}</strong>
                    <div>{move||chosen().into_iter().map(|(_,n)|n).collect::<Vec<_>>().join(" · ")} " → " {move||format!("{} · {}",provider.get().model,provider.get().base_url)}</div>
                    <p>{move||t("每个来源最多读取最近 20 个会话。会先过滤常见密钥，但仍可能包含私密信息。","Up to 20 recent sessions per source. Local filtering catches common keys but may miss private details.")}</p>
                    <div class="row-start">
                        <button class="btn sm" on:click=move |_|run(false)>{move||t("确认发送并提炼","Send and distill")}</button>
                        <button class="btn ghost sm" data-dismiss="" on:click=move |_|confirm.set(false)>{move||t("取消","Cancel")}</button>
                    </div>
                </div>
            </Show>
            <div role="status" aria-live="polite">
                <Show when=move||busy.get()><div class="sync-report">{move||t("正在采集和过滤会话…","Scanning and filtering sessions…")}</div></Show>
                {move||result.get().map(|outcome|match outcome{
                    Err(e)=>view!{<div class="sync-report sync-error">{e}</div>}.into_any(),
                    Ok(rep)=>{
                        let mode=if rep.used_llm && rep.llm_failed_sessions>0 {t("模型与离线","LLM and offline")} else if rep.used_llm {"LLM"} else if rep.llm_configured && rep.llm_failed_sessions>0 {t("已回退离线","Offline fallback")}else{t("离线","Offline")};
                        let count=rep.sessions_scanned;
                        let summary=if count==0 {
                            t("没有新的有效会话。如需重试，请勾选「包含已扫描的会话」。","No new readable sessions. Select “Include previously scanned” to retry.").to_owned()
                        } else if lang.get()==Lang::Zh{
                            format!("{mode} · 读取 {count} 个会话 · 脱敏 {} 处 · 跳过 {} 条重复 · 新增 {} 条待审",rep.secrets_scrubbed,rep.duplicates_skipped,rep.candidates_queued)
                        }else{
                            format!("{mode} · {count} sessions · {} redactions · {} duplicates · {} new",rep.secrets_scrubbed,rep.duplicates_skipped,rep.candidates_queued)
                        };
                        view!{<div class="sync-report">{summary}
                            {(!rep.warnings.is_empty()).then(|| view!{
                                <details><summary>{t("查看采集提示","View scan warnings")} " (" {rep.warnings.len()} ")"</summary>
                                    {rep.warnings.into_iter().map(|w|view!{<div>{w}</div>}).collect_view()}
                                </details>
                            })}
                        </div>}.into_any()
                    }
                })}
            </div>
        </section>
    }
}
