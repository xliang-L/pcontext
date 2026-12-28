use crate::{
    api::{DistillSettingsDto, InboxCandidateDto, SyncReportDto},
    i18n::Lang,
    icons::icon_sparkles,
    ux,
};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Deserialize)]
struct Preview {
    preview_id: String,
    candidates: Vec<InboxCandidateDto>,
    rejected: usize,
    #[serde(default)]
    filtered: usize,
}

#[component]
pub fn SyncPanel(
    lang: ReadSignal<Lang>,
    sources: ReadSignal<Vec<(String, String)>>,
    provider: ReadSignal<DistillSettingsDto>,
    demo: ReadSignal<bool>,
    vault_unlocked: ReadSignal<bool>,
    on_settings: Callback<()>,
    on_done: Callback<()>,
) -> impl IntoView {
    let source = RwSignal::new(String::new());
    let rescan = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let trial = RwSignal::new(false);
    let input = RwSignal::new(String::new());
    let preview = RwSignal::new(None::<Preview>);
    let checked = RwSignal::new(Vec::<bool>::new());
    let note = RwSignal::new(None::<Result<String, String>>);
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
    let run = move || {
        let ids: Vec<_> = chosen().into_iter().map(|(id, _)| id).collect();
        if busy.get_untracked() || ids.is_empty() || !confirm.get_untracked() {
            return;
        }
        let cfg = provider.get_untracked();
        let data = json!({"rescan":rescan.get_untracked(),"harnesses":ids,
            "expected_endpoint":cfg.endpoint(),"expected_model":cfg.active_model(),"expected_review":cfg.semantic_review});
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
    let sample = move || {
        t("我出差订车票时一向选直达，换乘的话至少留四十分钟。团队以后每次发布前都要验证备份，并指定复核人。今天先帮我把周报排个版。","When I travel I prefer direct trains and need forty minutes between connections. For every release, verify the backup and assign a reviewer. Format today's report for me.").to_owned()
    };
    let try_text = move || {
        let cfg = provider.get_untracked();
        if busy.get_untracked() || input.get_untracked().trim().is_empty() {
            return;
        }
        let data = json!({"expected_endpoint":cfg.endpoint(),"expected_model":cfg.active_model(),"expected_review":cfg.semantic_review,"text":input.get_untracked()});
        busy.set(true);
        note.set(None);
        preview.set(None);
        spawn_local(async move {
            let response = ux::post("/api/distill/preview", data)
                .await
                .and_then(|v| serde_json::from_value::<Preview>(v).map_err(|e| e.to_string()));
            if busy.try_set(false).is_none() {
                match response {
                    Ok(v) => {
                        checked.set(vec![true; v.candidates.len()]);
                        preview.set(Some(v));
                    }
                    Err(e) => note.set(Some(Err(e))),
                }
            }
        });
    };
    let save_private = move |index: usize| {
        let Some(p) = preview.get_untracked() else {
            return;
        };
        if busy.get_untracked() || !vault_unlocked.get_untracked() {
            return;
        }
        busy.set(true);
        note.set(None);
        spawn_local(async move {
            let response = ux::post(
                "/api/distill/private",
                json!({"preview_id":p.preview_id,"index":index}),
            )
            .await
            .and_then(|v| serde_json::from_value::<Preview>(v).map_err(|e| e.to_string()));
            if busy.try_set(false).is_none() {
                match response {
                    Ok(v) => {
                        input.set(String::new());
                        checked.update(|items| {
                            items.remove(index);
                        });
                        preview.set((!v.candidates.is_empty()).then_some(v));
                        note.set(Some(Ok(t(
                            "偏好已加密保存，仅自己可见。未写入收件箱。",
                            "Saved privately in your vault. Nothing was added to the inbox.",
                        )
                        .into())));
                        on_done.run(());
                    }
                    Err(e) => note.set(Some(Err(e))),
                }
            }
        });
    };
    let queue = move || {
        let Some(p) = preview.get_untracked() else {
            return;
        };
        let indices = checked.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .filter_map(|(index, active)| active.then_some(index))
                .collect::<Vec<_>>()
        });
        if busy.get_untracked() || indices.is_empty() {
            return;
        }
        busy.set(true);
        note.set(None);
        spawn_local(async move {
            let response = ux::post(
                "/api/distill/queue",
                json!({"preview_id":p.preview_id, "indices":indices}),
            )
            .await;
            if busy.try_set(false).is_none() {
                match response {
                    Ok(v) => {
                        let count = v["queued"].as_u64().unwrap_or_default();
                        preview.set(None);
                        input.set(String::new());
                        let msg = if count == 0 {
                            t(
                                "这些内容已在资料库或收件箱中。",
                                "Already in your library or inbox.",
                            )
                            .to_owned()
                        } else if lang.get() == Lang::Zh {
                            format!("已加入 {count} 条待审建议。")
                        } else {
                            format!("Queued {count} suggestions for review.")
                        };
                        note.set(Some(Ok(msg)));
                        on_done.run(());
                    }
                    Err(e) => note.set(Some(Err(e))),
                }
            }
        });
    };
    view! {
        <section class="sync-panel">
            {move || if demo.get(){
                view!{<p class="muted">{t("预置的审核示例，未调用模型。","Prepared suggestions for this walkthrough. No model was called.")}</p>}.into_any()
            } else if !provider.get().enabled {
                view!{<div class="card distill-intro">
                    <div><strong>{t("选一个模型，先试一段文字","Choose a model and try a passage")}</strong>
                    <p class="muted">{t("可以直接用已登录的 Codex 或 Claude Code，也可以选择本地模型或兼容 API。","Use a signed-in Codex or Claude Code CLI, a local model, or a compatible API.")}</p></div>
                    <button class="btn sm" on:click=move |_|on_settings.run(())>{t("配置提炼模型","Configure model")}</button>
                </div>}.into_any()
            }else{
                view!{
                    <div class="distill-tools">
                        <div class="row-start">
                            <button class=move||if trial.get(){"btn sm"}else{"btn secondary sm"} disabled=move||busy.get() on:click=move |_|{
                                trial.update(|v| *v = !*v);confirm.set(false);result.set(None);
                                if input.get_untracked().is_empty(){input.set(sample());}
                            }>{icon_sparkles()}{move||if trial.get(){t("返回会话提炼","Back to sessions")}else{t("试提炼","Try a passage")}}</button>
                            <button class="btn ghost sm" disabled=move||busy.get() on:click=move |_|on_settings.run(())>{provider.get().display()}</button>
                        </div>
                        <Show when=move||!trial.get()>
                            <div class="sync-controls">
                                <select id="sync-source" aria-label=move||t("会话来源","Session source") disabled=move||busy.get()||confirm.get()
                                    prop:value=move||source.get() on:change=move|ev|{source.set(event_target_value(&ev));result.set(None);}>
                                    <option value="">{move||if sources.get().is_empty(){t("未发现会话来源","No sources found")}else{t("全部会话来源","All session sources")}}</option>
                                    <For each=move||sources.get() key=|(id,_)|id.clone() children=move|(id,name)|view!{<option value=id>{name}</option>} />
                                </select>
                                <label class="row-start muted"><input type="checkbox" id="sync-rescan" prop:checked=move||rescan.get() disabled=move||busy.get()||confirm.get()
                                    on:change=move|ev|rescan.set(event_target_checked(&ev)) />{move||t("包含已扫描的会话","Include previously scanned")}</label>
                                <button class="btn sm" disabled=move||busy.get()||confirm.get()||chosen().is_empty()
                                    on:click=move |_|{result.set(None);confirm.set(true);}>{move||t("模型提炼","Distill sessions")}</button>
                            </div>
                        </Show>
                    </div>
                }.into_any()
            }}
            <Show when=move||trial.get() && !demo.get() && provider.get().enabled>
                <div class="card passage">
                    <label class="field-label" for="passage-input">{move||t("只发送下方文字和场景说明，不读取历史会话。请勿填写秘密。","Only this passage and scene descriptions will be sent. No session history. Keep secrets out.")}</label>
                    <textarea id="passage-input" rows="3" disabled=move||busy.get() prop:value=move||input.get() on:input=move|ev|{input.set(event_target_value(&ev));preview.set(None);note.set(None);} />
                    <div class="row">
                        <span class="subtle mono">{move||provider.get().display()}</span>
                        <div class="row-start">
                            <button class="btn ghost sm" disabled=move||busy.get() on:click=move |_|{input.set(sample());preview.set(None);note.set(None);}>{move||t("换回示例","Use example")}</button>
                            <button class="btn sm" disabled=move||busy.get()||input.get().trim().is_empty() on:click=move |_|try_text()>{move||if busy.get(){t("处理中…","Working…")}else{t("发送并预览","Send and preview")}}</button>
                        </div>
                    </div>
                    {move||preview.get().map(|p|{
                        let count=p.candidates.len();
                        view!{
                            <div class="passage-results">
                                {(p.filtered>0).then(||view!{<div class="muted">{t("范围校验或复核未通过","Filtered by validation or review")} " · " {p.filtered}</div>})}
                                {(p.rejected>0).then(||view!{<p class="feedback error">{t("缺少原文或格式不符的建议已过滤。","Suggestions without evidence or in the wrong format were filtered.")}</p>})}
                                {(count==0).then(||view!{<div class="muted">{t("没有可长期保留的建议。未写入任何内容。","No lasting preferences or rules found. Nothing was saved.")}</div>})}
                                {p.candidates.into_iter().enumerate().map(|(index,c)|view!{
                                    <div class="passage-result" class:is-memory=c.kind=="memory">
                                        <label class="row-start passage-choice">
                                            <input class="checkbox-input" type="checkbox" disabled=move||busy.get()
                                                prop:checked=move||checked.with(|rows|rows.get(index).copied().unwrap_or(false))
                                                on:change=move|ev|checked.update(|rows|if let Some(row)=rows.get_mut(index){*row=event_target_checked(&ev)})/>
                                            <span class="pill accent">{if c.skill_name.is_some(){"Skill"}else if c.kind=="methodology"{t("规则","Rule")}else{t("记忆","Memory")}}</span>
                                            <strong>{c.title}</strong><span class="pill">{c.scenes.join(", ")}</span></label>
                                        <p>{c.body}</p>
                                        {c.guidance.reviewed.then(||view!{<span class="pill ok">{t("模型已复核","Model reviewed")}</span>})}
                                        {c.guidance.project.as_ref().map(|_|view!{<span class="pill accent">{t("项目专属 · 审核时指定目录","Project only · choose a directory in review")}</span>})}
                                        {(!c.guidance.trigger.is_empty()).then(||view!{<div class="subtle">{t("适用于","Use when")} " · " {c.guidance.trigger}</div>})}
                                        {(!c.guidance.except.is_empty()).then(||view!{<div class="subtle">{t("例外","Except")} " · " {c.guidance.except}</div>})}
                                        <blockquote><span>{t("原话","Evidence")}</span>{c.source_quote}</blockquote>
                                        {(c.kind=="memory" && c.skill_name.is_none()).then(||view!{
                                            {move||if vault_unlocked.get() {
                                                view!{<button class="btn secondary sm" disabled=move||busy.get() on:click=move |_|save_private(index)>{t("仅存入保险库","Save privately")}</button>}.into_any()
                                            }else{
                                                view!{<div class="subtle">{t("想私密保存？先在个人保险库解锁，再试提炼。","To save privately, unlock the vault before trying a passage.")}</div>}.into_any()
                                            }}
                                        })}
                                    </div>
                                }).collect_view()}
                                {(count>0).then(||view!{
                                    <div class="row"><div class="muted">{t("只将勾选的建议和对应原话以明文存入本地收件箱，逐条批准后生效。","Only checked suggestions and their quotes go to the local plaintext inbox. Review before use.")}</div>
                                    <button class="btn sm" disabled=move||busy.get()||checked.with(|rows| !rows.iter().any(|v|*v)) on:click=move |_|queue()>{t("加入待审","Queue for review")}</button></div>
                                })}
                            </div>
                        }
                    })}
                    {move||note.get().map(|r|match r{
                        Ok(s)=>view!{<p role="status" class="feedback ok">{s}</p>}.into_any(),
                        Err(e)=>view!{<p role="alert" class="feedback error">{e}</p>}.into_any()
                    })}
                </div>
            </Show>
            <Show when=move||confirm.get()>
                <div class="sync-report">
                    <strong>{move||t("确认发送用户消息","Confirm sending user messages")}</strong>
                    <div>{move||chosen().into_iter().map(|(_,n)|n).collect::<Vec<_>>().join(" · ")} " → " {move||provider.get().display()}</div>
                    <p>{move||t("每个来源最多 20 个会话。发送近期用户原话和场景说明。若开启流程学习，还会发送允许的命令步骤和状态。跳过助手回复及检测到的密钥，仍请留意隐私和模型用量。建议和引用的原话将以明文存入本地收件箱。","Up to 20 sessions per source. Sends recent user messages and scene descriptions, plus approved command labels and outcomes if workflow learning is on. Assistant replies and detected secrets are skipped. Check privacy and model usage. Suggestions and quotes are saved locally as plaintext.")}</p>
                    <div class="row-start">
                        <button class="btn sm" on:click=move |_|run()>{move||t("确认发送并提炼","Send and distill")}</button>
                        <button class="btn ghost sm" data-dismiss="" on:click=move |_|confirm.set(false)>{move||t("取消","Cancel")}</button>
                    </div>
                </div>
            </Show>
            <div role="status" aria-live="polite">
                <Show when=move||busy.get()><div class="sync-report">{move||t("正在处理，请稍候…","Working…")}</div></Show>
                {move||result.get().map(|outcome|match outcome{
                    Err(e)=>view!{<div class="sync-report sync-error">{e}</div>}.into_any(),
                    Ok(rep)=>{
                        let count=rep.sessions_scanned;
                        let summary=if count==0 && rep.workflows_processed==0 {
                            t("没有新的有效会话。如需重试，请勾选「包含已扫描的会话」。","No new readable sessions. Select “Include previously scanned” to retry.").to_owned()
                        } else if lang.get()==Lang::Zh{
                            format!("模型完成 {} / {count} 个会话 · 脱敏 {} 处 · 跳过 {} 条重复 · 过滤 {} 条 · 新增 {} 条待审",rep.llm_succeeded_sessions,rep.secrets_scrubbed,rep.duplicates_skipped,rep.rejected,rep.candidates_queued)
                        }else{
                            format!("Model completed {} / {count} sessions · {} redactions · {} duplicates · {} rejected · {} new",rep.llm_succeeded_sessions,rep.secrets_scrubbed,rep.duplicates_skipped,rep.rejected,rep.candidates_queued)
                        };
                        view!{<div class="sync-report">{summary}
                            {(rep.workflows_processed>0||rep.filtered>0).then(||view!{<div>{t("操作流程","Workflows")} " " {rep.workflows_processed} " · " {t("未采纳","Filtered")} " " {rep.filtered}</div>})}
                            {(rep.llm_failed_sessions>0).then(||view!{<div class="feedback error">{t("部分会话提炼失败，进度已保留，请重试。","Some sessions failed. Retry to process them.")}</div>})}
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
