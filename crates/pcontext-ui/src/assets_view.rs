use std::collections::HashSet;

use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::api::*;
use crate::i18n::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetsSubTab {
    Context,
    Skills,
    Scenes,
}

#[component]
pub fn AssetsView(
    lang: ReadSignal<Lang>,
    subtab: ReadSignal<AssetsSubTab>,
    set_subtab: WriteSignal<AssetsSubTab>,
    scenes: ReadSignal<Vec<SceneDto>>,
    items: ReadSignal<Vec<ContextItemDto>>,
    include_archived: ReadSignal<bool>,
    set_include_archived: WriteSignal<bool>,
    skills: ReadSignal<Vec<SkillMetaDto>>,
    ext_skills: ReadSignal<Vec<DiscoveredExternalSkillDto>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    // Search & filter state
    let (search_query, set_search_query) = signal(String::new());
    let (search_hits, set_search_hits) = signal(Option::<Vec<SearchHitDto>>::None);
    let (filter_scene, set_filter_scene) = signal(String::new());

    // Add item form
    let (item_kind, set_item_kind) = signal("methodology".to_string());
    let (item_priority, set_item_priority) = signal("high".to_string());
    let (item_title, set_item_title) = signal(String::new());
    let (item_scenes, set_item_scenes) = signal(vec!["coding".to_string()]);
    let (item_body, set_item_body) = signal(String::new());

    // Edit item modal state
    let (editing_item, set_editing_item) = signal(Option::<(String, String)>::None); // (kind, id)
    let (ed_title, set_ed_title) = signal(String::new());
    let (ed_priority, set_ed_priority) = signal("normal".to_string());
    let (ed_scenes, set_ed_scenes) = signal(Vec::<String>::new());
    let (ed_body, set_ed_body) = signal(String::new());

    // 2-step delete confirmation key
    let (confirm_del_key, set_confirm_del_key) = signal(Option::<String>::None);

    // External skills radar selection + batch adopt
    let (adopt_scene, set_adopt_scene) = signal("coding".to_string());
    let (adopt_overwrite, set_adopt_overwrite) = signal(false);
    let (selected_ext_dirs, set_selected_ext_dirs) = signal(HashSet::<String>::new());

    // Add Skill form
    let (sk_name, set_sk_name) = signal(String::new());
    let (sk_desc, set_sk_desc) = signal(String::new());
    let (sk_scenes, set_sk_scenes) = signal(vec!["coding".to_string()]);
    let (sk_body, set_sk_body) = signal(String::new());

    // Inspect / Edit Skill modal
    let (skill_edit_name, set_skill_edit_name) = signal(Option::<String>::None);
    let (skill_edit_desc, set_skill_edit_desc) = signal(String::new());
    let (skill_edit_scenes, set_skill_edit_scenes) = signal(Vec::<String>::new());
    let (skill_edit_body, set_skill_edit_body) = signal(String::new());

    // Create / Edit Scene form
    let (editing_scene_id, set_editing_scene_id) = signal(Option::<String>::None);
    let (sc_id, set_sc_id) = signal(String::new());
    let (sc_name, set_sc_name) = signal(String::new());
    let (sc_desc, set_sc_desc) = signal(String::new());
    let (sc_inherits, set_sc_inherits) = signal("core".to_string());
    let (sc_budget, set_sc_budget) = signal("1800".to_string());
    let (sc_vault, set_sc_vault) = signal("deny".to_string());

    view! {
        <div>
            <div class="section-header">
                <div>
                    <h2>{move || t("知识与技能资产（L1–L3）", "Context & Skills Assets (L1–L3)")}</h2>
                    <div class="muted" style="margin-top:3px;">
                        {move || t(
                            "统一管理你的长期记忆、个人方法论、可迁移 Skills 与场景隔离规则；所有编辑与归档均支持同步投影到已挂载 Harness。",
                            "Manage long-term memories, personal methodologies, portable skills, and isolation scenes in one unified workspace."
                        )}
                    </div>
                </div>
            </div>

            // Subtab Bar
            <div class="subtabs">
                <button
                    class=move || if subtab.get() == AssetsSubTab::Context { "subtab-btn active" } else { "subtab-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Context)
                >
                    <span>{move || t("记忆与方法论", "Memories & Rules")}</span>
                    <span class="pill">{move || items.get().len()}</span>
                </button>
                <button
                    class=move || if subtab.get() == AssetsSubTab::Skills { "subtab-btn active" } else { "subtab-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Skills)
                >
                    <span>{move || t("Skills 技能库", "Skills Studio")}</span>
                    <span class="pill">{move || skills.get().len()}</span>
                </button>
                <button
                    class=move || if subtab.get() == AssetsSubTab::Scenes { "subtab-btn active" } else { "subtab-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Scenes)
                >
                    <span>{move || t("场景隔离", "Scenes")}</span>
                    <span class="pill">{move || scenes.get().len()}</span>
                </button>
            </div>

            // =================================================================
            // SUBTAB 1: Memories & Methodologies (Full CRUD + Archive + FTS5)
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Context>
                <div class="card">
                    <div class="row-start" style="margin-bottom:10px;">
                        <input
                            type="text"
                            style="flex:1; min-width:240px;"
                            placeholder=move || t("FTS5 全文检索（支持按关键词搜索记忆与方法论）...", "FTS5 full-text search across memories & methodologies...")
                            prop:value=move || search_query.get()
                            on:input=move |ev| set_search_query.set(event_target_value(&ev))
                        />
                        <button class="btn" on:click=move |_| {
                            let q = search_query.get();
                            if q.trim().is_empty() {
                                set_search_hits.set(None);
                                return;
                            }
                            spawn_local(async move {
                                if let Ok(r) = Request::get(&format!("/api/search?q={}", q.replace(' ', "+"))).send().await {
                                    if let Ok(v) = r.json::<Value>().await {
                                        if let Ok(hits) = serde_json::from_value::<Vec<SearchHitDto>>(v["hits"].clone()) {
                                            set_search_hits.set(Some(hits));
                                        }
                                    }
                                }
                            });
                        }>{move || t("检索", "Search")}</button>
                        <Show when=move || search_hits.get().is_some()>
                            <button class="btn secondary" on:click=move |_| {
                                set_search_query.set(String::new());
                                set_search_hits.set(None);
                            }>{move || t("清除", "Clear")}</button>
                        </Show>
                        <label class="row-start muted" style="cursor:pointer; margin-left:auto;">
                            <input
                                type="checkbox"
                                class="checkbox-input"
                                prop:checked=move || include_archived.get()
                                on:change=move |_| {
                                    set_include_archived.update(|v| *v = !*v);
                                    on_hub_changed.run(());
                                }
                            />
                            <span>{move || t("显示已归档", "Show Archived")}</span>
                        </label>
                    </div>

                    <div class="chips">
                        <button
                            class=move || if filter_scene.get().is_empty() { "chip selected" } else { "chip" }
                            on:click=move |_| set_filter_scene.set(String::new())
                        >{move || t("全部场景", "All Scenes")}</button>
                        <For
                            each=move || scenes.get()
                            key=|s| s.id.clone()
                            children=move |s| {
                                let sid = s.id.clone();
                                let sid2 = sid.clone();
                                view! {
                                    <button
                                        class=move || if filter_scene.get() == sid2 { "chip selected" } else { "chip" }
                                        on:click=move |_| set_filter_scene.set(sid.clone())
                                    >{s.id}</button>
                                }
                            }
                        />
                    </div>
                </div>

                <Show when=move || search_hits.get().is_some()>
                    <div class="card">
                        <h3>{move || t("FTS5 检索结果", "FTS5 Search Results")}</h3>
                        <Show when=move || search_hits.get().map(|h| h.is_empty()).unwrap_or(false)>
                            <div class="muted">{move || t("未找到匹配条目。", "No matching items.")}</div>
                        </Show>
                        <For
                            each=move || search_hits.get().unwrap_or_default()
                            key=|h| h.id.clone()
                            children=move |h| view! {
                                <div class="list-item">
                                    <span class="pill accent">{h.kind}</span>
                                    " "<span class="pill warn">{h.priority}</span>
                                    " "<strong>{h.title}</strong>
                                    " "<span class="muted mono">{format!("[{}]", h.scenes.join(", "))}</span>
                                    <div style="margin-top:4px;">{h.snippet}</div>
                                </div>
                            }
                        />
                    </div>
                </Show>

                <div class="card">
                    <h3>{move || t("新增记忆 / 方法论", "Add Memory or Methodology")}</h3>
                    <div class="form-grid">
                        <select prop:value=move || item_kind.get() on:change=move |ev| set_item_kind.set(event_target_value(&ev))>
                            <option value="methodology">{move || t("L2 个人方法论 / 行为准则", "L2 Methodology / Rule")}</option>
                            <option value="memory">{move || t("L1 个人画像 / 长期记忆", "L1 Profile / Memory")}</option>
                        </select>
                        <select prop:value=move || item_priority.get() on:change=move |ev| set_item_priority.set(event_target_value(&ev))>
                            <option value="critical">{move || t("Critical (最高优先级)", "Critical")}</option>
                            <option value="high">{move || t("High (高)", "High")}</option>
                            <option value="normal">{move || t("Normal (普通)", "Normal")}</option>
                            <option value="low">{move || t("Low (低)", "Low")}</option>
                        </select>
                        <input
                            type="text"
                            placeholder=move || t("标题（如：Rust 错误处理规范）", "Title (e.g. Rust error handling standard)")
                            prop:value=move || item_title.get()
                            on:input=move |ev| set_item_title.set(event_target_value(&ev))
                        />
                    </div>
                    <div class="chips" style="margin-bottom:9px;">
                        <For
                            each=move || scenes.get()
                            key=|s| s.id.clone()
                            children=move |s| {
                                let sid = s.id.clone();
                                let sid_c = sid.clone();
                                view! {
                                    <button
                                        class=move || if item_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                        on:click=move |_| set_item_scenes.update(|v| {
                                            if let Some(p) = v.iter().position(|x| x == &sid) {
                                                if v.len() > 1 { v.remove(p); }
                                            } else {
                                                v.push(sid.clone());
                                            }
                                        })
                                    >{s.id}</button>
                                }
                            }
                        />
                    </div>
                    <textarea
                        rows="3"
                        style="width:100%; margin-bottom:10px;"
                        placeholder=move || t("写下需要跨 Harness 长期复用的规则、经验或背景事实...", "Write a durable rule, lesson, or fact to reuse across harnesses...")
                        prop:value=move || item_body.get()
                        on:input=move |ev| set_item_body.set(event_target_value(&ev))
                    ></textarea>
                    <button class="btn" on:click=move |_| {
                        let kind = item_kind.get();
                        let priority = item_priority.get();
                        let title = item_title.get();
                        let body = item_body.get();
                        let scs = item_scenes.get();
                        if title.trim().is_empty() || body.trim().is_empty() {
                            set_toast.set(Some(t("请填写标题和正文", "Please enter both title and body").into()));
                            return;
                        }
                        let ok_msg = t("已保存并更新索引", "Saved and updated FTS5 index").to_string();
                        spawn_local(async move {
                            let _ = Request::post("/api/items")
                                .json(&json!({"kind": kind, "priority": priority, "title": title, "body": body, "scenes": scs}))
                                .unwrap()
                                .send()
                                .await;
                            set_item_title.set(String::new());
                            set_item_body.set(String::new());
                            set_toast.set(Some(ok_msg));
                            on_hub_changed.run(());
                        });
                    }>{move || t("保存条目", "Save Item")}</button>
                </div>

                <div class="card">
                    <h3>{move || t("上下文条目列表", "Context Items")}</h3>
                    <Show when=move || items.get().is_empty()>
                        <div class="muted">{move || t("暂无条目，可在上方新建或从指令文件反向吸收。", "No items yet. Add one above or absorb from Agent Files.")}</div>
                    </Show>
                    <For
                        each={move || {
                            let f = filter_scene.get();
                            items.get().into_iter().filter(|i| f.is_empty() || i.scenes.contains(&f)).collect::<Vec<_>>()
                        }}
                        key=|i| format!("{}:{}:{}:{}", i.kind, i.id, i.status, i.title)
                        children=move |i| {
                            let is_archived = i.status == "archived";
                            let edit_k = i.kind.clone();
                            let edit_id = i.id.clone();
                            let edit_t = i.title.clone();
                            let edit_p = i.priority.clone();
                            let edit_s = i.scenes.clone();
                            let edit_b = i.body.clone();

                            let arch_k = i.kind.clone();
                            let arch_id = i.id.clone();

                            let del_k = i.kind.clone();
                            let del_id = i.id.clone();
                            let conf_key = format!("item:{}:{}", i.kind, i.id);
                            let conf_key_chk = conf_key.clone();
                            let conf_key_set = conf_key.clone();

                            view! {
                                <div class=if is_archived { "list-item item-archived" } else { "list-item" }>
                                    <div class="row">
                                        <div class="row-start">
                                            <span class="pill">{i.kind}</span>
                                            <span class="pill warn">{i.priority}</span>
                                            {is_archived.then(|| view! { <span class="pill">{move || t("已归档", "Archived")}</span> })}
                                            <strong>{i.title}</strong>
                                            <span class="muted mono">{format!("[{}]", i.scenes.join(", "))}</span>
                                        </div>
                                        <div class="row-start">
                                            <button class="btn secondary sm" on:click=move |_| {
                                                set_editing_item.set(Some((edit_k.clone(), edit_id.clone())));
                                                set_ed_title.set(edit_t.clone());
                                                set_ed_priority.set(edit_p.clone());
                                                set_ed_scenes.set(edit_s.clone());
                                                set_ed_body.set(edit_b.clone());
                                            }>{move || t("编辑", "Edit")}</button>

                                            <button class="btn secondary sm" on:click=move |_| {
                                                let k = arch_k.clone();
                                                let id = arch_id.clone();
                                                let next_status = if is_archived { "active" } else { "archived" };
                                                let msg = if is_archived {
                                                    t("已恢复为生效状态", "Restored to active").to_string()
                                                } else {
                                                    t("已归档（不再占静态 Token）", "Archived (excluded from static tokens)").to_string()
                                                };
                                                spawn_local(async move {
                                                    let _ = Request::put(&format!("/api/items/{k}/{id}"))
                                                        .json(&json!({"status": next_status}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    set_toast.set(Some(msg));
                                                    on_hub_changed.run(());
                                                });
                                            }>{move || if is_archived { t("恢复", "Restore") } else { t("归档", "Archive") }}</button>

                                            {move || if confirm_del_key.get().as_deref() == Some(conf_key_chk.as_str()) {
                                                let k = del_k.clone();
                                                let id = del_id.clone();
                                                let msg = t("条目已删除", "Item deleted").to_string();
                                                view! {
                                                    <div class="row-start">
                                                        <button class="btn danger sm" on:click=move |_| {
                                                            let k2 = k.clone();
                                                            let id2 = id.clone();
                                                            let m = msg.clone();
                                                            set_confirm_del_key.set(None);
                                                            spawn_local(async move {
                                                                let _ = Request::delete(&format!("/api/items/{k2}/{id2}")).send().await;
                                                                set_toast.set(Some(m));
                                                                on_hub_changed.run(());
                                                            });
                                                        }>{move || t("确认删除", "Confirm Delete")}</button>
                                                        <button class="btn secondary sm" on:click=move |_| set_confirm_del_key.set(None)>
                                                            {move || t("取消", "Cancel")}
                                                        </button>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                let ck = conf_key_set.clone();
                                                view! {
                                                    <button class="btn danger sm" on:click=move |_| set_confirm_del_key.set(Some(ck.clone()))>
                                                        {move || t("删除", "Delete")}
                                                    </button>
                                                }.into_any()
                                            }}
                                        </div>
                                    </div>
                                    <div style="margin-top:5px;">{i.body}</div>
                                </div>
                            }
                        }
                    />
                </div>
            </Show>

            // =================================================================
            // SUBTAB 2: Skills Studio + Batch External Skills Radar
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Skills>
                <div class="card">
                    <div class="row" style="margin-bottom:10px;">
                        <h3 style="margin:0;">{move || t("本机现有 Skills 雷达（支持勾选批量纳管）", "External Skills Radar (Batch Adopt)")}</h3>
                        <div class="row-start">
                            <span class="muted">{move || t("目标场景：", "Target Scene:")}</span>
                            <select
                                prop:value=move || adopt_scene.get()
                                on:change=move |ev| set_adopt_scene.set(event_target_value(&ev))
                            >
                                <For
                                    each=move || scenes.get()
                                    key=|s| s.id.clone()
                                    children=move |s| {
                                        let val = s.id.clone();
                                        view! { <option value=val>{s.id}</option> }
                                    }
                                />
                            </select>
                            <label class="row-start muted" style="cursor:pointer;">
                                <input
                                    type="checkbox"
                                    class="checkbox-input"
                                    prop:checked=move || adopt_overwrite.get()
                                    on:change=move |_| set_adopt_overwrite.update(|v| *v = !*v)
                                />
                                <span>{move || t("允许覆盖更新", "Overwrite existing")}</span>
                            </label>
                            <button class="btn secondary sm" on:click=move |_| {
                                let overwrite = adopt_overwrite.get();
                                let all: HashSet<String> = ext_skills
                                    .get()
                                    .into_iter()
                                    .filter(|s| overwrite || !s.already_in_pcontext)
                                    .map(|s| s.source_dir)
                                    .collect();
                                set_selected_ext_dirs.set(all);
                            }>{move || t("全选未纳管", "Select Unadopted")}</button>
                            <button class="btn ok sm" on:click=move |_| {
                                let dirs: Vec<String> = selected_ext_dirs.get().into_iter().collect();
                                if dirs.is_empty() {
                                    set_toast.set(Some(t("请先勾选至少一个外部 Skill", "Select at least one external skill first").into()));
                                    return;
                                }
                                let sc = adopt_scene.get();
                                let overwrite = adopt_overwrite.get();
                                let is_zh = lang.get() == Lang::Zh;
                                spawn_local(async move {
                                    let selections: Vec<Value> = dirs
                                        .into_iter()
                                        .map(|d| json!({"source_dir": d, "scenes": [sc.clone()]}))
                                        .collect();
                                    let resp = Request::post("/api/skills/adopt")
                                        .json(&json!({"selections": selections, "overwrite": overwrite}))
                                        .unwrap()
                                        .send()
                                        .await;
                                    if let Ok(r) = resp {
                                        if let Ok(v) = r.json::<Value>().await {
                                            let n = v["report"]["adopted"].as_array().map(|a| a.len()).unwrap_or(0);
                                            let sk = v["report"]["skipped"].as_array().map(|a| a.len()).unwrap_or(0);
                                            let msg = if is_zh {
                                                format!("批量纳管完成：成功 {n} 个，跳过 {sk} 个")
                                            } else {
                                                format!("Batch adopt done: {n} adopted, {sk} skipped")
                                            };
                                            set_toast.set(Some(msg));
                                        }
                                    }
                                    set_selected_ext_dirs.set(HashSet::new());
                                    on_hub_changed.run(());
                                });
                            }>{move || {
                                let cnt = selected_ext_dirs.get().len();
                                if lang.get() == Lang::Zh {
                                    format!("批量纳管 ({cnt})")
                                } else {
                                    format!("Adopt Selected ({cnt})")
                                }
                            }}</button>
                        </div>
                    </div>

                    <Show when=move || ext_skills.get().is_empty()>
                        <div class="muted">{move || t("未在各 Harness 目录发现外部 Skill。", "No external skills discovered across harness directories.")}</div>
                    </Show>
                    <For
                        each=move || ext_skills.get()
                        key=|s| format!("{}:{}", s.source_dir, s.already_in_pcontext)
                        children=move |s| {
                            let src = s.source_dir.clone();
                            let src_chk = src.clone();
                            let src_tog = src.clone();
                            let already = s.already_in_pcontext;
                            view! {
                                <div class="list-item row">
                                    <div class="row-start" style="align-items:flex-start;">
                                        <input
                                            type="checkbox"
                                            class="checkbox-input"
                                            style="margin-top:3px;"
                                            prop:checked=move || selected_ext_dirs.get().contains(&src_chk)
                                            on:change=move |_| {
                                                let key = src_tog.clone();
                                                set_selected_ext_dirs.update(|set| {
                                                    if !set.remove(&key) {
                                                        set.insert(key);
                                                    }
                                                });
                                            }
                                        />
                                        <div>
                                            <strong>{s.name}</strong>
                                            " "<span class="pill">{s.source_harness}</span>
                                            " "<span class="muted mono">{s.display_path}</span>
                                            <div class="muted" style="margin-top:2px;">{s.description}</div>
                                        </div>
                                    </div>
                                    <div class="row-start">
                                        {if already {
                                            let src_upd = src.clone();
                                            view! {
                                                <div class="row-start">
                                                    <span class="pill ok">{move || t("已纳管", "Adopted")}</span>
                                                    <button class="btn secondary sm" on:click=move |_| {
                                                        let dir = src_upd.clone();
                                                        let sc = adopt_scene.get();
                                                        let ok_msg = t("已用本机最新版本覆盖更新该 Skill", "Updated skill from local copy").to_string();
                                                        spawn_local(async move {
                                                            let resp = Request::post("/api/skills/adopt")
                                                                .json(&json!({"selections": [{"source_dir": dir, "scenes": [sc]}], "overwrite": true}))
                                                                .unwrap()
                                                                .send()
                                                                .await;
                                                            if matches!(resp, Ok(r) if r.ok()) {
                                                                set_toast.set(Some(ok_msg));
                                                            }
                                                            on_hub_changed.run(());
                                                        });
                                                    }>{move || t("同步更新", "Re-sync")}</button>
                                                </div>
                                            }.into_any()
                                        } else {
                                            let src_btn = src.clone();
                                            view! {
                                                <button class="btn ok sm" on:click=move |_| {
                                                    let dir = src_btn.clone();
                                                    let sc = adopt_scene.get();
                                                    let ok_msg = t("已安全复制并纳管进 PContext 技能库", "Adopted into PContext Skills").to_string();
                                                    spawn_local(async move {
                                                        let resp = Request::post("/api/skills/adopt")
                                                            .json(&json!({"selections": [{"source_dir": dir, "scenes": [sc]}], "overwrite": false}))
                                                            .unwrap()
                                                            .send()
                                                            .await;
                                                        if matches!(resp, Ok(r) if r.ok()) {
                                                            set_toast.set(Some(ok_msg));
                                                        }
                                                        on_hub_changed.run(());
                                                    });
                                                }>{move || t("一键纳管", "Adopt")}</button>
                                            }.into_any()
                                        }}
                                    </div>
                                </div>
                            }
                        }
                    />
                </div>

                <div class="card">
                    <h3>{move || t("新建可跨 Harness 挂载的 Skill", "Create Portable SKILL.md Bundle")}</h3>
                    <div class="form-grid">
                        <input
                            type="text"
                            placeholder=move || t("Skill 名称（如 rust-release）", "Skill slug (e.g. rust-release)")
                            prop:value=move || sk_name.get()
                            on:input=move |ev| set_sk_name.set(event_target_value(&ev))
                        />
                        <input
                            type="text"
                            placeholder=move || t("一句话触发描述", "One-line trigger description")
                            prop:value=move || sk_desc.get()
                            on:input=move |ev| set_sk_desc.set(event_target_value(&ev))
                        />
                    </div>
                    <div class="chips" style="margin-bottom:9px;">
                        <For
                            each=move || scenes.get()
                            key=|s| s.id.clone()
                            children=move |s| {
                                let sid = s.id.clone();
                                let sid_c = sid.clone();
                                view! {
                                    <button
                                        class=move || if sk_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                        on:click=move |_| set_sk_scenes.update(|v| {
                                            if let Some(p) = v.iter().position(|x| x == &sid) {
                                                if v.len() > 1 { v.remove(p); }
                                            } else {
                                                v.push(sid.clone());
                                            }
                                        })
                                    >{s.id}</button>
                                }
                            }
                        />
                    </div>
                    <textarea
                        rows="4"
                        style="width:100%; margin-bottom:10px;"
                        placeholder=move || t("# Skill 操作指南\n写下标准操作流程、命令或检查清单...", "# Skill Instructions\nWrite reusable procedures, commands, or checklists...")
                        prop:value=move || sk_body.get()
                        on:input=move |ev| set_sk_body.set(event_target_value(&ev))
                    ></textarea>
                    <button class="btn" on:click=move |_| {
                        let name = sk_name.get();
                        let desc = sk_desc.get();
                        let body = sk_body.get();
                        let scs = sk_scenes.get();
                        if name.trim().is_empty() || body.trim().is_empty() {
                            set_toast.set(Some(t("请填写小写英文 Skill 名与正文", "Please enter a lowercase skill slug and body").into()));
                            return;
                        }
                        let ok_msg = t("Skill 已创建（可在工作台一键同步到已挂载 Harness）", "Skill created (sync harnesses from Workspace)").to_string();
                        let err_msg = t("创建失败，请检查名称格式（小写字母/数字/-）", "Failed; use lowercase letters, digits, '-' or '_'").to_string();
                        spawn_local(async move {
                            let resp = Request::post("/api/skills")
                                .json(&json!({"name": name, "description": desc, "scenes": scs, "body": body}))
                                .unwrap()
                                .send()
                                .await;
                            match resp {
                                Ok(r) if r.ok() => {
                                    set_sk_name.set(String::new());
                                    set_sk_desc.set(String::new());
                                    set_sk_body.set(String::new());
                                    set_toast.set(Some(ok_msg));
                                }
                                _ => set_toast.set(Some(err_msg)),
                            }
                            on_hub_changed.run(());
                        });
                    }>{move || t("创建 Skill", "Create Skill")}</button>
                </div>

                <div class="card">
                    <h3>{move || t("已收录 Skills（支持在线编辑 SKILL.md 与归属场景）", "Canonical Skills (Editable)")}</h3>
                    <Show when=move || skills.get().is_empty()>
                        <div class="muted">{move || t("暂无 Skill，可在上方创建或批量纳管本机技能。", "No skills yet.")}</div>
                    </Show>
                    <For
                        each=move || skills.get()
                        key=|s| format!("{}:{}:{}", s.name, s.scenes.join(","), s.description)
                        children=move |s| {
                            let s_edit = s.name.clone();
                            let s_del = s.name.clone();
                            let ck = format!("skill:{}", s.name);
                            let ck_chk = ck.clone();
                            let ck_set = ck.clone();
                            view! {
                                <div class="list-item row">
                                    <div>
                                        <strong>{s.name.clone()}</strong>
                                        " "<span class="pill accent">{s.scenes.join(", ")}</span>
                                        <div class="muted" style="margin-top:3px;">{s.description}</div>
                                    </div>
                                    <div class="row-start">
                                        <button class="btn secondary sm" on:click=move |_| {
                                            let nm = s_edit.clone();
                                            spawn_local(async move {
                                                if let Ok(r) = Request::get(&format!("/api/skills/{nm}")).send().await {
                                                    if let Ok(v) = r.json::<Value>().await {
                                                        let desc = v["skill"]["description"].as_str().unwrap_or("").to_string();
                                                        let scs = serde_json::from_value::<Vec<String>>(v["skill"]["scenes"].clone()).unwrap_or_else(|_| vec!["core".into()]);
                                                        let body = v["body"].as_str().or_else(|| v["content"].as_str()).unwrap_or("").to_string();
                                                        set_skill_edit_desc.set(desc);
                                                        set_skill_edit_scenes.set(scs);
                                                        set_skill_edit_body.set(body);
                                                        set_skill_edit_name.set(Some(nm));
                                                    }
                                                }
                                            });
                                        }>{move || t("编辑 SKILL.md", "Edit Skill")}</button>

                                        {move || if confirm_del_key.get().as_deref() == Some(ck_chk.as_str()) {
                                            let nm = s_del.clone();
                                            let msg = t("Skill 已删除", "Skill deleted").to_string();
                                            view! {
                                                <div class="row-start">
                                                    <button class="btn danger sm" on:click=move |_| {
                                                        let nm2 = nm.clone();
                                                        let m = msg.clone();
                                                        set_confirm_del_key.set(None);
                                                        spawn_local(async move {
                                                            let _ = Request::delete(&format!("/api/skills/{nm2}")).send().await;
                                                            set_toast.set(Some(m));
                                                            on_hub_changed.run(());
                                                        });
                                                    }>{move || t("确认删除", "Confirm")}</button>
                                                    <button class="btn secondary sm" on:click=move |_| set_confirm_del_key.set(None)>
                                                        {move || t("取消", "Cancel")}
                                                    </button>
                                                </div>
                                            }.into_any()
                                        } else {
                                            let key = ck_set.clone();
                                            view! {
                                                <button class="btn danger sm" on:click=move |_| set_confirm_del_key.set(Some(key.clone()))>
                                                    {move || t("删除", "Delete")}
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

            // =================================================================
            // SUBTAB 3: Scenes (Create, Edit, Reference-Protected Delete)
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Scenes>
                <div class="card">
                    <div class="row" style="margin-bottom:10px;">
                        <h3 style="margin:0;">
                            {move || if let Some(eid) = editing_scene_id.get() {
                                if lang.get() == Lang::Zh {
                                    format!("编辑场景：{eid}")
                                } else {
                                    format!("Edit Scene: {eid}")
                                }
                            } else {
                                t("新建自定义场景（如 indie-dev / writing / finance）", "Create Custom Scene").to_string()
                            }}
                        </h3>
                        <Show when=move || editing_scene_id.get().is_some()>
                            <button class="btn secondary sm" on:click=move |_| {
                                set_editing_scene_id.set(None);
                                set_sc_id.set(String::new());
                                set_sc_name.set(String::new());
                                set_sc_desc.set(String::new());
                                set_sc_inherits.set("core".into());
                                set_sc_budget.set("1800".into());
                                set_sc_vault.set("deny".into());
                            }>{move || t("取消编辑", "Cancel Edit")}</button>
                        </Show>
                    </div>
                    <div class="form-grid">
                        <input
                            type="text"
                            placeholder=move || t("场景 ID（如 indie-dev）", "Scene ID (e.g. indie-dev)")
                            prop:disabled=move || editing_scene_id.get().is_some()
                            prop:value=move || sc_id.get()
                            on:input=move |ev| set_sc_id.set(event_target_value(&ev))
                        />
                        <input
                            type="text"
                            placeholder=move || t("显示名称（如 独立开发）", "Display Name")
                            prop:value=move || sc_name.get()
                            on:input=move |ev| set_sc_name.set(event_target_value(&ev))
                        />
                        <input
                            type="text"
                            placeholder=move || t("继承父场景（默认 core）", "Inherits (default: core)")
                            prop:disabled=move || editing_scene_id.get().as_deref() == Some("core")
                            prop:value=move || sc_inherits.get()
                            on:input=move |ev| set_sc_inherits.set(event_target_value(&ev))
                        />
                        <input
                            type="number"
                            placeholder=move || t("Token 预算", "Token Budget")
                            prop:value=move || sc_budget.get()
                            on:input=move |ev| set_sc_budget.set(event_target_value(&ev))
                        />
                        <select
                            prop:value=move || sc_vault.get()
                            on:change=move |ev| set_sc_vault.set(event_target_value(&ev))
                        >
                            <option value="deny">{move || t("默认 Vault: deny", "Default Vault: deny")}</option>
                            <option value="metadata-only">{move || t("默认 Vault: metadata-only", "Default Vault: metadata-only")}</option>
                            <option value="ask-each-time">{move || t("默认 Vault: ask-each-time", "Default Vault: ask-each-time")}</option>
                        </select>
                    </div>
                    <input
                        type="text"
                        style="width:100%; margin-bottom:10px;"
                        placeholder=move || t("场景描述（供自动提炼器做场景归类）", "Scene description (used by distiller for scene tagging)")
                        prop:value=move || sc_desc.get()
                        on:input=move |ev| set_sc_desc.set(event_target_value(&ev))
                    />
                    <button class="btn" on:click=move |_| {
                        let edit_id = editing_scene_id.get();
                        let id = sc_id.get();
                        let name = sc_name.get();
                        let desc = sc_desc.get();
                        let inh: Vec<String> = sc_inherits.get().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                        let budget: usize = sc_budget.get().parse().unwrap_or(1800);
                        let vault = sc_vault.get();
                        let ok_msg = if edit_id.is_some() {
                            t("场景已更新", "Scene updated").to_string()
                        } else {
                            t("新场景已创建", "Scene created").to_string()
                        };
                        spawn_local(async move {
                            let resp = if let Some(eid) = edit_id {
                                Request::put(&format!("/api/scenes/{eid}"))
                                    .json(&json!({"name": name, "description": desc, "inherits": inh, "token_budget": budget, "vault_access": vault}))
                                    .unwrap()
                                    .send()
                                    .await
                            } else {
                                Request::post("/api/scenes")
                                    .json(&json!({"id": id, "name": name, "description": desc, "inherits": inh, "token_budget": budget, "vault_access": vault}))
                                    .unwrap()
                                    .send()
                                    .await
                            };
                            match resp {
                                Ok(r) if r.ok() => {
                                    set_editing_scene_id.set(None);
                                    set_sc_id.set(String::new());
                                    set_sc_name.set(String::new());
                                    set_sc_desc.set(String::new());
                                    set_sc_inherits.set("core".into());
                                    set_sc_budget.set("1800".into());
                                    set_sc_vault.set("deny".into());
                                    set_toast.set(Some(ok_msg));
                                }
                                Ok(r) => {
                                    let err = r.json::<Value>().await.ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| "Failed".into());
                                    set_toast.set(Some(err));
                                }
                                Err(e) => set_toast.set(Some(format!("{e}"))),
                            }
                            on_hub_changed.run(());
                        });
                    }>{move || if editing_scene_id.get().is_some() { t("保存修改", "Save Changes") } else { t("创建场景", "Create Scene") }}</button>
                </div>

                <div class="card">
                    <h3>{move || t("全部场景（删除前自动检查引用保护）", "All Scenes (Reference-Protected Delete)")}</h3>
                    <For
                        each=move || scenes.get()
                        key=|s| format!("{}:{}:{}:{}", s.id, s.name, s.token_budget, s.inherits.join(","))
                        children=move |s| {
                            let sid_del = s.id.clone();
                            let s_edit = s.clone();
                            let is_core = s.id == "core";
                            let ck = format!("scene:{}", s.id);
                            let ck_chk = ck.clone();
                            let ck_set = ck.clone();
                            view! {
                                <div class="list-item row">
                                    <div>
                                        <strong>{s.name}</strong>
                                        " "<span class="pill accent">{s.id}</span>
                                        " "<span class="pill">{format!("{} tok", s.token_budget)}</span>
                                        " "<span class="pill">{format!("vault: {}", s.defaults.vault_access)}</span>
                                        {if !s.inherits.is_empty() { format!(" · inherits: {}", s.inherits.join(", ")) } else { String::new() }}
                                        <div class="muted" style="margin-top:3px;">{s.description}</div>
                                    </div>
                                    <div class="row-start">
                                        <button class="btn secondary sm" on:click=move |_| {
                                            set_editing_scene_id.set(Some(s_edit.id.clone()));
                                            set_sc_id.set(s_edit.id.clone());
                                            set_sc_name.set(s_edit.name.clone());
                                            set_sc_desc.set(s_edit.description.clone());
                                            set_sc_inherits.set(s_edit.inherits.join(","));
                                            set_sc_budget.set(s_edit.token_budget.to_string());
                                            set_sc_vault.set(s_edit.defaults.vault_access.clone());
                                        }>{move || t("编辑", "Edit")}</button>

                                        {(!is_core).then(|| {
                                            view! {
                                                {move || if confirm_del_key.get().as_deref() == Some(ck_chk.as_str()) {
                                                    let id = sid_del.clone();
                                                    let ok_msg = t("场景已删除", "Scene deleted").to_string();
                                                    view! {
                                                        <div class="row-start">
                                                            <button class="btn danger sm" on:click=move |_| {
                                                                let id2 = id.clone();
                                                                let ok = ok_msg.clone();
                                                                set_confirm_del_key.set(None);
                                                                spawn_local(async move {
                                                                    if let Ok(r) = Request::delete(&format!("/api/scenes/{id2}")).send().await {
                                                                        if r.ok() {
                                                                            set_toast.set(Some(ok));
                                                                        } else if let Ok(v) = r.json::<Value>().await {
                                                                            if let Some(err) = v["error"].as_str() {
                                                                                set_toast.set(Some(err.to_string()));
                                                                            }
                                                                        }
                                                                    }
                                                                    on_hub_changed.run(());
                                                                });
                                                            }>{move || t("确认删除", "Confirm")}</button>
                                                            <button class="btn secondary sm" on:click=move |_| set_confirm_del_key.set(None)>
                                                                {move || t("取消", "Cancel")}
                                                            </button>
                                                        </div>
                                                    }.into_any()
                                                } else {
                                                    let key = ck_set.clone();
                                                    view! {
                                                        <button class="btn danger sm" on:click=move |_| set_confirm_del_key.set(Some(key.clone()))>
                                                            {move || t("删除", "Delete")}
                                                        </button>
                                                    }.into_any()
                                                }}
                                            }
                                        })}
                                    </div>
                                </div>
                            }
                        }
                    />
                </div>
            </Show>

            // =================================================================
            // MODAL: Edit Context Item (L1/L2)
            // =================================================================
            <Show when=move || editing_item.get().is_some()>
                {move || editing_item.get().map(|(k, id)| {
                    let k_save = k.clone();
                    let id_save = id.clone();
                    view! {
                        <div class="modal-backdrop" on:click=move |_| set_editing_item.set(None)>
                            <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                <div class="row" style="margin-bottom:12px;">
                                    <h3 style="margin:0;">{format!("{} · {k}/{id}", t("编辑上下文条目", "Edit Context Item"))}</h3>
                                    <button class="btn secondary sm" on:click=move |_| set_editing_item.set(None)>"×"</button>
                                </div>
                                <div class="form-grid">
                                    <input
                                        type="text"
                                        prop:value=move || ed_title.get()
                                        on:input=move |ev| set_ed_title.set(event_target_value(&ev))
                                    />
                                    <select prop:value=move || ed_priority.get() on:change=move |ev| set_ed_priority.set(event_target_value(&ev))>
                                        <option value="critical">"Critical"</option>
                                        <option value="high">"High"</option>
                                        <option value="normal">"Normal"</option>
                                        <option value="low">"Low"</option>
                                    </select>
                                </div>
                                <div class="chips" style="margin-bottom:10px;">
                                    <For
                                        each=move || scenes.get()
                                        key=|s| s.id.clone()
                                        children=move |s| {
                                            let sid = s.id.clone();
                                            let sid_c = sid.clone();
                                            view! {
                                                <button
                                                    class=move || if ed_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                                    on:click=move |_| set_ed_scenes.update(|v| {
                                                        if let Some(p) = v.iter().position(|x| x == &sid) {
                                                            if v.len() > 1 { v.remove(p); }
                                                        } else {
                                                            v.push(sid.clone());
                                                        }
                                                    })
                                                >{s.id}</button>
                                            }
                                        }
                                    />
                                </div>
                                <textarea
                                    rows="5"
                                    style="width:100%; margin-bottom:12px;"
                                    prop:value=move || ed_body.get()
                                    on:input=move |ev| set_ed_body.set(event_target_value(&ev))
                                ></textarea>
                                <div class="row">
                                    <span class="muted">{move || t("保存后将刷新检索索引并标记关联 Harness 待同步。", "Updates search index and marks affected harnesses for sync.")}</span>
                                    <button class="btn" on:click=move |_| {
                                        let kk = k_save.clone();
                                        let ii = id_save.clone();
                                        let title = ed_title.get();
                                        let body = ed_body.get();
                                        let priority = ed_priority.get();
                                        let scs = ed_scenes.get();
                                        let msg = t("条目已更新", "Item updated").to_string();
                                        spawn_local(async move {
                                            let resp = Request::put(&format!("/api/items/{kk}/{ii}"))
                                                .json(&json!({"title": title, "body": body, "priority": priority, "scenes": scs}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            if matches!(resp, Ok(r) if r.ok()) {
                                                set_editing_item.set(None);
                                                set_toast.set(Some(msg));
                                                on_hub_changed.run(());
                                            }
                                        });
                                    }>{move || t("保存修改", "Save Changes")}</button>
                                </div>
                            </div>
                        </div>
                    }
                })}
            </Show>

            // =================================================================
            // MODAL: Edit Skill (SKILL.md + Scenes)
            // =================================================================
            <Show when=move || skill_edit_name.get().is_some()>
                {move || skill_edit_name.get().map(|nm| {
                    let nm_save = nm.clone();
                    view! {
                        <div class="modal-backdrop" on:click=move |_| set_skill_edit_name.set(None)>
                            <div class="modal-panel" on:click=move |ev| ev.stop_propagation()>
                                <div class="row" style="margin-bottom:10px;">
                                    <h3 style="margin:0;">{format!("SKILL.md · {nm}")}</h3>
                                    <button class="btn secondary sm" on:click=move |_| set_skill_edit_name.set(None)>"×"</button>
                                </div>
                                <input
                                    type="text"
                                    style="width:100%; margin-bottom:10px;"
                                    placeholder=move || t("Skill 触发描述", "Skill description")
                                    prop:value=move || skill_edit_desc.get()
                                    on:input=move |ev| set_skill_edit_desc.set(event_target_value(&ev))
                                />
                                <div class="chips" style="margin-bottom:10px;">
                                    <For
                                        each=move || scenes.get()
                                        key=|s| s.id.clone()
                                        children=move |s| {
                                            let sid = s.id.clone();
                                            let sid_c = sid.clone();
                                            view! {
                                                <button
                                                    class=move || if skill_edit_scenes.get().contains(&sid_c) { "chip selected" } else { "chip" }
                                                    on:click=move |_| set_skill_edit_scenes.update(|v| {
                                                        if let Some(p) = v.iter().position(|x| x == &sid) {
                                                            if v.len() > 1 { v.remove(p); }
                                                        } else {
                                                            v.push(sid.clone());
                                                        }
                                                    })
                                                >{s.id}</button>
                                            }
                                        }
                                    />
                                </div>
                                <textarea
                                    class="code-editor"
                                    style="margin-bottom:12px;"
                                    prop:value=move || skill_edit_body.get()
                                    on:input=move |ev| set_skill_edit_body.set(event_target_value(&ev))
                                ></textarea>
                                <div class="row">
                                    <span class="muted">{move || t("修改归属场景后，可在工作台一键重新同步软链。", "After changing scenes, sync harnesses from Workspace.")}</span>
                                    <button class="btn" on:click=move |_| {
                                        let name = nm_save.clone();
                                        let desc = skill_edit_desc.get();
                                        let scs = skill_edit_scenes.get();
                                        let body = skill_edit_body.get();
                                        let msg = t("Skill 已保存", "Skill updated").to_string();
                                        spawn_local(async move {
                                            let resp = Request::put(&format!("/api/skills/{name}"))
                                                .json(&json!({"description": desc, "scenes": scs, "body": body}))
                                                .unwrap()
                                                .send()
                                                .await;
                                            if matches!(resp, Ok(r) if r.ok()) {
                                                set_skill_edit_name.set(None);
                                                set_toast.set(Some(msg));
                                                on_hub_changed.run(());
                                            }
                                        });
                                    }>{move || t("保存 Skill", "Save Skill")}</button>
                                </div>
                            </div>
                        </div>
                    }
                })}
            </Show>
        </div>
    }
}
