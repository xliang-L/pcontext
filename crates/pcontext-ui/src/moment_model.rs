//! Owner-controlled input, disclosure preview and model suggestions.
//! No request runs when this panel opens, even with a configured default.
use super::*;

#[derive(Clone, Deserialize)]
struct Output {
    preview_id: String,
    suggestions: Vec<Row>,
    rejected: usize,
}
#[derive(Clone, Deserialize)]
struct LocalPassage {
    messages: Vec<String>,
}
#[derive(Clone)]
struct Envelope {
    body: Value,
    receiver: String,
    passage: String,
    memories: Vec<Row>,
    id: Option<String>,
    native: bool,
}

#[derive(Clone, Copy)]
struct Form {
    d: Desk,
    recap: bool,
    via: RwSignal<String>,
    text: RwSignal<String>,
    selected: RwSignal<BTreeSet<String>>,
    search: RwSignal<String>,
    envelope: RwSignal<Option<Envelope>>,
    out: RwSignal<Option<Output>>,
    busy: RwSignal<bool>,
    error: RwSignal<String>,
    consent: RwSignal<bool>,
    phase: RwSignal<String>,
    seconds: RwSignal<u32>,
    job: RwSignal<Option<String>>,
    stopping: RwSignal<bool>,
}
impl Form {
    fn t(self, a: &'static str, b: &'static str) -> &'static str {
        self.d.t(a, b)
    }
    fn close(self) {
        if !self.busy.get_untracked() {
            self.d.ai.set(None);
        }
    }
    fn config(self) -> DistillSettingsDto {
        let mut model = self.d.saved.get();
        let via = self.via.get();
        if !via.is_empty() {
            if !model.enabled || model.provider != via {
                model.cli_model.clear();
            }
            model.provider = via;
            model.via_binding = true;
            model.semantic_review = true;
            model.enabled = true;
        }
        model
    }
    fn active_tools(self) -> Vec<String> {
        if self.d.demo.get() && self.d.saved.get().enabled {
            return vec![];
        }
        self.d.bindings.with(|list| {
            NATIVE_TOOLS
                .into_iter()
                .filter(|id| list.iter().any(|b| b.enabled && b.harness == *id))
                .map(str::to_string)
                .collect()
        })
    }
    fn usable(self) -> bool {
        let model = self.config();
        model.enabled
            && (!model.via_binding || self.active_tools().contains(&model.provider))
            && (!model.cli()
                || self
                    .d
                    .installed
                    .with(|s| s.get(&model.provider) == Some(&true)))
    }
    fn chosen(self) -> Vec<Row> {
        let ids = self.selected.get();
        self.d.library.with(|l| {
            l.moments
                .iter()
                .filter(|m| !m.pending && m.body.kind != "recap" && ids.contains(&m.id))
                .cloned()
                .collect()
        })
    }
    fn missing_scope(self) -> bool {
        if !self.recap {
            return false;
        }
        let model = self.config();
        model.cli()
            && self.d.budgets.with(|budgets| {
                self.chosen().iter().any(|row| {
                    budgets
                        .get(&model.provider)
                        .and_then(|b| b.vault_scope.get(&row.scene))
                        .is_none_or(|policy| policy != "ask-each-time")
                })
            })
    }
    fn review(self) {
        if !self.usable() || self.missing_scope() || self.busy.get_untracked() {
            return;
        }
        let model = self.config();
        let via = self.via.get_untracked();
        let memories = self.chosen();
        let passage = self.text.get_untracked().trim().to_string();
        self.error.set(String::new());
        if self.recap {
            if memories.is_empty() || memories.len() > 20 {
                self.error.set(
                    self.t("请选择 1 至 20 条经历。", "Choose 1–20 memories.")
                        .to_owned(),
                );
                return;
            }
        } else if passage.is_empty() || passage.len() > 24000 {
            self.error.set(
                self.t(
                    "请提供 1 到 24,000 字节的文字。",
                    "Enter up to 24,000 bytes.",
                )
                .to_owned(),
            );
            return;
        }
        let stamp = self.d.bindings.with_untracked(|list| {
            list.iter()
                .find(|b| b.harness == model.provider && b.enabled)
                .and_then(|b| b.last_projected_at.clone())
        });
        let id = window().crypto().ok().map(|c| c.random_uuid());
        let body = json!({
            "expected_endpoint":model.endpoint(),"expected_model":model.active_model(),
            "expected_binding_at":stamp,"expected_review":model.semantic_review,
            "job_id":id,"via":(!via.is_empty()).then_some(via),
            "records":memories.iter().map(Row::reference).collect::<Vec<_>>(),"passage":passage
        });
        self.consent.set(false);
        self.envelope.set(Some(Envelope {
            body,
            receiver: model.display(),
            passage,
            memories,
            id,
            native: model.cli(),
        }));
    }
    fn send(self) {
        let Some(mut env) = self.envelope.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() || (self.recap && !self.consent.get_untracked()) {
            return;
        }
        env.body["confirmed"] = json!(true);
        self.error.set(String::new());
        self.seconds.set(0);
        self.stopping.set(false);
        self.phase.set(String::new());
        self.job.set(env.id);
        self.busy.set(true);
        self.d.saved_ai.set(HashSet::new());
        spawn_local(async move {
            let result = ux::post("/api/moments/generate", env.body)
                .await
                .and_then(|v| serde_json::from_value::<Output>(v).map_err(|e| e.to_string()));
            self.job.try_set(None);
            if self.busy.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(answer) => {
                    self.out.set(Some(answer));
                    self.envelope.set(None);
                }
                Err(e) => self
                    .error
                    .set(ux::model_problem(&e, self.d.lang.get_untracked())),
            }
        });
    }
    fn edit(self, i: usize) {
        let Some(answer) = self.out.get_untracked() else {
            return;
        };
        let Some(mut row) = answer.suggestions.get(i).cloned() else {
            return;
        };
        row.scene = self.d.default_scene();
        row.policy = "deny".to_owned();
        self.d.edit.set(Some(Edit {
            row,
            preview: Some((answer.preview_id, i)),
        }));
    }
    fn inputs(self) {
        self.out.set(None);
        self.envelope.set(None);
        self.consent.set(false);
        self.error.set(String::new());
    }
}

#[component]
pub(super) fn Generate(d: Desk) -> impl IntoView {
    let recap = d.ai.get_untracked().unwrap_or(false);
    let via = if d.saved.get_untracked().enabled {
        String::new()
    } else {
        let installed = d.installed.get_untracked();
        let connected = d.bindings.get_untracked();
        NATIVE_TOOLS
            .iter()
            .find(|id| {
                installed.get(**id) == Some(&true)
                    && connected.iter().any(|b| b.enabled && b.harness == **id)
            })
            .map(|s| s.to_string())
            .unwrap_or_default()
    };
    let f = Form {
        d,
        recap,
        via: RwSignal::new(via),
        text: RwSignal::new(String::new()),
        selected: RwSignal::new(BTreeSet::new()),
        search: RwSignal::new(d.query.get_untracked()),
        envelope: RwSignal::new(None),
        out: RwSignal::new(None),
        busy: RwSignal::new(false),
        error: RwSignal::new(String::new()),
        consent: RwSignal::new(false),
        phase: RwSignal::new(String::new()),
        seconds: RwSignal::new(0),
        job: RwSignal::new(None),
        stopping: RwSignal::new(false),
    };
    let t = move |a, b| d.t(a, b);
    Effect::new(move |_| {
        if !f.busy.get() {
            return;
        }
        let started = js_sys::Date::now();
        if let Ok(timer) = set_interval_with_handle(
            move || {
                f.seconds
                    .try_set(((js_sys::Date::now() - started) / 1000.) as u32);
                if let Some(job) = f.job.try_get_untracked().flatten() {
                    spawn_local(async move {
                        if let Ok(reply) =
                            ux::post("/api/distill/status", json!({"job_id":job})).await
                        {
                            if f.job.try_get_untracked().flatten().as_ref() == Some(&job) {
                                if let Some(phase) = reply["phase"].as_str() {
                                    f.phase.try_set(phase.to_owned());
                                }
                            }
                        }
                    })
                }
            },
            std::time::Duration::from_secs(1),
        ) {
            on_cleanup(move || timer.clear());
        }
    });
    on_cleanup(move || {
        if let Some(id) = f.job.try_get_untracked().flatten() {
            spawn_local(async move {
                let _ = ux::post("/api/distill/cancel", json!({"job_id":id})).await;
            })
        }
    });
    view! {
        <div class="modal-backdrop life-overlay life-model" on:click:capture=move |ev|{if ev.target()==ev.current_target(){f.close()}}>
            <div class="modal-panel" role="dialog" aria-modal="true" aria-label=move||t("整理个人记忆","Organize memories")>
                <div class="modal-header">
                    <h3>{move||if recap{t("生成回顾","Create recap")}else{t("从文字中提炼经历","Extract experiences from text")}}</h3>
                    <button class="btn ghost sm" disabled=move||f.busy.get() aria-label=move||t("关闭提炼","Close extraction") on:click=move |_|f.close()>"×"</button>
                </div>
                <Show when=move||f.out.with(Option::is_none)&&f.envelope.with(Option::is_none)>
                    <div class="life-compose">
                        {if recap{view!{<SelectMemories f=f/>}.into_any()}else{view!{<Passage f=f/>}.into_any()}}
                        <div class="life-provider">
                            <strong>{move||t("本次交给","Process with")}</strong>
                            <div class="row-start">
                                <Show when=move||d.saved.get().enabled>
                                    <button class="btn secondary sm" class:chosen=move||f.via.get().is_empty() data-moment-via=""
                                        on:click=move |_|f.via.set(String::new())>{move||d.saved.get().display()}</button>
                                </Show>
                                {move||f.active_tools().into_iter().filter(|id|!d.saved.with(|s|s.enabled&&s.via_binding&&s.provider==*id)).map(|id|{
                                    let name=provider_name(&id);let key=id.clone();let value=id.clone();
                                    let found=d.installed.with(|m|m.get(&id)==Some(&true));
                                    view!{<button class="btn secondary sm" class:chosen=move||f.via.get()==key data-moment-via=id.clone()
                                        disabled=!found on:click=move |_|f.via.set(value.clone())>{name}
                                        {(!found).then(||t(" · 未检测到命令"," · CLI not found"))}</button>}
                                }).collect_view()}
                                <Show when=move||!d.demo.get()>
                                    <button class="btn ghost sm" on:click=move |_|d.settings.run(())>{move||t("提炼设置","Model settings")}</button>
                                </Show>
                            </div>
                            <Show when=move||!f.usable()><p class="feedback error">
                                {move||t("请先选择一个已挂载并登录的客户端，或在设置中启用模型 API。","Choose a connected, signed-in client or enable a model API in Settings.")}
                            </p></Show>
                            <Show when=move||f.usable()&&f.missing_scope()>
                                <p class="feedback error" role="alert">{move||t("所选记忆中有未授权的场景。请换用已授权的工具，或在「工具与挂载」为该工具和相应场景开启逐次申请。","Some selected scenes do not allow requests from this tool. Choose another tool or allow requests for those scenes under Connections.")}</p>
                            </Show>
                            <p class="subtle">{move||t("模型整理后会再核查一次。只发送确认的文字，照片、文件名和定位元数据保留在本机。","A second model call checks the result. Only confirmed text is sent. Photos, filenames and GPS metadata stay local.")}</p>
                        </div>
                        <div class="row life-modal-actions">
                            <button class="btn secondary sm" on:click=move |_|f.close()>{move||t("取消","Cancel")}</button>
                            <button class="btn sm" id="life-review-input" disabled=move||{!f.usable()||f.missing_scope()||if recap{f.selected.with(BTreeSet::is_empty)}else{f.text.with(|s|s.trim().is_empty())}} on:click=move |_|f.review()>
                                {move||t("检查发送内容","Check what will be sent")}</button>
                        </div>
                    </div>
                </Show>
                <Show when=move||f.envelope.with(Option::is_some)&&!f.busy.get()>
                    {move||f.envelope.get().map(|env|view!{
                        <div class="life-review-input">
                            <strong>{t("接收方","Recipient")}" · "{env.receiver.clone()}</strong>
                            <p class="muted">{if env.native{t("使用该工具自己的账户和模型服务，可能消耗额度。工具可能保留任务记录。","Uses this client's account and quota. The provider or client may retain records.")}
                                else{t("选中的文字会交给这个模型服务。请检查内容和地址。","Check the text and endpoint before sending it to this model service.")}}</p>
                            <div class="life-send-preview">
                                {if recap{
                                    env.memories.into_iter().enumerate().map(|(i,r)|view!{
                                        <div class="life-proof"><strong>{format!("{}. {}",i+1,r.body.title)}</strong>
                                            <small>{r.body.date}"  "{r.body.place}"  "{r.body.people}</small><p>{r.body.story}</p></div>
                                    }).collect_view().into_any()
                                }else{view!{<p>{env.passage}</p>}.into_any()}}
                            </div>
                            {recap.then(||view!{
                                <label class="life-check life-consent"><input id="life-consent" type="checkbox" prop:checked=move||f.consent.get()
                                    on:change=move|e|f.consent.set(event_target_checked(&e))/>
                                    {t("仅本次将上面列出的文字交给该模型，包括我选择的私人记录。不会更改 Agent 权限。","I authorize sending the text above, including any private entries I selected, for this recap only. Agent permissions stay unchanged.")}
                                </label>
                            })}
                            <div class="row life-modal-actions">
                                <button class="btn secondary sm" on:click=move |_|f.inputs()>{t("返回修改","Back")}</button>
                                <button class="btn sm" id="life-confirm-send" disabled=move||recap&&!f.consent.get() on:click=move |_|f.send()>
                                    {if recap{t("发送并生成回顾","Send and create recap")}else{t("发送并提炼","Send and extract")}}</button>
                            </div>
                        </div>
                    })}
                </Show>
                <Show when=move||f.busy.get()>
                    <div class="life-working" role="status">
                        <span class="life-spinner"></span>
                        <strong>{move||if f.stopping.get(){t("正在停止","Stopping")}else if f.phase.get()=="verifying"{t("核对事实和出处","Checking facts and sources")}else if recap{t("正在整理回顾","Creating recap")}else{t("正在提炼经历","Extracting experiences")}}</strong>
                        <span class="muted">{move||f.seconds.get()}{move||t(" 秒"," s")}</span>
                        <Show when=move||f.job.with(Option::is_some)>
                            <button class="btn secondary sm" disabled=move||f.stopping.get() on:click=move |_|{
                                f.stopping.set(true);
                                let job=f.job.get_untracked();
                                spawn_local(async move{
                                    let result=ux::post("/api/distill/cancel",json!({"job_id":job})).await;
                                    if result.is_ok_and(|v|v["cancelled"]==true) {
                                        if f.job.try_get_untracked().flatten()==job && f.busy.try_get_untracked()==Some(true) {
                                            f.d.tell(t("已停止后续处理。已经发出的内容无法撤回。","Stopped further processing. Already sent text cannot be recalled."));
                                            f.d.ai.try_set(None);
                                        }
                                    } else {f.stopping.try_set(false);}
                                });
                            }>{move||t("停止提炼","Stop")}</button>
                        </Show>
                    </div>
                </Show>
                <Show when=move||f.out.with(Option::is_some)>
                    {move||f.out.get().map(|result|{
                        let total=result.suggestions.len();
                        view!{
                            <p class="muted">{if total==0 {t("没有可确认的个人经历。未写入任何内容。","No verified experiences were found. Nothing was saved.")}
                                else{t("预览不会自动保存。请核对细节和来源，再决定是否收藏。","Check details and sources. Previews are not saved automatically.")}}</p>
                            {(result.rejected>0).then(||view!{<p class="subtle">{t("未通过核查","Filtered out")}" · "{result.rejected}</p>})}
                            {result.suggestions.into_iter().enumerate().map(|(i,r)|{
                                let done=move||d.saved_ai.with(|s|s.contains(&i));
                                let source=r.origin.clone();
                                view!{
                                    <div class="life-proposal">
                                        <div class="row"><strong>{r.body.title.clone()}</strong><span class="pill ok">{t("模型已复核","Model reviewed")}</span></div>
                                        <div class="life-meta">{r.display_date(d.lang.get())}"  "{r.body.place.clone()}"  "{r.body.people.clone()}</div>
                                        <div class="life-prose">{r.body.story.clone()}</div>
                                        {(!source.quote.is_empty()).then(||view!{<blockquote>{source.quote}</blockquote>})}
                                        {(!source.references.is_empty()).then(||view!{
                                            <div class="life-refs">{source.references.iter().enumerate().map(|(n,id)|view!{
                                                <span>{format!("〔{}〕{}",n+1,d.row(id).map(|r|r.body.title).unwrap_or_default())}</span>
                                            }).collect_view()}</div>
                                        })}
                                        <div class="row"><span class="subtle">{source.model}</span>
                                            <button class="btn secondary sm" disabled=done on:click=move |_|f.edit(i)>
                                                {move||if done(){t("已保存","Saved")}else if recap{t("核对并保存","Review and save")}else{t("编辑并配图","Edit and add photos")}}</button>
                                        </div>
                                    </div>
                                }
                            }).collect_view()}
                            <div class="row life-modal-actions"><button class="btn secondary sm" on:click=move |_|f.inputs()>{t("重新选择","Start over")}</button>
                                <button class="btn sm" on:click=move |_|f.close()>{t("完成","Done")}</button>
                            </div>
                        }
                    })}
                </Show>
                <Show when=move||!f.error.get().is_empty()><p class="feedback error" role="alert">{move||f.error.get()}</p></Show>
            </div>
        </div>
    }
}

#[component]
fn Passage(f: Form) -> impl IntoView {
    let d = f.d;
    let t = move |a, b| f.t(a, b);
    let sample = move || {
        t("2025年4月7日，我和小林在大理看了日出，还拍了一张洱海的照片。明年我想去瑞士。以后汇报先写结论。","On April 7, 2025, Lin and I watched the sunrise in Dali. I took a photograph of Erhai Lake. I hope to visit Switzerland next year. Start every report with the conclusion.")
    };
    if d.demo.get_untracked() && f.text.get_untracked().is_empty() {
        f.text.set(sample().into());
    }
    let source = RwSignal::new(String::new());
    let local = RwSignal::new(None::<Vec<LocalPassage>>);
    let reading = RwSignal::new(false);
    let checked = RwSignal::new(BTreeSet::<(usize, usize)>::new());
    let load = move || {
        let id = source.get_untracked();
        if id.is_empty() || reading.get_untracked() {
            return;
        }
        reading.set(true);
        local.set(None);
        f.error.set(String::new());
        checked.set(BTreeSet::new());
        spawn_local(async move {
            let response = ux::post("/api/moments/passages", json!({"harness":id}))
                .await
                .and_then(|v| {
                    serde_json::from_value::<Vec<LocalPassage>>(v["sessions"].clone())
                        .map_err(|e| e.to_string())
                });
            if reading.try_set(false).is_some() {
                return;
            }
            match response {
                Ok(rows) => local.set(Some(rows)),
                Err(e) => f.error.set(ux::model_problem(&e, d.lang.get_untracked())),
            }
        });
    };
    view! {
        <p class="muted">{move||t("只整理亲身经历。计划、转述、工作指令会交给模型辨别并排除。","The model looks for experiences you lived through and checks for plans, secondhand stories and work requests.")}</p>
        <Show when=move||!d.demo.get()>
            <details class="life-passage-picker">
                <summary>{move||t("从已挂载工具的会话中选取原话","Choose messages from a connected tool")}</summary>
                <p class="subtle">{move||t("按需在本机读取最近 8 个会话，仅展示用户消息。选择后可删减，确认前不发送。","Read up to 8 recent sessions locally. Only user messages are shown. You can edit your selection before sending.")}</p>
                <div class="row-start">
                    <select id="life-source" disabled=move||reading.get() prop:value=source on:change=move|ev|{source.set(event_target_value(&ev));local.set(None);checked.set(BTreeSet::new());}>
                        <option value="">{move||t("选择会话来源","Select source")}</option>
                        {move||d.sources.get().into_iter().filter(|(id,_)|d.bindings.with(|list|list.iter().any(|b|b.enabled&&b.harness==*id)))
                            .map(|(id,label)|view!{<option value=id>{label}</option>}).collect_view()}
                    </select>
                    <button class="btn secondary sm" disabled=move||reading.get()||source.with(String::is_empty) on:click=move |_|load()>{move||t("本机读取","Read locally")}</button>
                </div>
                {move||local.get().map(|sessions|{
                    let empty=sessions.is_empty();
                    view!{
                        {empty.then(||view!{<p>{t("没有可读取的用户消息。","No readable user messages.")}</p>})}
                        <div class="life-list">
                            {sessions.into_iter().enumerate().map(|(i,part)|view!{
                                <strong>{t("会话","Session")}" "{i+1}</strong>
                                {part.messages.into_iter().enumerate().map(|(j,text)|view!{
                                    <label class="life-check"><input type="checkbox" prop:checked=move||checked.with(|s|s.contains(&(i,j)))
                                        on:change=move|ev|checked.update(|s|{if event_target_checked(&ev){s.insert((i,j));}else{s.remove(&(i,j));}})/>
                                        <span>{text}</span>
                                    </label>
                                }).collect_view()}
                            }).collect_view()}
                        </div>
                        {(!empty).then(||view!{
                            <button class="btn secondary sm" disabled=move||checked.with(BTreeSet::is_empty) on:click=move |_|{
                                let messages=local.get_untracked().unwrap_or_default();
                                let text=checked.get_untracked().iter().filter_map(|&(i,j)|messages.get(i)?.messages.get(j).cloned()).collect::<Vec<_>>().join("\n");
                                f.text.set(text);local.set(None);ux::focus("life-passage");
                            }>{move||t("用勾选的原话替换下方文字","Replace passage with selection")}</button>
                        })}
                    }
                })}
            </details>
        </Show>
        <div class="row"><strong>{move||t("一段原话或日记","Passage or journal entry")}</strong>
            <button class="btn ghost sm" on:click=move |_|f.text.set(sample().into())>{move||t("填入示例","Use example")}</button>
        </div>
        <textarea id="life-passage" rows="6" placeholder=move||t("粘贴你的文字。不要输入口令、密钥或其他凭据。","Paste your text. Leave out passwords, tokens and other credentials.") prop:value=f.text
            on:input=move|ev|f.text.set(event_target_value(&ev))></textarea>
        <div class="subtle">{move||t("不要发送凭据。系统保留原话用于核对，只有保存后才进入加密资料库。","Keep credentials out. Quotes are for review and only enter your encrypted library if you save.")}</div>
    }
}

#[component]
fn SelectMemories(f: Form) -> impl IntoView {
    let d = f.d;
    let t = move |a, b| f.t(a, b);
    let year = RwSignal::new(d.year.get_untracked());
    let place = RwSignal::new(d.place.get_untracked());
    let years = move || {
        d.library.with(|l| {
            l.moments
                .iter()
                .filter_map(|r| r.body.date.get(..4).map(str::to_owned))
                .collect::<BTreeSet<_>>()
        })
    };
    let options = move || {
        let q = f.search.get().trim().to_lowercase();
        let y = year.get();
        let location = place.get();
        d.library.with(|l| {
            l.moments
                .iter()
                .filter(|r| {
                    !r.pending
                        && r.body.kind != "recap"
                        && (location.is_empty() || r.body.place == location)
                        && r.matches(&q, &y)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    view! {
        <p class="muted">{move||t("选取 1 至 20 条经历。模型整理主题、挑选原句，每条选中的经历保留编号，方便回看。","Choose 1–20 experiences. The model groups them and selects a source sentence from each.")}</p>
        <Show when=move||!place.get().is_empty()>
            <button class="btn secondary sm life-filter" on:click=move |_|place.set(String::new())>
                {icon_pin()}{move||place.get()}<span>{move||t("清除地点","Clear place")}" ×"</span>
            </button>
        </Show>
        <div class="life-search">
            <input type="search" placeholder=move||t("按地点、人物或主题筛选","Filter by place, person or theme") prop:value=f.search
                on:input=move|ev|f.search.set(event_target_value(&ev))/>
            <select aria-label=move||t("回顾年份","Year to recap") prop:value=year on:change=move|ev|year.set(event_target_value(&ev))>
                <option value="">{move||t("所有年份","All years")}</option>
                {move||years().into_iter().rev().map(|y|{let key=y.clone();view!{<option value=y.clone() selected=move||year.get()==key>{y.clone()}</option>}}).collect_view()}
            </select>
        </div>
        <div class="row">
            <strong>{move||t("已选","Selected")}" "{move||f.selected.with(BTreeSet::len)}"/20"</strong>
            <div class="row-start">
                <button class="btn ghost xs" on:click=move |_|f.selected.set(options().into_iter().take(20).map(|r|r.id).collect())>{move||t("勾选当前结果","Select filtered")}</button>
                <button class="btn ghost xs" on:click=move |_|f.selected.set(BTreeSet::new())>{move||t("清空","Clear")}</button>
            </div>
        </div>
        <div class="life-list life-select-rows">
            {move||{
                let rows=options();
                if rows.is_empty(){return view!{<p class="muted">{t("没有可选的经历。请调整筛选或先添加记忆。","No matching memories. Change filters or add a memory first.")}</p>}.into_any()}
                rows.into_iter().map(|row|{
                    let key=StoredValue::new(row.id.clone());
                    let active=move||f.selected.with(|s|s.contains(&key.get_value()));
                    view!{
                        <label class="life-check">
                            <input type="checkbox" prop:checked=active disabled=move||{!active()&&f.selected.with(|s|s.len()>=20)}
                                on:change=move|ev|f.selected.update(|s|{if event_target_checked(&ev){s.insert(key.get_value());}else{s.remove(&key.get_value());}})/>
                            <span><strong>{row.body.title.clone()}</strong><small>{row.display_date(d.lang.get())}"  "{row.body.place.clone()}" · "{row.access(d.lang.get())}</small></span>
                        </label>
                    }
                }).collect_view().into_any()
            }}
        </div>
    }
}
