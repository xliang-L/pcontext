use crate::{
    api::{
        provider_name, BindingDto, DistillSettingsDto, InboxCandidateDto, SyncReportDto,
        NATIVE_TOOLS,
    },
    i18n::Lang,
    icons::{icon_refresh, icon_sparkles},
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

#[derive(Clone, Copy, Default, Deserialize)]
struct SessionCounts {
    current: usize,
    total: usize,
    completed: usize,
    failed: usize,
}

fn release_example(lang: Lang) -> &'static str {
    lang.t("我们项目每次发布之前，必须先验证数据库备份能够恢复，并指定一位复核人。今天先帮我把周报排一下版。","Before every release, verify the database backup can be restored and assign a reviewer. Format today's report for me.")
}

#[component]
pub fn ToolTrial(
    lang: ReadSignal<Lang>,
    installed: RwSignal<std::collections::HashMap<String, bool>>,
    choose: Callback<String>,
    refresh: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    view! {
        <section class="pc-try-tools">
            <div class="page-header">
                <div>
                    <h2 class="page-title">{move||t("想用哪个工具提炼？","Which tool should process the passage?")}</h2>
                    <div class="page-desc">{move||t("沿用本机登录。选择后先预览文字，无需配置 API。","Use a signed-in client. Preview the text first. No API setup needed.")}</div>
                </div>
                <button class="btn secondary sm" on:click=move|_|refresh.run(())>{icon_refresh()}{move||t("重新检测","Refresh")}</button>
            </div>
            <div class="pc-tool-shelf">
                {NATIVE_TOOLS.into_iter().map(|id|{
                    let (initial,avatar)=crate::harness_avatar_meta(id);
                    let found=move||installed.with(|map|map.get(id).copied());
                    let command=match id {"codex"=>"codex","claude-code"=>"claude",_=>"agy"};
                    view! {
                        <div class="harness-card">
                            <div class="row-start">
                                <span aria-hidden="true" class=avatar>{initial}</span>
                                <strong>{provider_name(id)}</strong>
                            </div>
                            <div class="pc-trial-status">
                                {move||match found(){
                                    Some(true)=>t("已检测到命令 · 使用工具账户","Client found · uses its own login").to_owned(),
                                    Some(false)=>format!("{} {command}",t("找不到命令","Missing command")),
                                    None=>t("正在检测…","Looking for client…").to_owned()
                                }}
                            </div>
                            <button class="btn secondary dispatch-shortcut" disabled=move||found()!=Some(true)
                                on:click=move|_|choose.run(id.to_string())>{icon_sparkles()}{move||t("用它提炼","Distill with tool")}</button>
                        </div>
                    }
                }).collect_view()}
            </div>
            <Show when=move||installed.with(|all|all.values().any(|found| !found))>
                <p class="subtle pc-trial-help">
                    {move||t("缺少命令时，请先安装并登录对应的命令行客户端，再点「重新检测」。Antigravity 也可使用 T3 管理的版本。","Install and sign in to the missing command-line client, then choose Refresh. Antigravity can also use T3’s installation.")}
                </p>
            </Show>
            <div class="pc-trial-sample">
                <div class="eyebrow">{move||t("试试这段话","Try this example")}</div>
                <blockquote>{move||release_example(lang.get())}</blockquote>
                <p>{move||t("检查它能否保留长期要求，跳过临时任务。核对原话，再决定是否让三个临时工具共用这条规则。","Look for the lasting rule and check that the one-off request was skipped. Compare the quote before sharing across three temporary connections.")}</p>
            </div>
        </section>
    }
}

#[component]
pub fn SyncPanel(
    scenes: ReadSignal<Vec<crate::api::SceneDto>>,
    lang: ReadSignal<Lang>,
    sources: ReadSignal<Vec<(String, String)>>,
    saved: ReadSignal<DistillSettingsDto>,
    bindings: ReadSignal<Vec<BindingDto>>,
    budgets: ReadSignal<std::collections::HashMap<String, crate::api::TokenBudgetDto>>,
    shortcut: RwSignal<String>,
    native_status: RwSignal<std::collections::HashMap<String, bool>>,
    demo: ReadSignal<bool>,
    demo_tools: ReadSignal<bool>,
    vault_unlocked: ReadSignal<bool>,
    on_settings: Callback<()>,
    on_done: Callback<()>,
) -> impl IntoView {
    let first = shortcut.get_untracked();
    let opened_from_tool = !first.is_empty();
    let default_tool =
        saved.with_untracked(|saved| saved.enabled && saved.via_binding && saved.provider == first);
    let via = RwSignal::new(if default_tool { String::new() } else { first });
    let max_sessions = RwSignal::new(None::<usize>);
    let check_again = RwSignal::new(true);
    let provider = Signal::derive(move || {
        let mut cfg = saved.get();
        let tool = via.get();
        if !tool.is_empty() {
            if !cfg.enabled || cfg.provider != tool {
                cfg.cli_model.clear();
            }
            cfg.provider = tool;
            cfg.via_binding = true;
            cfg.semantic_review = check_again.get();
            cfg.enabled = true;
        }
        cfg
    });
    let connected = move || {
        bindings
            .get()
            .into_iter()
            .filter(|b| b.enabled && NATIVE_TOOLS.contains(&b.harness.as_str()))
            .collect::<Vec<_>>()
    };
    let mount = move || {
        let cfg = provider.get();
        if !cfg.via_binding {
            return None;
        }
        connected().into_iter().find(|b| b.harness == cfg.provider)
    };
    let disconnected = move || provider.get().via_binding && mount().is_none();
    let missing = move || {
        disconnected()
            || (provider.get().cli()
                && native_status.with(|s| s.get(&provider.get().provider) == Some(&false)))
    };
    let scope_names = move || {
        let Some(binding) = mount() else {
            return Vec::new();
        };
        budgets
            .with(|map| {
                map.get(&binding.harness)
                    .map(|entry| entry.resolved_scenes.clone())
                    .filter(|skills| !skills.is_empty())
            })
            .unwrap_or(binding.scenes)
    };
    let uses_default =
        move |id: &str| saved.with(|s| s.enabled && s.via_binding && s.provider == id);
    let source = RwSignal::new(String::new());
    let source_id = move || {
        let id = source.get();
        let cfg = provider.get();
        if cfg.via_binding
            && id.is_empty()
            && sources.with(|s| s.iter().any(|(id, _)| id == &cfg.provider))
        {
            cfg.provider
        } else {
            id
        }
    };
    let pending = RwSignal::new(None::<String>);
    let phase = RwSignal::new(String::new());
    let counts = RwSignal::new(SessionCounts::default());
    let elapsed = RwSignal::new(0_u32);
    let stopping = RwSignal::new(false);
    Effect::new(move |_| {
        let Some(id) = pending.get() else { return };
        let started = js_sys::Date::now();
        if let Ok(timer) = set_interval_with_handle(
            move || {
                elapsed.try_set(((js_sys::Date::now() - started) / 1_000.) as u32);
                let id = id.clone();
                spawn_local(async move {
                    if let Ok(result) = ux::post("/api/distill/status", json!({"job_id":id})).await
                    {
                        if let Some(value) = result["phase"].as_str() {
                            if pending.try_get_untracked().flatten().as_ref() == Some(&id) {
                                phase.try_set(value.to_owned());
                                if let Ok(snapshot) =
                                    serde_json::from_value(result["counts"].clone())
                                {
                                    counts.try_set(snapshot);
                                }
                            }
                        }
                    }
                });
            },
            std::time::Duration::from_millis(900),
        ) {
            on_cleanup(move || timer.clear());
        }
    });
    let cancel = move || {
        let Some(id) = pending.get_untracked() else {
            return;
        };
        if stopping.get_untracked() {
            return;
        }
        stopping.set(true);
        spawn_local(async move {
            let stopped = ux::post("/api/distill/cancel", json!({"job_id":id})).await;
            if pending.try_get_untracked().flatten().as_ref() == Some(&id)
                && !stopped.is_ok_and(|v| v["cancelled"] == true)
            {
                stopping.try_set(false);
            }
        });
    };
    // Leaving the inbox must not leave a slow native process spending quota.
    on_cleanup(move || {
        if let Some(id) = pending.try_get_untracked().flatten() {
            spawn_local(async move {
                let _ = ux::post("/api/distill/cancel", json!({"job_id":id})).await;
            });
        }
    });
    let delivery = move |sessions: bool| {
        let target = provider.get_untracked();
        let one_time = via.get_untracked();
        let stamp = bindings.with_untracked(|bs| {
            bs.iter()
                .find(|b| b.harness == target.provider && b.enabled)
                .and_then(|b| b.last_projected_at.clone())
        });
        let job_id = if sessions || target.cli() {
            window().crypto().ok().map(|crypto| crypto.random_uuid())
        } else {
            None
        };
        elapsed.set(0);
        phase.set(String::new());
        counts.set(SessionCounts::default());
        stopping.set(false);
        pending.set(job_id.clone());
        json!({"job_id":job_id,"expected_endpoint":target.endpoint(),"expected_model":target.active_model(),
            "expected_review":target.semantic_review,"expected_binding_at":stamp,
            "via":(!one_time.is_empty()).then_some(one_time)})
    };
    let rescan = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let trial = RwSignal::new(opened_from_tool);
    let input = RwSignal::new(String::new());
    let preview = RwSignal::new(None::<Preview>);
    let checked = RwSignal::new(Vec::<bool>::new());
    let just_queued = RwSignal::new(false);
    let note = RwSignal::new(None::<Result<String, String>>);
    let result = RwSignal::new(Option::<Result<SyncReportDto, String>>::None);
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    let chosen = move || {
        let id = source_id();
        let all = !provider.get().via_binding && id.is_empty();
        sources
            .get()
            .into_iter()
            .filter(|(key, _)| all || *key == id)
            .collect::<Vec<_>>()
    };
    let run = move || {
        let ids: Vec<_> = chosen().into_iter().map(|(id, _)| id).collect();
        if busy.get_untracked() || ids.is_empty() || !confirm.get_untracked() {
            return;
        }
        let mut data = delivery(true);
        data["harnesses"] = json!(ids);
        data["rescan"] = json!(rescan.get_untracked());
        data["max_sessions"] = json!(max_sessions.get_untracked());
        confirm.set(false);
        busy.set(true);
        result.set(None);
        spawn_local(async move {
            let response = ux::post("/api/sync", data).await.and_then(|v| {
                serde_json::from_value::<SyncReportDto>(v["report"].clone())
                    .map_err(|e| e.to_string())
            });
            pending.try_set(None);
            if busy.try_set(false).is_none() {
                // A cancelled batch can still have earlier completed sessions.
                on_done.run(());
                rescan.set(false);
                result.set(Some(response));
            }
        });
    };
    let sample = move || {
        if provider.get_untracked().via_binding {
            let scenes = bindings.with_untracked(|bs| {
                bs.iter()
                    .find(|b| b.harness == provider.get_untracked().provider)
                    .map(|b| b.scenes.clone())
                    .unwrap_or_default()
            });
            if scenes.iter().any(|s| s == "coding") {
                return release_example(lang.get_untracked()).to_owned();
            }
            if scenes.iter().any(|s| s == "life-admin") {
                return t("我出差订车票时一向选直达，换乘的话至少留四十分钟。帮我看看明早的车次。","For work trips, I prefer direct trains and need at least forty minutes for connections. Check tomorrow morning's schedule.").to_owned();
            }
            return t(
                "我一向喜欢先看结论，再读细节。今天帮我排个版。",
                "I always prefer conclusions before details. Help me format this page today.",
            )
            .to_owned();
        }
        t("我出差订车票时一向选直达，换乘的话至少留四十分钟。团队以后每次发布前都要验证备份，并指定复核人。今天先帮我把周报排个版。","When I travel I prefer direct trains and need forty minutes between connections. For every release, verify the backup and assign a reviewer. Format today's report for me.").to_owned()
    };
    if opened_from_tool {
        input.set(sample());
    }
    let change_target = move |target: String| {
        if busy.get_untracked() || confirm.get_untracked() {
            return;
        }
        let example = input.get_untracked() == sample();
        via.set(target);
        source.set(String::new());
        rescan.set(false);
        max_sessions.set(None);
        check_again.set(true);
        trial.set(true);
        preview.set(None);
        note.set(None);
        result.set(None);
        if example || input.get_untracked().is_empty() {
            input.set(sample());
        }
    };
    let try_text = move || {
        if busy.get_untracked() || input.get_untracked().trim().is_empty() {
            return;
        }
        just_queued.set(false);
        let mut data = delivery(false);
        data["text"] = json!(input.get_untracked());
        busy.set(true);
        note.set(None);
        preview.set(None);
        spawn_local(async move {
            let response = ux::post("/api/distill/preview", data)
                .await
                .and_then(|v| serde_json::from_value::<Preview>(v).map_err(|e| e.to_string()));
            pending.try_set(None);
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
                        just_queued.set(count > 0);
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
            <Show when=move||(!demo.get() || demo_tools.get()) && (!connected().is_empty() || provider.get().via_binding)>
                <div class="pc-dispatch">
                    <div class="pc-dispatch-line" role="group" aria-label=move||t("本次提炼工具","Tool for this run")>
                        <strong>{move||t("本次交给","Distill with")}</strong>
                        <div class="pc-executors">
                            <Show when=move||saved.get().enabled&&!saved.get().via_binding>
                                <button class="pc-executor" data-via="" class:selected=move||via.get().is_empty()
                                    aria-pressed=move||via.get().is_empty().to_string() disabled=move||busy.get()||confirm.get()
                                    on:click=move |_|change_target(String::new())>
                                    {move||t("默认","Default")}" · "{move||if saved.get().cli(){provider_name(&saved.get().provider).to_owned()}else{saved.get().model}}
                                </button>
                            </Show>
                            {NATIVE_TOOLS.into_iter().map(|id|view!{
                                <Show when=move||connected().iter().any(|b|b.harness==id)>
                                    <button class="pc-executor" data-via=id class:selected=move||provider.get().via_binding&&provider.get().provider==id
                                        aria-pressed=move||(provider.get().via_binding&&provider.get().provider==id).to_string() disabled=move||busy.get()||confirm.get()
                                        on:click=move |_|change_target(if uses_default(id){String::new()}else{id.into()})>
                                        <span aria-hidden="true" class="pc-tool-initial">{match id{"codex"=>"X","antigravity"=>"A",_=>"C"}}</span>{provider_name(id)}
                                        {move||uses_default(id).then(||t(" · 默认"," · Default"))}
                                    </button>
                                </Show>
                            }).collect_view()}
                        </div>
                    </div>
                    <Show when=move||provider.get().via_binding>
                        <div class="pc-dispatch-line pc-dispatch-meta">
                            <span>{move||if via.get().is_empty(){t("跟随挂载","Uses connection")}else{t("仅本次 · 不修改默认设置","This run only · defaults unchanged")}}</span>
                            <span class="pc-binding-info">{move||crate::scenes::names(scenes,&scope_names(),lang.get())}</span>
                            <Show when=move||!provider.get().cli_model.is_empty()>
                                <span class="pill">{move||provider.get().display()}</span>
                            </Show>
                            <Show when=move||via.get().is_empty()&&provider.get().semantic_review>
                                <span class="pill">{move||t("已启用二次复核","Second review enabled")}</span>
                            </Show>
                            <Show when=move||!via.get().is_empty()>
                                <label class="row-start"><input type="checkbox" class="checkbox-input" id="via-review" disabled=move||busy.get()||confirm.get()
                                    prop:checked=move||check_again.get() on:change=move|ev|{check_again.set(event_target_checked(&ev));preview.set(None);note.set(None);}/>
                                    {move||t("有建议时再复核一次","Verify in a second call")}
                                </label>
                            </Show>
                        </div>
                        <p class="subtle">{move||t("使用工具自己的登录，在独立任务里处理。内容会发给它的模型服务，可能消耗额度。","Uses the tool’s own login for a separate task. Its model service receives the content and may charge for usage.")}
                            {move||(provider.get().provider=="antigravity").then(||t(" Antigravity 可能保留此任务的记录。"," Antigravity may retain this task."))}
                        </p>
                        <Show when=move||missing()>
                            <div class="feedback error">{move||if disconnected(){t("工具已断开，请重新接入或选择其他工具。","Tool disconnected. Reconnect or choose another tool.")}
                                else{t("还没找到命令行工具。请安装并登录后刷新，再测试连接。","CLI not detected. Install it, sign in, refresh and test the connection.")}}</div>
                        </Show>
                    </Show>
                </div>
            </Show>
            {move || if demo.get() && !demo_tools.get(){
                view!{<p class="muted">{t("预置的审核示例，未调用模型。","Prepared suggestions for this walkthrough. No model was called.")}</p>}.into_any()
            } else if demo_tools.get() {
                view!{
                    <Show when=move||!trial.get()>
                        <p class="subtle">{move||t("选择上方工具，即可预览要发送的文字。","Choose a tool above to preview the passage.")}</p>
                    </Show>
                }.into_any()
            } else if !provider.get().enabled {
                view!{<div class="card distill-intro">
                    <div><strong>{t("选一个模型，先试一段文字","Choose a model and try a passage")}</strong>
                    <p class="muted">{t("可直接选择已挂载的 Codex、Claude Code、Antigravity，或在设置里接入模型 API。","Choose a connected Codex, Claude Code or Antigravity tool, or configure a model API.")}</p></div>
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
                            <button class="btn ghost sm" disabled=move||busy.get() on:click=move |_|on_settings.run(())>{if provider.get().via_binding{t("提炼设置","Settings").to_string()}else{provider.get().display()}}</button>
                        </div>
                        <Show when=move||!trial.get()>
                            <div class="sync-controls">
                                <label class="pc-source-field">
                                <Show when=move||provider.get().via_binding><span class="subtle">{move||t("会话来源","Source")}</span></Show>
                                <select id="sync-source" aria-label=move||t("会话来源","Session source") disabled=move||busy.get()||confirm.get()
                                    prop:value=source_id on:change=move|ev|{source.set(event_target_value(&ev));result.set(None);}>
                                    <option value="" selected=move||source_id().is_empty()>{move||if sources.get().is_empty(){t("未发现会话来源","No sources found")}else if provider.get().via_binding{t("选择一个来源","Select one source")}else{t("全部会话来源","All session sources")}}</option>
                                    <For each=move||sources.get() key=|(id,_)|id.clone() children=move|(id,name)|view!{<option value=id.clone() selected=move||source_id()==id>{name}</option>} />
                                </select>
                                </label>
                                <select id="via-limit" aria-label=move||t("每个来源的会话范围","Sessions per source")
                                    disabled=move||busy.get()||confirm.get() prop:value=move||max_sessions.get().map_or_else(||"all".to_owned(),|n|n.to_string())
                                    on:change=move|ev|{
                                        let value=event_target_value(&ev);
                                        max_sessions.set((value!="all").then(||value.parse().unwrap_or(1)));
                                        result.set(None);
                                    }>
                                    <option value="all">{move||t("全部会话","All sessions")}</option>
                                    <option value="1">{move||t("最近 1 个","Latest 1")}</option>
                                    <option value="5">{move||t("最多 5 个","Up to 5")}</option>
                                    <option value="20">{move||t("最多 20 个","Up to 20")}</option>
                                </select>
                                <label class="row-start muted"><input type="checkbox" id="sync-rescan" prop:checked=move||rescan.get() disabled=move||busy.get()||confirm.get()
                                    on:change=move|ev|{rescan.set(event_target_checked(&ev));result.set(None);} />{move||t("重新提炼已处理的内容","Reprocess existing messages")}</label>
                                <button class="btn sm" disabled=move||busy.get()||confirm.get()||missing()||chosen().is_empty()
                                    on:click=move |_|{result.set(None);confirm.set(true);}>{move||t("模型提炼","Distill sessions")}</button>
                            </div>
                            <div class="subtle">{move||if rescan.get(){
                                t("将重新发送所选范围内的历史消息，保留已有审核决定。","Sends the selected history again. Existing review decisions are kept.")
                            }else{
                                t("首次分批补齐历史，以后只提炼新增内容。仅将有原话依据、下次仍能用到的建议送审。","Backfill history in batches, then process new messages only. Only reusable suggestions with original evidence go to review.")
                            }}</div>
                        </Show>
                    </div>
                }.into_any()
            }}
            <Show when=move||trial.get() && (!demo.get() || demo_tools.get()) && provider.get().enabled>
                <div class="card passage">
                    <label class="field-label" for="passage-input">{move||t("只发送下方文字和场景说明，不读取历史会话。请勿填写秘密。","Only this passage and scene descriptions will be sent. No session history. Keep secrets out.")}</label>
                    <textarea id="passage-input" rows="3" disabled=move||busy.get() prop:value=move||input.get() on:input=move|ev|{input.set(event_target_value(&ev));preview.set(None);note.set(None);} />
                    <div class="row">
                        <span class="subtle mono">{move||if provider.get().via_binding{
                            t("预览内容不会自动保存","Preview only · no automatic save").to_owned()
                        }else{provider.get().display()}}</span>
                        <div class="row-start">
                            <button class="btn ghost sm" disabled=move||busy.get() on:click=move |_|{input.set(sample());preview.set(None);note.set(None);}>{move||t("换回示例","Use example")}</button>
                            <button class="btn sm" disabled=move||busy.get()||missing()||input.get().trim().is_empty() on:click=move |_|try_text()>{move||if busy.get(){t("处理中…","Working…")}else{t("发送并预览","Send and preview")}}</button>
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
                                            <span class="pill accent">{if c.skill_name.is_some(){"Skill"}else if c.kind=="methodology"{t("规则","Rule")}else{t("偏好","Preference")}}</span>
                                            <strong>{c.title}</strong><span class="pill">{crate::scenes::display_names(&c.scenes)}</span></label>
                                        <p>{c.body}</p>
                                        {c.guidance.reviewed.then(||view!{<span class="pill ok">{t("模型已复核","Model reviewed")}</span>})}
                                        {c.guidance.project.as_ref().map(|_|view!{<span class="pill accent">{t("待确认项目范围","Check project scope in review")}</span>})}
                                        {(!c.guidance.trigger.is_empty()).then(||view!{<div class="subtle">{t("适用于","Use when")} " · " {c.guidance.trigger}</div>})}
                                        {(!c.guidance.except.is_empty()).then(||view!{<div class="subtle">{t("例外","Except")} " · " {c.guidance.except}</div>})}
                                        <blockquote><span>{t("原话","Evidence")}</span>{c.source_quote}</blockquote>
                                        {(c.kind=="memory" && c.skill_name.is_none() && !demo.get()).then(||view!{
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
                        Ok(s)=>view!{<div role="status" class="row feedback ok"><span>{s}</span>
                            <Show when=move||just_queued.get()><button class="btn secondary sm" on:click=move|_|{
                                trial.set(false);note.set(None);just_queued.set(false);
                            }>{move||t("去审核","Review now")}</button></Show>
                        </div>}.into_any(),
                        Err(e)=>view!{<p role="alert" class="feedback error">{ux::model_problem(&e,lang.get())}</p>}.into_any()
                    })}
                </div>
            </Show>
            <Show when=move||confirm.get()>
                <div class="sync-report">
                    <strong>{move||t("确认发送用户消息","Confirm sending user messages")}</strong>
                    <div>{move||t("会话来自 ","Source · ")}{move||chosen().into_iter().map(|(_,n)|n).collect::<Vec<_>>().join(" · ")}
                    {move||t("　交给 ","　Send to · ")}{move||provider.get().display()}</div>
                    <Show when=move||provider.get().via_binding&&source_id()!=provider.get().provider>
                        <div class="feedback error">{move||t("你选择了另一个工具的会话。确认有权共享后再发送。","This sends messages from a different tool. Verify you can share them first.")}</div>
                    </Show>
                    <p>{move||match (max_sessions.get(),lang.get()) {
                        (Some(n),Lang::Zh)=>format!("每个来源最多处理 {n} 个会话。"),
                        (Some(n),_)=>format!("Up to {n} sessions per source. "),
                        (None,_)=>t("范围为所选来源的全部会话。","All sessions from the selected sources. ").to_owned(),
                    }}{move||if rescan.get(){
                        t("将重新发送历史内容。","Existing messages will be sent again. ")
                    }else{
                        t("首次分批补齐历史，之后只发送新增消息。旧版记录或被改写的会话可能需要重新处理。","History is processed in batches, then only new messages are sent. Legacy or rewritten sessions may be processed again. ")
                    }}{move||t("历史越多，模型用量越大。可中途停止，下次从已完成的部分继续。","Larger histories use more model calls. Stop and resume from saved progress.")}</p>
                    <p>{move||t("发送用户原话和场景说明，跳过助手回复和检测到的密钥。若开启流程学习，还会发送允许的命令步骤和状态。建议和引用的原话将以明文存入本地收件箱。","Sends user messages and scene descriptions, plus approved command labels and outcomes if workflow learning is on. Assistant replies and detected secrets are skipped. Suggestions and quotes are saved locally as plaintext.")}</p>
                    <div class="row-start">
                        <button class="btn sm" on:click=move |_|run()>{move||t("确认发送并提炼","Send and distill")}</button>
                        <button class="btn ghost sm" data-dismiss="" on:click=move |_|confirm.set(false)>{move||t("取消","Cancel")}</button>
                    </div>
                </div>
            </Show>
            <div role="status" aria-live="polite">
                <Show when=move||busy.get()>
                    <div class="sync-report pc-call-progress">
                        <span>{move||if pending.get().is_some(){
                            let step=if stopping.get(){t("正在停止…","Stopping…")}else{match phase.get().as_str(){
                                "extracting"=>t("正在提炼…","Extracting suggestions…"),
                                "verifying"=>t("正在复核原话…","Verifying evidence…"),
                                _=>t("正在启动工具…","Starting the tool…"),
                            }};
                            let c=counts.get();
                            let progress=if c.total==0{String::new()}else if lang.get()==Lang::Zh{
                                format!(" · 来源文件 {}/{} · 已完成 {} · 失败 {}",c.current,c.total,c.completed,c.failed)
                            }else{
                                format!(" · File {}/{} · {} completed · {} failed",c.current,c.total,c.completed,c.failed)
                            };
                            format!("{} · {step}  {} {}{progress}",provider.get().display(),elapsed.get(),t("秒","s"))
                        }else{t("正在处理，请稍候…","Working…").to_string()}}</span>
                        <Show when=move||pending.get().is_some()>
                            <button class="btn ghost sm" disabled=move||stopping.get()||phase.get().is_empty() on:click=move |_|cancel()>{move||t("停止提炼","Stop")}</button>
                        </Show>
                    </div>
                </Show>
                {move||result.get().map(|outcome|match outcome{
                    Err(e)=>view!{<div class="sync-report sync-error">{ux::model_problem(&e,lang.get())}</div>}.into_any(),
                    Ok(rep)=>{
                        let count=rep.sessions_scanned;
                        let summary=if count==0 && rep.workflows_processed==0 {
                            t("没有新的有效会话。","No new readable sessions.").to_owned()
                        } else if lang.get()==Lang::Zh{
                            format!("扫描 {count} 个会话 · 完成 {} · 无新增 {} · 失败 {} · 新增 {} 条待审",rep.llm_succeeded_sessions,rep.skipped_sessions,rep.llm_failed_sessions,rep.candidates_queued)
                        }else{
                            format!("Scanned {count} sessions · {} completed · {} without new messages · {} failed · {} new suggestions",rep.llm_succeeded_sessions,rep.skipped_sessions,rep.llm_failed_sessions,rep.candidates_queued)
                        };
                        view!{<div class="sync-report">{summary}
                            {(count>0).then(||view!{<div class="subtle">
                                {t("用户消息","User messages")} " " {rep.messages_sent} " · " {t("分段","Batches")} " " {rep.message_batches}
                                " · " {t("脱敏","Redactions")} " " {rep.secrets_scrubbed} " · " {t("重复","Duplicates")} " " {rep.duplicates_skipped}
                                " · " {t("未采纳","Filtered")} " " {rep.filtered} " · " {t("校验失败","Invalid")} " " {rep.rejected}
                            </div>})}
                            {(rep.workflows_processed>0).then(||view!{<div>{t("操作流程","Workflows")} " " {rep.workflows_processed}</div>})}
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
