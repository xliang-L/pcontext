use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlInputElement;

#[component]
pub(super) fn Details(d: Desk) -> impl IntoView {
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let close = move || {
        if !busy.get_untracked() {
            d.detail.set(String::new());
        }
    };
    let t = move |a, b| d.t(a, b);
    let delete = move || {
        let Some(row) = d.row(&d.detail.get_untracked()) else {
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let response = ux::post("/api/moments/remove", row.reference()).await;
            if busy.try_set(false).is_some() {
                return;
            }
            match response {
                Ok(_) => {
                    d.tell(t(
                        "已删除这段记忆和关联照片",
                        "Memory and attached photos removed",
                    ));
                    close();
                    d.refresh.run(());
                }
                Err(e) => d.tell(ux::model_problem(&e, d.lang.get_untracked())),
            }
        });
    };
    view! {
        <div class="modal-backdrop life-overlay" on:click:capture=move |ev|{if ev.target()==ev.current_target(){close()}}>
            <div class="modal-panel life-details" role="dialog" aria-modal="true" aria-label=move||d.t("记忆详情","Memory details")>
                {move||{
                    let id=d.detail.get();
                    let Some(row)=d.row(&id) else{return view!{<button class="btn secondary" on:click=move |_|close()>{t("记忆已更新，返回列表","Memory changed. Back to list")}</button>}.into_any()};
                    let lang=d.lang.get();let key=id.clone();let status=row.access(lang);
                    let origin=&row.origin;
                    let source=match origin.source.as_str(){
                        "example"=>t("虚构示例","Fictional sample").to_owned(),
                        "manual"=>t("手动记录","Manually added").to_owned(),
                        _ if origin.source.starts_with("agent:")=>format!("Agent · {}",origin.source.trim_start_matches("agent:")),
                        _=>origin.model.clone()
                    };
                    let note=if row.pending{t("核对并确认","Review and save")}else{t("编辑","Edit")};
                    view!{
                        <div class="modal-header">
                            <div class="life-meta">{row.category(lang)}" · "{row.display_date(lang)}</div>
                            <button class="btn ghost sm" aria-label=t("关闭详情","Close details") on:click=move |_|close()>"×"</button>
                        </div>
                        <h2>{row.body.title.clone()}</h2>
                        <div class="life-tags">
                            {(!row.body.place.is_empty()).then(||view!{<span>{icon_pin()}{row.body.place.clone()}</span>})}
                            {(!row.body.people.is_empty()).then(||view!{<span>{row.body.people.clone()}</span>})}
                            {row.body.tags.iter().map(|s|view!{<span>"#"{s.clone()}</span>}).collect_view()}
                        </div>
                        {(!row.photos.is_empty()).then(||view!{
                            <div class="life-detail-photos">
                                {row.photos.iter().map(|photo|{
                                    let key=row.id.clone();let file=photo.clone();
                                    view!{<button aria-label=t("查看原图","Open photo") on:click=move |_|d.viewer.set(Some((key.clone(),file.clone())))>
                                        <img src=picture(&row.id,photo,true) alt=row.body.title.clone()/></button>}
                                }).collect_view()}
                            </div>
                        })}
                        <div class="life-prose">{row.body.story.clone()}</div>
                        {(!origin.references.is_empty()).then(||view!{
                            <div class="life-references">
                                <strong>{t("引用的经历","Source memories")}</strong>
                                {origin.references.iter().enumerate().map(|(i,source)|{
                                    let key=source.clone();
                                    let entry=d.row(source);
                                    let title=entry.as_ref().map(|r|r.body.title.clone()).unwrap_or_else(||t("原记录已删除","Source removed").into());
                                    view!{<button class="btn ghost sm" disabled=entry.is_none() on:click=move |_|{confirm.set(false);d.detail.set(key.clone());}>
                                        {format!("〔{}〕 {}",i+1,title)}
                                    </button>}
                                }).collect_view()}
                            </div>
                        })}
                        {(!origin.quote.is_empty()).then(||view!{
                            <details class="source-quote" open=row.pending><summary>{t("核对原话","View evidence")}</summary><blockquote>{origin.quote.clone()}</blockquote></details>
                        })}
                        <div class="life-meta life-source"><span>{source}</span>
                            {origin.verified.then(||view!{<span class="pill ok">{t("模型已复核","Model reviewed")}</span>})}
                            <span>{crate::scenes::display_names(std::slice::from_ref(&row.scene))}" · "{status}</span></div>
                        <div class="row life-modal-actions">
                            <button class="btn ghost sm life-remove" on:click=move |_|confirm.set(true)>{if row.pending{t("忽略","Dismiss")}else{t("删除记忆","Delete memory")}}</button>
                            <button class="btn sm" on:click=move |_|{if let Some(row)=d.row(&key){d.detail.set(String::new());d.edit.set(Some(Edit{row,preview:None}));}}>{note}</button>
                        </div>
                        <Show when=move||confirm.get()>
                            <div class="life-confirm">
                                <p>{t("将删除这条记录和其中的照片。已单独保存的回顾不会被改写。","Delete this memory and its photos? Previously saved recaps remain unchanged.")}</p>
                                <div class="row-start"><button class="btn secondary sm" on:click=move |_|confirm.set(false)>{t("取消","Cancel")}</button>
                                <button class="btn danger sm" disabled=move||busy.get() on:click=move |_|delete()>{t("确认删除","Delete permanently")}</button></div>
                            </div>
                        </Show>
                    }.into_any()
                }}
            </div>
        </div>
    }
}

#[derive(Clone)]
struct Photo {
    mime: String,
    data: std::sync::Arc<String>,
    size: usize,
    date: Option<String>,
}

#[component]
pub(super) fn Editor(d: Desk) -> impl IntoView {
    let Edit { row, preview } = d.edit.get_untracked().expect("editor opened with a draft");
    let t = move |a, b| d.t(a, b);
    let existing = !row.id.is_empty();
    let recap = row.body.kind == "recap";
    let approving = row.pending;
    let tags = RwSignal::new(row.body.tags.join("，"));
    let data = RwSignal::new(row);
    let preview = StoredValue::new(preview);
    let uploads = RwSignal::new(Vec::<Photo>::new());
    let copies = RwSignal::new(BTreeSet::<String>::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let close = move || {
        if !busy.get_untracked() {
            d.edit.set(None)
        }
    };
    let count =
        move || data.with(|r| r.photos.len()) + uploads.with(Vec::len) + copies.with(|s| s.len());
    let select = move |ev| {
        let input = event_target::<HtmlInputElement>(&ev);
        let Some(files) = input.files() else { return };
        let chosen = (0..files.length())
            .filter_map(|i| files.get(i))
            .collect::<Vec<_>>();
        input.set_value("");
        if chosen.is_empty() {
            return;
        }
        if chosen.len() + count() > 8 {
            error.set(t("每段经历最多 8 张照片", "Choose up to 8 photos").to_owned());
            return;
        }
        if chosen.iter().any(|file| {
            file.size() > 12. * 1024. * 1024.
                || !matches!(
                    file.type_().as_str(),
                    "image/jpeg" | "image/png" | "image/webp"
                )
        }) {
            error.set(
                t(
                    "请选择 12 MiB 以内的 JPEG、PNG、WebP 图片。",
                    "Use JPEG, PNG or WebP up to 12 MiB each.",
                )
                .to_owned(),
            );
            return;
        }
        if chosen.iter().map(|f| f.size() as usize).sum::<usize>()
            + uploads.with_untracked(|p| p.iter().map(|i| i.size).sum::<usize>())
            > 24 * 1024 * 1024
        {
            error.set(
                t(
                    "新增照片合计最多 24 MiB。",
                    "New uploads must total at most 24 MiB.",
                )
                .to_owned(),
            );
            return;
        }
        busy.set(true);
        error.set(String::new());
        spawn_local(async move {
            let mut added = vec![];
            for file in chosen {
                let Ok(buf) = JsFuture::from(file.array_buffer()).await else {
                    error.try_set(t("未能读取图片", "Could not read photo").to_owned());
                    busy.try_set(false);
                    return;
                };
                let encoded = STANDARD.encode(js_sys::Uint8Array::new(&buf).to_vec());
                let result = ux::post("/api/moments/inspect", json!({"data":encoded})).await;
                let date = match result {
                    Ok(v) => v["date"].as_str().map(str::to_owned),
                    Err(e) => {
                        error.try_set(ux::model_problem(&e, d.lang.get_untracked()));
                        busy.try_set(false);
                        return;
                    }
                };
                added.push(Photo {
                    mime: file.type_(),
                    data: std::sync::Arc::new(encoded),
                    date,
                    size: file.size() as usize,
                });
            }
            uploads.try_update(|v| v.extend(added));
            busy.try_set(false);
        });
    };
    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let mut row = data.get_untracked();
        if row.body.title.trim().is_empty() {
            error.set(t("请给这段记忆起个标题", "Add a title first").into());
            ux::focus("life-title");
            return;
        }
        row.body.tags = tags
            .get_untracked()
            .split([',', '，', '、'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let mut post = json!({"id":row.id,"revision":row.revision,"policy":row.policy,"scene":row.scene,"body":row.body,
            "keep_photos":row.photos,"uploads":uploads.with_untracked(|list|json!(list.iter().map(|p|p.data.as_str()).collect::<Vec<_>>())),
            "assets":copies.get_untracked()});
        let evidence = preview.get_value();
        if let Some((id, i)) = &evidence {
            post["preview_id"] = json!(id);
            post["index"] = json!(i);
        }
        error.set(String::new());
        busy.set(true);
        spawn_local(async move {
            let saved = ux::post("/api/moments/write", post).await;
            if busy.try_set(false).is_some() {
                return;
            }
            match saved {
                Ok(_) => {
                    if let Some((_, index)) = evidence {
                        d.saved_ai.update(|s| {
                            s.insert(index);
                        });
                    }
                    d.edit.set(None);
                    d.clear_filter();
                    d.mode
                        .set(if recap { Mode::Recaps } else { Mode::Timeline });
                    d.tell(if recap {
                        t("回顾已加密保存", "Recap saved")
                    } else {
                        t("已保存到个人记忆", "Memory saved")
                    });
                    d.refresh.run(());
                }
                Err(e) => error.set(ux::model_problem(&e, d.lang.get_untracked())),
            }
        });
    };
    view! {
        <div class="modal-backdrop life-overlay" on:click:capture=move |ev|{if ev.target()==ev.current_target(){close()}}>
            <div class="modal-panel life-editor" role="dialog" aria-modal="true" aria-label=move||t("编辑个人记忆","Edit memory")>
                <div class="modal-header"><h3>{move||if approving{t("确认这段经历","Review memory")}else if recap{t("保存回顾","Save recap")}else if existing{t("编辑记忆","Edit memory")}else{t("记一件事","New memory")}}</h3>
                    <button class="btn ghost sm" aria-label=move||t("关闭编辑","Close editor") disabled=move||busy.get() on:click=move |_|close()>"×"</button>
                </div>
                {move||(!data.with(|r|r.origin.quote.is_empty())).then(||view!{
                    <details class="source-quote"><summary>{t("核对原话","View evidence")}</summary><blockquote>{data.with_untracked(|r|r.origin.quote.clone())}</blockquote></details>
                })}
                <label class="field-group">{move||t("标题","Title")}
                    <input id="life-title" type="text" maxlength="100" autocomplete="off" prop:value=move||data.with(|r|r.body.title.clone())
                        placeholder=move||t("给这段经历起个名字","Name this memory")
                        on:input=move|ev|data.update(|r|r.body.title=event_target_value(&ev))/>
                </label>
                <div class="life-pair">
                    <label class="field-group">{move||t("日期","Date")}
                        <input id="life-date" placeholder=move||t("年、年月或完整日期，可留空","YYYY, YYYY-MM, YYYY-MM-DD or blank") type="text" autocomplete="off"
                            prop:value=move||data.with(|r|r.body.date.clone()) on:input=move|ev|data.update(|r|r.body.date=event_target_value(&ev))/>
                    </label>
                    <label class="field-group">{move||t("类型","Type")}
                        <select id="life-kind" disabled=recap prop:value=move||data.with(|r|r.body.kind.clone()) on:change=move|ev|data.update(|r|r.body.kind=event_target_value(&ev))>
                            {[("everyday","日常","Everyday"),("travel","旅行","Travel"),("photo","摄影","Photography"),("milestone","里程碑","Milestone"),("recap","回顾","Recap")].into_iter().filter(|(id,_,_)|*id!="recap"||recap).map(|(id,a,b)|view!{
                                <option value=id selected=move||data.with(|r|r.body.kind==id)>{move||t(a,b)}</option>
                            }).collect_view()}
                        </select>
                    </label>
                    <label class="field-group">{move||t("地点","Place")}
                        <input id="life-place" type="text" maxlength="160" autocomplete="off" placeholder=move||t("城市或地点","City or place")
                            prop:value=move||data.with(|r|r.body.place.clone()) on:input=move|ev|data.update(|r|r.body.place=event_target_value(&ev))/>
                    </label>
                    <label class="field-group">{move||t("和谁一起","With")}
                        <input id="life-people" type="text" maxlength="200" autocomplete="off" placeholder=move||t("同行的人","Who was there?")
                            prop:value=move||data.with(|r|r.body.people.clone()) on:input=move|ev|data.update(|r|r.body.people=event_target_value(&ev))/>
                    </label>
                </div>
                <label class="field-group">{move||t("记录","Story")}
                    <textarea id="life-story" rows=if recap{"7"}else{"3"} maxlength="8000" prop:value=move||data.with(|r|r.body.story.clone())
                        placeholder=move||t("发生了什么？有什么想记住的细节？","What happened? What would you like to remember?")
                        on:input=move|ev|data.update(|r|r.body.story=event_target_value(&ev))></textarea>
                </label>
                <label class="field-group">{move||t("标签","Tags")}
                    <input id="life-tags" type="text" autocomplete="off" placeholder=move||t("用逗号分隔，例如 旅行，秋天","Separate tags with commas") prop:value=tags on:input=move|ev|tags.set(event_target_value(&ev))/>
                </label>
                <Show when=move||!recap>
                    <div class="life-pictures">
                        <div class="row"><strong>{move||t("照片","Photos")}" · "{move||count()}"/8"</strong>
                            <label class="btn secondary sm life-file">{icon_plus()}{move||t("选择照片","Choose photos")}
                                <input id="life-upload" type="file" multiple accept="image/jpeg,image/png,image/webp" disabled=move||{busy.get()||count()>=8} on:change=select/>
                            </label>
                        </div>
                        <span class="subtle">{move||t("JPEG、PNG、WebP。单张 12 MiB，新增总计 24 MiB。原图仅保存在本机加密库。","JPEG, PNG or WebP. 12 MiB per photo, 24 MiB per save. Originals stay encrypted locally.")}</span>
                        <div class="life-edit-images">
                            {move||data.with(|row|row.photos.iter().map(|ph|{
                                let key=ph.clone();
                                view!{<span><img src=picture(&row.id,ph,true) alt=t("已存照片","Saved photo")/>
                                    <button aria-label=t("移除已存照片","Remove saved photo") on:click=move |_|data.update(|r|r.photos.retain(|p|p!=&key))>"×"</button>
                                </span>}
                            }).collect_view())}
                            {move||uploads.get().into_iter().enumerate().map(|(i,p)|view!{
                                <span><img src=format!("data:{};base64,{}",p.mime,p.data) alt=t("新增照片","New photo")/>
                                    <button aria-label=t("移除新增照片","Remove new photo") on:click=move |_|uploads.update(|v|{if i<v.len(){v.remove(i);}})>"×"</button>
                                </span>
                            }).collect_view()}
                        </div>
                        {move||uploads.with(|list|list.iter().filter_map(|p|p.date.clone()).collect::<BTreeSet<_>>()).into_iter().map(|date|{
                            let key=date.clone();
                            view!{<button class="btn ghost sm" on:click=move |_|data.update(|r|r.body.date=key.clone())>{t("采用拍摄日期","Use capture date")}" · "{date}</button>}
                        }).collect_view()}
                        <Show when=move||d.library.with(|db|!db.images.is_empty())>
                            <details class="life-copy"><summary>{move||t("从保险库复制图片","Copy from vault")}" · "{move||copies.with(BTreeSet::len)}</summary>
                                <p class="subtle">{move||t("副本单独加密保存。删除原图不会删除副本。","A separately encrypted copy remains if the original is removed.")}</p>
                                {move||d.library.get().images.into_iter().map(|asset|{
                                    let key=asset.id.clone();
                                    view!{<label class="life-check">
                                        <input type="checkbox" prop:checked=move||copies.with(|c|c.contains(&key)) on:change=move|ev|copies.update(|s|{if event_target_checked(&ev){s.insert(asset.id.clone());}else{s.remove(&asset.id);}})/>
                                        {asset.label}
                                    </label>}
                                }).collect_view()}
                            </details>
                        </Show>
                    </div>
                </Show>
                <div class="life-pair">
                    <div class="field-group">
                        <div class="scene-field-head"><label for="life-scene">{move||t("所属场景","Scene")}</label><crate::scenes::NewScene/></div>
                        <select id="life-scene" prop:value=move||data.with(|r|r.scene.clone()) on:change=move|ev|data.update(|r|r.scene=event_target_value(&ev))>
                            {move||d.scenes.get().into_iter().map(|s|{
                                let key=s.id.clone();
                                view!{<option value=s.id.clone() selected=move||data.with(|r|r.scene==key)>{s.display(d.lang)}</option>}
                            }).collect_view()}
                        </select>
                    </div>
                    <label class="field-group">{move||t("Agent 权限","Agent access")}
                        <select id="life-policy" prop:value=move||data.with(|r|r.policy.clone()) on:change=move|ev|data.update(|r|r.policy=event_target_value(&ev))>
                            {[("deny","仅自己","Only me"),("metadata-only","仅计入目录数量","Count only"),("ask-each-time","可逐次申请文字","Request text each time")].into_iter().map(|(id,a,b)|view!{
                                <option value=id selected=move||data.with(|r|r.policy==id)>{move||t(a,b)}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </div>
                <p class="subtle">{move||data.with(|r|crate::vault_view::tool_visibility(&r.policy,std::slice::from_ref(&r.scene),&d.budgets.get(),d.lang.get()))}" · "{move||t("照片和原话不会交给 Agent。","Photos and quotes stay private.")}</p>
                <Show when=move||!error.get().is_empty()><div role="alert" class="feedback error">{move||error.get()}</div></Show>
                <div class="row life-modal-actions">
                    <button class="btn secondary sm" disabled=move||busy.get() on:click=move |_|close()>{move||t("取消","Cancel")}</button>
                    <button class="btn sm" id="life-save" disabled=move||busy.get() on:click=move |_|submit()>{move||if busy.get(){t("处理中…","Working…")}else if approving{t("确认保存","Approve and save")}else if recap{t("保存回顾","Save recap")}else{t("保存记忆","Save memory")}}</button>
                </div>
            </div>
        </div>
    }
}

#[component]
pub(super) fn Lightbox(d: Desk) -> impl IntoView {
    let close = move || d.viewer.set(None);
    // In the album, browse all photos matching the current filters. In a
    // single memory, stay inside that memory even when it has just one image.
    let sequence = Memo::new(move |_| {
        let rows = if d.mode.get() == Mode::Photos && d.detail.get().is_empty() {
            d.filtered()
        } else {
            d.viewer
                .get()
                .and_then(|(id, _)| d.row(&id))
                .into_iter()
                .collect()
        };
        rows.into_iter()
            .flat_map(|row| row.photos.into_iter().map(move |p| (row.id.clone(), p)))
            .collect::<Vec<_>>()
    });
    let position = move || {
        d.viewer.with(|v| {
            sequence.with(|items| {
                let index = items
                    .iter()
                    .position(|p| Some(p) == v.as_ref())
                    .unwrap_or_default();
                (index, items.len())
            })
        })
    };
    let jump = move |forward: bool| {
        let (index, n) = position();
        if n < 2 {
            return;
        }
        let next = if forward {
            (index + 1) % n
        } else {
            (index + n - 1) % n
        };
        d.viewer
            .set(sequence.with(|items| items.get(next).cloned()));
    };
    let listener = window_event_listener(leptos::ev::keydown, move |ev| {
        if !ev.is_composing()
            && !ev.default_prevented()
            && !ev.ctrl_key()
            && !ev.meta_key()
            && !ev.alt_key()
            && matches!(ev.key().as_str(), "ArrowLeft" | "ArrowRight")
        {
            ev.prevent_default();
            jump(ev.key() == "ArrowRight");
        }
    });
    on_cleanup(move || listener.remove());
    let t = move |a, b| d.t(a, b);
    view! {
        <div class="modal-backdrop life-lightbox" on:click:capture=move |ev|{if ev.target()==ev.current_target(){close()}}>
            {move||d.viewer.get().and_then(|(id,photo)|d.row(&id).map(|row|{
                let (index,n)=position();
                let key=id.clone();
                view!{
                    <div class="life-light-content" role="dialog" aria-modal="true" aria-label=t("照片查看","Photo viewer")>
                        <div class="row">
                            <strong aria-live="polite">{row.body.title}" · "{index+1}"/"{n}</strong>
                            <button class="btn secondary sm" aria-label=t("关闭照片","Close photo") on:click=move |_|close()>"×"</button>
                        </div>
                        <img src=picture(&id,&photo,false) alt=t("加密库中的原图","Original photo")/>
                        <div class="row">
                            <button class="btn secondary sm" disabled={n<2} on:click=move |_|jump(false)>{t("上一张","Previous")}</button>
                            <button class="btn secondary sm" on:click=move |_|{d.detail.set(key.clone());close();}>{t("查看记忆","View memory")}</button>
                            <button class="btn secondary sm" disabled={n<2} on:click=move |_|jump(true)>{t("下一张","Next")}</button>
                        </div>
                    </div>
                }
            }))}
        </div>
    }
}
