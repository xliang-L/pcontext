use std::collections::HashSet;

use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::api::*;
use crate::i18n::Lang;
use crate::icons::*;
use crate::ux::{self, ReadMore};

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
    let (take_over, set_take_over) = signal(false);
    let (adopt_plan, set_adopt_plan) = signal(Option::<(Vec<String>, bool, bool)>::None);
    let (adopting, set_adopting) = signal(false);
    let (search_query, set_search_query) = signal(String::new());
    let (search_hits, set_search_hits) = signal(Option::<Vec<SearchHitDto>>::None);
    let (filter_scene, set_filter_scene) = signal(String::new());
    let (radar_filter, set_radar_filter) = signal(String::new());

    // Create / Edit Item modal state (List-first UX!)
    let (show_item_modal, set_show_item_modal) = signal(false);
    let (editing_item, set_editing_item) = signal(Option::<(String, String)>::None);
    let (item_kind, set_item_kind) = signal("methodology".to_string());
    let (item_priority, set_item_priority) = signal("high".to_string());
    let (item_title, set_item_title) = signal(String::new());
    let (item_scenes, set_item_scenes) = signal(vec!["coding".to_string()]);
    let (item_body, set_item_body) = signal(String::new());

    // 2-step delete confirmation key
    let (confirm_del_key, set_confirm_del_key) = signal(Option::<String>::None);

    // External skills radar selection + batch adopt
    let (adopt_scene, set_adopt_scene) = signal("coding".to_string());
    let (adopt_overwrite, set_adopt_overwrite) = signal(false);
    let (selected_ext_dirs, set_selected_ext_dirs) = signal(HashSet::<String>::new());

    // Create / Edit Skill modal
    let (show_skill_modal, set_show_skill_modal) = signal(false);
    let (editing_skill_name, set_editing_skill_name) = signal(Option::<String>::None);
    let (sk_name, set_sk_name) = signal(String::new());
    let (sk_desc, set_sk_desc) = signal(String::new());
    let (sk_scenes, set_sk_scenes) = signal(vec!["coding".to_string()]);
    let (sk_body, set_sk_body) = signal(String::new());

    // Create / Edit Scene modal
    let (show_scene_modal, set_show_scene_modal) = signal(false);
    let (editing_scene_id, set_editing_scene_id) = signal(Option::<String>::None);
    let (sc_id, set_sc_id) = signal(String::new());
    let (sc_name, set_sc_name) = signal(String::new());
    let (sc_desc, set_sc_desc) = signal(String::new());
    let (sc_inherits, set_sc_inherits) = signal("core".to_string());
    let (sc_budget, set_sc_budget) = signal("1800".to_string());
    let (sc_vault, set_sc_vault) = signal("deny".to_string());

    let open_new_item_modal = move || {
        set_editing_item.set(None);
        set_item_kind.set("methodology".into());
        set_item_priority.set("high".into());
        set_item_title.set(String::new());
        set_item_scenes.set(vec!["coding".into()]);
        set_item_body.set(String::new());
        set_show_item_modal.set(true);
    };

    let open_new_skill_modal = move || {
        set_editing_skill_name.set(None);
        set_sk_name.set(String::new());
        set_sk_desc.set(String::new());
        set_sk_scenes.set(vec!["coding".into()]);
        set_sk_body.set(String::new());
        set_show_skill_modal.set(true);
    };

    let open_new_scene_modal = move || {
        set_editing_scene_id.set(None);
        set_sc_id.set(String::new());
        set_sc_name.set(String::new());
        set_sc_desc.set(String::new());
        set_sc_inherits.set("core".into());
        set_sc_budget.set("1800".into());
        set_sc_vault.set("deny".into());
        set_show_scene_modal.set(true);
    };

    Effect::new(move |_| {
        let _ = filter_scene.get();
        let _ = items.get();
        set_search_hits.set(None);
    });
    let adopt = move |dirs: Vec<String>, overwrite: bool, take: bool| {
        if dirs.is_empty() || adopting.get() {
            return;
        }
        let sc = adopt_scene.get();
        let zh = lang.get() == Lang::Zh;
        let selections = dirs
            .into_iter()
            .map(|d| json!({"source_dir":d,"scenes":[sc]}))
            .collect::<Vec<_>>();
        set_adopting.set(true);
        spawn_local(async move {
            match ux::post(
                "/api/skills/adopt",
                json!({"selections":selections,"overwrite":overwrite,"take_over":take}),
            )
            .await
            {
                Ok(v) => {
                    let report = &v["report"];
                    let n = report["adopted"].as_array().map_or(0, Vec::len);
                    let skipped = report["skipped"].as_array().map_or(0, Vec::len);
                    let linked = report["linked"].as_array().map_or(0, Vec::len);
                    set_toast.set(Some(if zh {
                        format!("已导入 {n} 个，接管 {linked} 个，跳过 {skipped} 个")
                    } else {
                        format!("{n} imported · {linked} linked · {skipped} skipped")
                    }));
                    set_selected_ext_dirs.set(HashSet::new());
                    set_adopt_plan.set(None);
                    set_take_over.set(false);
                    set_adopt_overwrite.set(false);
                    on_hub_changed.run(());
                }
                Err(e) => {
                    set_toast.set(Some(e));
                    set_adopt_plan.set(None);
                }
            }
            set_adopting.set(false);
        });
    };
    let queue_adoption = move |dirs: Vec<String>, overwrite: bool, take: bool| {
        if dirs.is_empty() {
            set_toast.set(Some(t("请先勾选技能", "Select skills first").into()));
            return;
        }
        if overwrite || take {
            set_adopt_plan.set(Some((dirs, overwrite, take)));
        } else {
            adopt(dirs, false, false);
        }
    };

    view! {
        <div>
            // Page Header with Contextual Primary CTA
            <div class="page-header">
                <div>
                    <h2 class="page-title">{move || t("知识与技能", "Context & Skills")}</h2>
                    <div class="page-desc">
                        {move || t(
                            "管理长期偏好、工作准则和技能，按场景同步到工具。经历和照片请放在「个人记忆」。",
                            "Manage preferences, rules and skills by scene. Keep experiences and photos in Personal memories."
                        )}
                    </div>
                </div>
                <div>
                    {move || match subtab.get() {
                        AssetsSubTab::Context => view! {
                            <button class="btn sm" on:click=move |_| open_new_item_modal()>
                                {icon_plus()}
                                <span>{move || t("新建规则 / 偏好", "New Rule / Preference")}</span>
                            </button>
                        }.into_any(),
                        AssetsSubTab::Skills => view! {
                            <button class="btn sm" on:click=move |_| open_new_skill_modal()>
                                {icon_plus()}
                                <span>{move || t("新建 Skill", "New Skill")}</span>
                            </button>
                        }.into_any(),
                        AssetsSubTab::Scenes => view! {
                            <button class="btn sm" on:click=move |_| open_new_scene_modal()>
                                {icon_plus()}
                                <span>{move || t("新建场景", "New Scene")}</span>
                            </button>
                        }.into_any(),
                    }}
                </div>
            </div>

            // Crisp Segmented Subtabs
            <div class="segmented">
                <button
                    class=move || if subtab.get() == AssetsSubTab::Context { "seg-btn active" } else { "seg-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Context)
                >
                    <span>{move || t("偏好与准则", "Preferences & Rules")}</span>
                    <span class="pill">{move || items.get().len()}</span>
                </button>
                <button
                    class=move || if subtab.get() == AssetsSubTab::Skills { "seg-btn active" } else { "seg-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Skills)
                >
                    <span>{move || t("Skills 技能库", "Skills")}</span>
                    <span class="pill">{move || skills.get().len()}</span>
                </button>
                <button
                    class=move || if subtab.get() == AssetsSubTab::Scenes { "seg-btn active" } else { "seg-btn" }
                    on:click=move |_| set_subtab.set(AssetsSubTab::Scenes)
                >
                    <span>{move || t("场景隔离", "Scenes")}</span>
                    <span class="pill">{move || scenes.get().len()}</span>
                </button>
            </div>

            // =================================================================
            // SUBTAB 1: MEMORIES & RULES (Pure Search + List!)
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Context>
                <div class="row" style="margin-bottom:14px;">
                    <div class="search-box">
                        {icon_search()}
                        <input
                            type="text"
                            id="context-query" data-enter="context-submit"
                            placeholder=move || t("搜索规则或偏好，按回车检索", "Search preferences and rules")
                            prop:value=move || search_query.get()
                            on:input=move |ev| {set_search_query.set(event_target_value(&ev));set_search_hits.set(None);}
                        />
                    </div>
                    <button id="context-submit" class="btn secondary sm" on:click=move |_| {
                        let q=search_query.get().trim().to_string();
                        if q.is_empty(){set_search_hits.set(None);return;}
                        let scene=filter_scene.get();
                        let url=format!("/api/search?q={}&scenes={}",js_sys::encode_uri_component(&q),js_sys::encode_uri_component(&scene));
                        spawn_local(async move{
                            match ux::read_response(Request::get(&url).send().await).await {
                                Ok(v) if search_query.get_untracked().trim()==q && filter_scene.get_untracked()==scene=>{
                                    if let Ok(hits)=serde_json::from_value::<Vec<SearchHitDto>>(v["hits"].clone()){set_search_hits.set(Some(hits));}
                                }
                                Err(e)=>set_toast.set(Some(e)),_=>{}
                            }
                        });
                    }>{move || t("检索", "Search")}</button>
                    <Show when=move || search_hits.get().is_some()>
                        <button class="btn ghost sm" on:click=move |_| {
                            set_search_query.set(String::new());
                            set_search_hits.set(None);
                        }>{move || t("清除", "Clear")}</button>
                    </Show>
                    <label class="row-start subtle" style="cursor:pointer;">
                        <input
                            type="checkbox"
                            class="checkbox-input"
                            prop:checked=move || include_archived.get()
                            on:change=move |_| {
                                set_include_archived.update(|v| *v = !*v);
                                on_hub_changed.run(());
                            }
                        />
                        <span>{move || t("含已归档", "Show Archived")}</span>
                    </label>
                </div>

                <div class="chips" style="margin-bottom:14px;">
                    <button
                        class=move || if filter_scene.get().is_empty() { "chip selected" } else { "chip" }
                        on:click=move |_| set_filter_scene.set(String::new())
                    >{move || t("全部场景", "All")}</button>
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

                <Show when=move || search_hits.get().is_some()>
                    <div class="card card-flush" style="margin-bottom:16px;">
                        <div class="card-header">
                            <h3>{move || t("检索结果", "Search Results")}</h3>
                            <button class="btn ghost xs" on:click=move |_| set_search_hits.set(None)>"×"</button>
                        </div>
                        <Show when=move || search_hits.get().map(|h| h.is_empty()).unwrap_or(false)>
                            <div class="empty-state" style="padding:24px;">
                                <div class="empty-sub">{move || t("未找到匹配条目。", "No matching results.")}</div>
                            </div>
                        </Show>
                        <For
                            each=move || search_hits.get().unwrap_or_default()
                            key=|h| (h.kind.clone(),h.id.clone(),h.snippet.clone())
                            children=move |h| view! {
                                <div class="list-row">
                                    <div class="list-row-body">
                                        <div class="row-start" style="gap:6px; margin-bottom:3px;">
                                            <span class="pill accent">{h.kind}</span>
                                            <span class="pill">{h.priority}</span>
                                            <strong>{h.title}</strong>
                                            <span class="subtle mono">{format!("[{}]", h.scenes.join(", "))}</span>
                                        </div>
                                        <ReadMore text=h.snippet lang=lang/>
                                    </div>
                                </div>
                            }
                        />
                    </div>
                </Show>

                <div class="card card-flush">
                    <Show when=move || items.get().is_empty()>
                        <div class="empty-state">
                            <div class="empty-icon">{icon_layers()}</div>
                            <div class="empty-title">{move || t("还没有长期偏好或行为准则", "No preferences or rules yet")}</div>
                            <div class="empty-sub">
                                {move || t(
                                    "点击右上角新建一条跨工具复用的准则，或前往「指令文件」反向吸收已有的 CLAUDE.md / AGENTS.md。",
                                    "Create your first reusable rule or absorb existing instructions from Agent Files."
                                )}
                            </div>
                            <button class="btn sm" on:click=move |_| open_new_item_modal()>
                                {icon_plus()}
                                <span>{move || t("新建第一条规则", "Create First Rule")}</span>
                            </button>
                        </div>
                    </Show>

                    <For
                        each={move || {
                            let f = filter_scene.get();
                            items.get().into_iter().filter(|i| f.is_empty() || i.scenes.contains(&f)).collect::<Vec<_>>()
                        }}
                        key=|i| (i.kind.clone(),i.id.clone(),i.updated_at.clone())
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
                            let ck = format!("item:{}:{}", i.kind, i.id);
                            let ck_chk = ck.clone();
                            let ck_set = ck.clone();

                            view! {
                                <div class=if is_archived { "list-row item-archived" } else { "list-row" }>
                                    <div class="list-row-body">
                                        <div class="row-start" style="gap:6px; margin-bottom:4px;">
                                            <span class=if i.kind == "methodology" { "pill accent" } else { "pill" }>
                                                {
                                                    let is_meth = i.kind == "methodology";
                                                    move || if is_meth { t("准则 L2", "Rule L2") } else { t("偏好 L1", "Preference L1") }
                                                }
                                            </span>
                                            <span class=if i.priority == "critical" { "pill danger" } else if i.priority == "high" { "pill warn" } else { "pill" }>
                                                {i.priority.clone()}
                                            </span>
                                            {is_archived.then(|| view! { <span class="pill">{move || t("已归档", "Archived")}</span> })}
                                            <strong style="font-size:13.5px;">{i.title}</strong>
                                        </div>
                                        <ReadMore text=i.body lang=lang/>
                                        <div class="subtle mono" style="margin-top:5px;">
                                            {format!("[{}]", i.scenes.join(", "))}
                                        </div>
                                    </div>
                                    <div class="list-row-actions">
                                        <button class="btn secondary xs" on:click=move |_| {
                                            set_editing_item.set(Some((edit_k.clone(), edit_id.clone())));
                                            set_item_kind.set(edit_k.clone());
                                            set_item_title.set(edit_t.clone());
                                            set_item_priority.set(edit_p.clone());
                                            set_item_scenes.set(edit_s.clone());
                                            set_item_body.set(edit_b.clone());
                                            set_show_item_modal.set(true);
                                        }>{move || t("编辑", "Edit")}</button>

                                        <button class="btn ghost xs" on:click=move |_| {
                                            let k = arch_k.clone();
                                            let id = arch_id.clone();
                                            let next_status = if is_archived { "active" } else { "archived" };
                                            let msg = if is_archived {
                                                t("已恢复生效", "Restored").to_string()
                                            } else {
                                                t("已归档", "Archived").to_string()
                                            };
                                            spawn_local(async move {
                                                if let Err(e)=crate::ux::read_response(Request::put(&format!("/api/items/{k}/{id}"))
                                                    .json(&json!({"status": next_status}))
                                                    .unwrap()
                                                    .send()
                                                    .await).await{set_toast.set(Some(e));return;}
                                                set_toast.set(Some(msg));
                                                on_hub_changed.run(());
                                            });
                                        }>{move || if is_archived { t("恢复", "Restore") } else { t("归档", "Archive") }}</button>

                                        {move || if confirm_del_key.get().as_deref() == Some(ck_chk.as_str()) {
                                            let k = del_k.clone();
                                            let id = del_id.clone();
                                            let msg = t("已删除", "Deleted").to_string();
                                            view! {
                                                <div class="row-start" style="gap:4px;">
                                                    <button class="btn danger xs" on:click=move |_| {
                                                        let k2 = k.clone();
                                                        let id2 = id.clone();
                                                        let m = msg.clone();
                                                        set_confirm_del_key.set(None);
                                                        spawn_local(async move {
                                                            if let Err(e)=crate::ux::read_response(Request::delete(&format!("/api/items/{k2}/{id2}")).send().await).await{set_toast.set(Some(e));return;}
                                                            set_toast.set(Some(m));
                                                            on_hub_changed.run(());
                                                        });
                                                    }>{move || t("确认删除", "Confirm")}</button>
                                                    <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(None)>
                                                        {move || t("取消", "Cancel")}
                                                    </button>
                                                </div>
                                            }.into_any()
                                        } else {
                                            let key = ck_set.clone();
                                            view! {
                                                <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(Some(key.clone()))>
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
            // SUBTAB 2: SKILLS STUDIO + CLEAN 2-LINE-CLAMPED RADAR
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Skills>
                // 1. Canonical PContext Skills
                <div class="card card-flush" style="margin-bottom:18px;">
                    <div class="card-header">
                        <h3>{move || t("已纳管 Skills（跨工具共享）", "Managed Skills")}</h3>
                        <span class="subtle">{move || format!("{} {}", skills.get().len(), t("个技能包", "bundle(s)"))}</span>
                    </div>
                    <Show when=move || skills.get().is_empty()>
                        <div class="empty-state" style="padding:28px 20px;">
                            <div class="empty-title">{move || t("暂未纳管任何 Skill", "No Managed Skills Yet")}</div>
                            <div class="empty-sub">{move || t("从下方本机雷达一键批量纳管已有 Skills，或点击右上角新建。", "Adopt existing skills from the local radar below, or create a new one.")}</div>
                        </div>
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
                                <div class="list-row">
                                    <div class="list-row-body">
                                        <div class="row-start" style="gap:6px; margin-bottom:3px;">
                                            <strong>{s.name.clone()}</strong>
                                            <span class="pill accent">{s.scenes.join(", ")}</span>
                                        </div>
                                        <ReadMore text=s.description lang=lang/>
                                    </div>
                                    <div class="list-row-actions">
                                        <button class="btn secondary xs" on:click=move |_| {
                                            let nm = s_edit.clone();
                                            spawn_local(async move {
                                                if let Ok(r) = Request::get(&format!("/api/skills/{nm}")).send().await {
                                                    if let Ok(v) = r.json::<Value>().await {
                                                        let desc = v["skill"]["description"].as_str().unwrap_or("").to_string();
                                                        let scs = serde_json::from_value::<Vec<String>>(v["skill"]["scenes"].clone()).unwrap_or_else(|_| vec!["core".into()]);
                                                        let body = v["body"].as_str().or_else(|| v["content"].as_str()).unwrap_or("").to_string();
                                                        set_editing_skill_name.set(Some(nm.clone()));
                                                        set_sk_name.set(nm);
                                                        set_sk_desc.set(desc);
                                                        set_sk_scenes.set(scs);
                                                        set_sk_body.set(body);
                                                        set_show_skill_modal.set(true);
                                                    }
                                                }
                                            });
                                        }>{move || t("编辑", "Edit")}</button>

                                        {move || if confirm_del_key.get().as_deref() == Some(ck_chk.as_str()) {
                                            let nm = s_del.clone();
                                            let msg = t("Skill 已删除", "Skill deleted").to_string();
                                            view! {
                                                <div class="row-start" style="gap:4px;">
                                                    <button class="btn danger xs" on:click=move |_| {
                                                        let nm2 = nm.clone();
                                                        let m = msg.clone();
                                                        set_confirm_del_key.set(None);
                                                        spawn_local(async move {
                                                            if let Err(e)=crate::ux::read_response(Request::delete(&format!("/api/skills/{nm2}")).send().await).await{set_toast.set(Some(e));return;}
                                                            set_toast.set(Some(m));
                                                            on_hub_changed.run(());
                                                        });
                                                    }>{move || t("确认删除", "Confirm")}</button>
                                                    <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(None)>
                                                        {move || t("取消", "Cancel")}
                                                    </button>
                                                </div>
                                            }.into_any()
                                        } else {
                                            let key = ck_set.clone();
                                            view! {
                                                <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(Some(key.clone()))>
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

                // 2. External Skills Radar (Compact 2-line rows + Instant Search + Aligned Checkboxes!)
                <div class="card card-flush">
                    <div class="card-header">
                        <div>
                            <h3>{move || t("本机外部 Skills 雷达", "External Skills Radar")}</h3>
                            <div class="subtle">{move || t("默认复制到技能库。接管会先备份原目录，以后只需在这里编辑。", "Import a copy or back up and link the source to edit it here.")}</div>
                        </div>
                        <div class="row-start">
                            <span class="subtle">{move || t("纳管到：", "Scene:")}</span>
                            <select
                                style="padding:5px 9px; font-size:12px;"
                                prop:value=move || adopt_scene.get()
                                on:change=move |ev| set_adopt_scene.set(event_target_value(&ev))
                            >
                                <For
                                    each=move || scenes.get()
                                    key=|s| s.id.clone()
                                    children=move |s| {
                                        let val = s.id.clone();
                                        let id=val.clone(); view! { <option value=val selected=move||adopt_scene.get()==id>{s.id}</option> }
                                    }
                                />
                            </select>
                            <label class="row-start subtle" style="cursor:pointer; gap:5px;">
                                <input
                                    type="checkbox"
                                    class="checkbox-input"
                                    style="margin-top:0;"
                                    prop:checked=move || adopt_overwrite.get()
                                    on:change=move |_| set_adopt_overwrite.update(|v| *v = !*v)
                                />
                                <span>{move || t("用本机版覆盖库中版本", "Replace library copies")}</span>
                            </label>
                            <label class="row-start subtle" style="cursor:pointer;gap:5px;">
                                <input type="checkbox" class="checkbox-input" prop:checked=move||take_over.get() on:change=move |_|{
                                    set_take_over.update(|v|*v = !*v);
                                    if take_over.get_untracked() {
                                        ext_skills.with_untracked(|skills|set_selected_ext_dirs.update(|dirs|
                                            dirs.retain(|dir| skills.iter().any(|s|s.source_dir==*dir && s.can_take_over))
                                        ));
                                    }
                                }/>
                                <span>{move||t("备份并接管原目录","Back up and link sources")}</span>
                            </label>
                            <button class="btn secondary xs" on:click=move |_| {
                                let overwrite = adopt_overwrite.get();
                                let q = radar_filter.get().to_ascii_lowercase();
                                let all: HashSet<String> = ext_skills
                                    .get()
                                    .into_iter()
                                    .filter(|s| (!take_over.get() || s.can_take_over) && (overwrite || take_over.get() || !s.already_in_pcontext) && (q.is_empty() || s.name.to_ascii_lowercase().contains(&q) || s.description.to_ascii_lowercase().contains(&q)))
                                    .map(|s| s.source_dir)
                                    .collect();
                                set_selected_ext_dirs.set(all);
                            }>{move || t("全选当前", "Select All")}</button>
                            <button class="btn ok xs" disabled=move||adopting.get()||selected_ext_dirs.with(HashSet::is_empty) on:click=move |_| {
                                queue_adoption(selected_ext_dirs.get().into_iter().collect(),adopt_overwrite.get(),take_over.get());
                            }>{move || format!("{} ({})", t("批量纳管", "Adopt Selected"), selected_ext_dirs.get().len())}</button>
                        </div>
                    </div>

                    <Show when=move||adopt_plan.get().is_some()>
                        {move||adopt_plan.get().map(|(dirs,overwrite,take)|view!{
                            <div class="confirm-strip">
                                <strong>{format!("{} · {}",t("确认变更","Review changes"),dirs.len())}</strong>
                                <div class="mono">{dirs.join(" · ")}</div>
                                <p>{if overwrite{t("用本机文件更新技能库。旧版会移至备份目录。","Replace library versions from these sources. Previous versions will be backed up.")}
                                    else{t("已有同名技能时，保留库中版本。","Keep the library version when names collide.")}}</p>
                                {take.then(||view!{<p>{t("原目录会备份并改为软链接。断开工具时自动恢复。","Back up and replace the source with a link. Detach restores the original.")}</p>})}
                                <div class="row-start">
                                    <button class="btn sm" disabled=move||adopting.get() on:click=move |_|adopt(dirs.clone(),overwrite,take)>{move||t("确认执行","Confirm")}</button>
                                    <button class="btn secondary sm" data-dismiss="" on:click=move |_|set_adopt_plan.set(None)>{move||t("取消","Cancel")}</button>
                                </div>
                            </div>
                        })}
                    </Show>
                    // Live Filter Box inside Radar
                    <div style="padding:10px 18px; border-bottom:1px solid var(--border-subtle); background:var(--bg-subtle);">
                        <div class="search-box">
                            {icon_search()}
                            <input
                                type="text"
                                placeholder=move || t("快速过滤本机 Skills 名称或描述...", "Filter discovered local skills...")
                                prop:value=move || radar_filter.get()
                                on:input=move |ev| set_radar_filter.set(event_target_value(&ev))
                            />
                        </div>
                    </div>

                    <Show when=move || ext_skills.get().is_empty()>
                        <div class="empty-state" style="padding:28px 20px;">
                            <div class="empty-sub">{move || t("未在其他 Harness 目录发现外部 Skill。", "No external skills discovered.")}</div>
                        </div>
                    </Show>

                    <For
                        each={move || {
                            let q = radar_filter.get().to_ascii_lowercase();
                            ext_skills
                                .get()
                                .into_iter()
                                .filter(|s| q.is_empty() || s.name.to_ascii_lowercase().contains(&q) || s.description.to_ascii_lowercase().contains(&q))
                                .collect::<Vec<_>>()
                        }}
                        key=|s| format!("{}:{}:{}", s.source_dir, s.already_in_pcontext, s.can_take_over)
                        children=move |s| {
                            let src = s.source_dir.clone();
                            let src_chk = src.clone();
                            let src_tog = src.clone();
                            let already = s.already_in_pcontext;
                            let eligible = s.can_take_over;
                            view! {
                                <div class="list-row">
                                    <div class="list-row-left">
                                        <input
                                            type="checkbox"
                                            class="checkbox-input"
                                            prop:checked=move || selected_ext_dirs.get().contains(&src_chk)
                                            disabled=move || take_over.get() && !eligible
                                            on:change=move |_| {
                                                let key = src_tog.clone();
                                                set_selected_ext_dirs.update(|set| {
                                                    if !set.remove(&key) {
                                                        set.insert(key);
                                                    }
                                                });
                                            }
                                        />
                                        <div class="list-row-body">
                                            <div class="row-start" style="gap:6px; margin-bottom:3px;">
                                                <strong>{s.name}</strong>
                                                <span class="pill">{s.source_harness}</span>
                                                {(!eligible).then(||view!{<span class="pill warn">{move||t("外部链接或异名目录，仅可复制","Link or different folder name · copy only")}</span>})}
                                                <span class="subtle mono">{s.display_path}</span>
                                            </div>
                                            <ReadMore text=s.description lang=lang/>
                                        </div>
                                    </div>
                                    <div class="list-row-actions">
                                        {if already {
                                            let local=src.clone();
                                            let library=src.clone();
                                            view!{
                                                <button class="btn secondary xs" disabled=!eligible on:click=move |_|queue_adoption(vec![library.clone()],false,true)>
                                                    {move||t("接管原目录","Link source")}
                                                </button>
                                                <button class="btn ghost xs" disabled=move||take_over.get()&&!eligible on:click=move |_|queue_adoption(vec![local.clone()],true,take_over.get())>
                                                    {move||t("从本机更新","Update library")}
                                                </button>
                                            }.into_any()
                                        }else{
                                            let source=src.clone();
                                            view!{<button class="btn secondary xs" disabled=move||take_over.get()&&!eligible on:click=move |_|queue_adoption(vec![source.clone()],false,take_over.get())>
                                                {move||if take_over.get(){t("导入并接管","Import and link")}else{t("导入","Import")}}
                                            </button>}.into_any()
                                        }}
                                    </div>
                                </div>
                            }
                        }
                    />
                </div>
            </Show>

            // =================================================================
            // SUBTAB 3: SCENES (Clean List + Modal CRUD + Reference Guard)
            // =================================================================
            <Show when=move || subtab.get() == AssetsSubTab::Scenes>
                <div class="card card-flush">
                    <div class="card-header">
                        <h3>{move || t("隔离场景列表", "Isolation Scenes")}</h3>
                        <span class="subtle">{move || t("删除场景时自动检查引用关系，防止破坏已挂载配置。", "Deletion checks references automatically.")}</span>
                    </div>
                    <For
                        each=move || scenes.get()
                        key=|s| format!("{}:{}:{}:{}:{}:{}", s.id, s.name, s.token_budget, s.inherits.join(","),s.defaults.vault_access,s.description)
                        children=move |s| {
                            let sid_del = s.id.clone();
                            let s_edit = s.clone();
                            let is_core = s.id == "core";
                            let ck = format!("scene:{}", s.id);
                            let ck_chk = ck.clone();
                            let ck_set = ck.clone();
                            view! {
                                <div class="list-row">
                                    <div class="list-row-body">
                                        <div class="row-start" style="gap:6px; margin-bottom:4px;">
                                            <strong style="font-size:13.5px;">{s.name}</strong>
                                            <span class="pill accent">{s.id}</span>
                                            <span class="pill">{format!("{} tok", s.token_budget)}</span>
                                            <span class="pill">{super::vault_policy_badge(&s.defaults.vault_access,lang.get())}</span>
                                            {(!s.inherits.is_empty()).then(|| view! {
                                                <span class="subtle">{format!("↳ {}", s.inherits.join(", "))}</span>
                                            })}
                                        </div>
                                        <div class="muted">{s.description}</div>
                                    </div>
                                    <div class="list-row-actions">
                                        <button class="btn secondary xs" on:click=move |_| {
                                            set_editing_scene_id.set(Some(s_edit.id.clone()));
                                            set_sc_id.set(s_edit.id.clone());
                                            set_sc_name.set(s_edit.name.clone());
                                            set_sc_desc.set(s_edit.description.clone());
                                            set_sc_inherits.set(s_edit.inherits.join(","));
                                            set_sc_budget.set(s_edit.token_budget.to_string());
                                            set_sc_vault.set(s_edit.defaults.vault_access.clone());
                                            set_show_scene_modal.set(true);
                                        }>{move || t("编辑", "Edit")}</button>

                                        {(!is_core).then(|| view! {
                                            {move || if confirm_del_key.get().as_deref() == Some(ck_chk.as_str()) {
                                                let id = sid_del.clone();
                                                let ok_msg = t("场景已删除", "Scene deleted").to_string();
                                                view! {
                                                    <div class="row-start" style="gap:4px;">
                                                        <button class="btn danger xs" on:click=move |_| {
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
                                                        <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(None)>
                                                            {move || t("取消", "Cancel")}
                                                        </button>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                let key = ck_set.clone();
                                                view! {
                                                    <button class="btn ghost xs" on:click=move |_| set_confirm_del_key.set(Some(key.clone()))>
                                                        {move || t("删除", "Delete")}
                                                    </button>
                                                }.into_any()
                                            }}
                                        })}
                                    </div>
                                </div>
                            }
                        }
                    />
                </div>
            </Show>

            // =================================================================
            // MODAL: Create / Edit Context Item (L1/L2)
            // =================================================================
            <Show when=move || show_item_modal.get()>
                <div class="modal-backdrop" on:click=move |_| set_show_item_modal.set(false)>
                    <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>
                                {move || if editing_item.get().is_some() {
                                    t("编辑规则 / 偏好", "Edit Rule / Preference")
                                } else {
                                    t("新建规则 / 偏好", "New Rule / Preference")
                                }}
                            </h3>
                            <button class="btn ghost sm" on:click=move |_| set_show_item_modal.set(false)>"×"</button>
                        </div>
                        <div class="form-grid">
                            <div class="field-group">
                                <label class="field-label">{move || t("类型", "Kind")}</label>
                                <select
                                    prop:disabled=move || editing_item.get().is_some()
                                    prop:value=move || item_kind.get()
                                    on:change=move |ev| set_item_kind.set(event_target_value(&ev))
                                >
                                    <option value="methodology" selected=move||item_kind.get()=="methodology">{move || t("行为准则 (L2)", "Methodology (L2)")}</option>
                                    <option value="memory" selected=move||item_kind.get()=="memory">{move || t("长期偏好 (L1)", "Preference (L1)")}</option>
                                </select>
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("优先级", "Priority")}</label>
                                <select prop:value=move || item_priority.get() on:change=move |ev| set_item_priority.set(event_target_value(&ev))>
                                    <option value="critical" selected=move||item_priority.get()=="critical">"Critical"</option>
                                    <option value="high" selected=move||item_priority.get()=="high">"High"</option>
                                    <option value="normal" selected=move||item_priority.get()=="normal">"Normal"</option>
                                    <option value="low" selected=move||item_priority.get()=="low">"Low"</option>
                                </select>
                            </div>
                        </div>
                        <div class="field-group" style="margin-bottom:12px;">
                            <label class="field-label">{move || t("标题", "Title")}</label>
                            <input
                                type="text"
                                placeholder=move || t("例如：Rust 库代码统一使用 thiserror", "e.g. Prefer typed domain errors in Rust crates")
                                prop:value=move || item_title.get()
                                on:input=move |ev| set_item_title.set(event_target_value(&ev))
                            />
                        </div>
                        <div class="field-group" style="margin-bottom:12px;">
                            <label class="field-label">{move || t("归属场景", "Scenes")}</label>
                            <div class="chips">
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
                        </div>
                        <div class="field-group">
                            <label class="field-label">{move || t("内容正文", "Content")}</label>
                            <textarea
                                rows="5"
                                placeholder=move || t("写下需要跨 AI 工具长期复用的准则、经验或事实...", "Write a crisp reusable rule, heuristic, or personal fact...")
                                prop:value=move || item_body.get()
                                on:input=move |ev| set_item_body.set(event_target_value(&ev))
                            ></textarea>
                        </div>
                        <div class="modal-footer">
                            <span class="subtle">{move || t("保存后立即更新 FTS5 索引", "Updates FTS5 index immediately")}</span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_| set_show_item_modal.set(false)>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" on:click=move |_| {
                                    let ed = editing_item.get();
                                    let kind = item_kind.get();
                                    let priority = item_priority.get();
                                    let title = item_title.get();
                                    let body = item_body.get();
                                    let scs = item_scenes.get();
                                    if title.trim().is_empty() || body.trim().is_empty() {
                                        set_toast.set(Some(t("请填写标题与内容", "Please fill title and content").into()));
                                        return;
                                    }
                                    let msg = if ed.is_some() { t("条目已更新", "Item updated") } else { t("条目已保存", "Item saved") }.to_string();
                                    spawn_local(async move {
                                        let resp = if let Some((ek, eid)) = ed {
                                            Request::put(&format!("/api/items/{ek}/{eid}"))
                                                .json(&json!({"title": title, "body": body, "priority": priority, "scenes": scs}))
                                                .unwrap()
                                                .send()
                                                .await
                                        } else {
                                            Request::post("/api/items")
                                                .json(&json!({"kind": kind, "priority": priority, "title": title, "body": body, "scenes": scs}))
                                                .unwrap()
                                                .send()
                                                .await
                                        };
                                        match ux::read_response(resp).await {
                                            Ok(_)=>{set_show_item_modal.set(false);set_toast.set(Some(msg));on_hub_changed.run(());}
                                            Err(e)=>set_toast.set(Some(e)),
                                        }
                                    });
                                }>{move || t("保存", "Save")}</button>
                            </div>
                        </div>
                    </div>
                </div>
            </Show>

            // =================================================================
            // MODAL: Create / Edit Skill
            // =================================================================
            <Show when=move || show_skill_modal.get()>
                <div class="modal-backdrop" on:click=move |_| set_show_skill_modal.set(false)>
                    <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>
                                {move || if let Some(nm) = editing_skill_name.get() {
                                    format!("SKILL.md · {nm}")
                                } else {
                                    t("新建可迁移 Skill", "New Portable Skill").to_string()
                                }}
                            </h3>
                            <button class="btn ghost sm" on:click=move |_| set_show_skill_modal.set(false)>"×"</button>
                        </div>
                        <div class="form-grid">
                            <div class="field-group">
                                <label class="field-label">{move || t("Skill 标识 (小写)", "Skill Slug")}</label>
                                <input
                                    type="text"
                                    placeholder="rust-release"
                                    prop:disabled=move || editing_skill_name.get().is_some()
                                    prop:value=move || sk_name.get()
                                    on:input=move |ev| set_sk_name.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("触发描述", "Description")}</label>
                                <input
                                    type="text"
                                    placeholder=move || t("一句话说明何时触发此 Skill", "When should agents use this skill?")
                                    prop:value=move || sk_desc.get()
                                    on:input=move |ev| set_sk_desc.set(event_target_value(&ev))
                                />
                            </div>
                        </div>
                        <div class="field-group" style="margin-bottom:12px;">
                            <label class="field-label">{move || t("归属场景", "Scenes")}</label>
                            <div class="chips">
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
                        </div>
                        <div class="field-group">
                            <label class="field-label">"SKILL.md"</label>
                            <textarea
                                class="code-editor"
                                placeholder="# Instructions..."
                                prop:value=move || sk_body.get()
                                on:input=move |ev| set_sk_body.set(event_target_value(&ev))
                            ></textarea>
                        </div>
                        <div class="modal-footer">
                            <span class="subtle">{move || t("保存后可在工作台一键同步软链到各工具", "Sync symlinks to harnesses from Workspace")}</span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_| set_show_skill_modal.set(false)>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" on:click=move |_| {
                                    let ed = editing_skill_name.get();
                                    let name = sk_name.get();
                                    let desc = sk_desc.get();
                                    let scs = sk_scenes.get();
                                    let body = sk_body.get();
                                    if name.trim().is_empty() || body.trim().is_empty() {
                                        set_toast.set(Some(t("请填写 Skill 名称与正文", "Please fill skill slug and body").into()));
                                        return;
                                    }
                                    let ok_msg = t("Skill 已保存", "Skill saved").to_string();

                                    spawn_local(async move {
                                        let resp = if let Some(enm) = ed {
                                            Request::put(&format!("/api/skills/{enm}"))
                                                .json(&json!({"description": desc, "scenes": scs, "body": body}))
                                                .unwrap()
                                                .send()
                                                .await
                                        } else {
                                            Request::post("/api/skills")
                                                .json(&json!({"name": name, "description": desc, "scenes": scs, "body": body}))
                                                .unwrap()
                                                .send()
                                                .await
                                        };
                                        match ux::read_response(resp).await {
                                            Ok(_)=>{set_show_skill_modal.set(false);set_toast.set(Some(ok_msg));on_hub_changed.run(());}
                                            Err(e)=>set_toast.set(Some(e)),
                                        }
                                    });
                                }>{move || t("保存 Skill", "Save Skill")}</button>
                            </div>
                        </div>
                    </div>
                </div>
            </Show>

            // =================================================================
            // MODAL: Create / Edit Scene
            // =================================================================
            <Show when=move || show_scene_modal.get()>
                <div class="modal-backdrop" on:click=move |_| set_show_scene_modal.set(false)>
                    <div class="modal-panel" role="dialog" aria-modal="true" on:click=move |ev| ev.stop_propagation()>
                        <div class="modal-header">
                            <h3>
                                {move || if let Some(eid) = editing_scene_id.get() {
                                    format!("{} · {eid}", t("编辑场景", "Edit Scene"))
                                } else {
                                    t("新建隔离场景", "New Isolation Scene").to_string()
                                }}
                            </h3>
                            <button class="btn ghost sm" on:click=move |_| set_show_scene_modal.set(false)>"×"</button>
                        </div>
                        <div class="form-grid">
                            <div class="field-group">
                                <label class="field-label">{move || t("场景 ID", "Scene ID")}</label>
                                <input
                                    type="text"
                                    placeholder="indie-dev"
                                    prop:disabled=move || editing_scene_id.get().is_some()
                                    prop:value=move || sc_id.get()
                                    on:input=move |ev| set_sc_id.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("显示名称", "Name")}</label>
                                <input
                                    type="text"
                                    placeholder=move || t("独立开发", "Indie Dev")
                                    prop:value=move || sc_name.get()
                                    on:input=move |ev| set_sc_name.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("继承父场景", "Inherits")}</label>
                                <input
                                    type="text"
                                    placeholder="core"
                                    prop:disabled=move || editing_scene_id.get().as_deref() == Some("core")
                                    prop:value=move || sc_inherits.get()
                                    on:input=move |ev| set_sc_inherits.set(event_target_value(&ev))
                                />
                            </div>
                            <div class="field-group">
                                <label class="field-label">{move || t("Token 预算", "Token Budget")}</label>
                                <input
                                    type="number"
                                    prop:value=move || sc_budget.get()
                                    on:input=move |ev| set_sc_budget.set(event_target_value(&ev))
                                />
                            </div>
                        </div>
                        <div class="field-group" style="margin-bottom:12px;">
                            <label class="field-label">{move || t("本场景的保险库权限上限", "Vault limit for this scene")}</label>
                            <select id="scene-vault-limit" prop:value=move || sc_vault.get() on:change=move |ev| set_sc_vault.set(event_target_value(&ev))>
                                <option value="deny" selected=move||sc_vault.get()=="deny">{move || t("禁止访问 (deny)", "deny")}</option>
                                <option value="metadata-only" selected=move||sc_vault.get()=="metadata-only">{move || t("仅目录 (metadata-only)", "metadata-only")}</option>
                                <option value="ask-each-time" selected=move||sc_vault.get()=="ask-each-time">{move || t("每次读取都需批准", "Ask every time")}</option>
                            </select>
                            <span class="subtle">{move||t("权限收紧立即生效，包括等待审批的申请。提高上限后仍需工具和资料分别允许。","Tighter limits also apply to pending requests. Tool and item permissions are still required.")}</span>
                        </div>
                        <div class="field-group">
                            <label class="field-label">{move || t("场景说明（用于 AI 提炼自动归类）", "Description")}</label>
                            <input
                                type="text"
                                placeholder=move || t("简要描述该场景包含哪类工作或生活上下文...", "Describe what belongs in this scene...")
                                prop:value=move || sc_desc.get()
                                on:input=move |ev| set_sc_desc.set(event_target_value(&ev))
                            />
                        </div>
                        <div class="modal-footer">
                            <span></span>
                            <div class="row-start">
                                <button class="btn ghost sm" on:click=move |_| set_show_scene_modal.set(false)>{move || t("取消", "Cancel")}</button>
                                <button class="btn sm" on:click=move |_| {
                                    let edit_id = editing_scene_id.get();
                                    let id = sc_id.get();
                                    let name = sc_name.get();
                                    let desc = sc_desc.get();
                                    let inh: Vec<String> = sc_inherits.get().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                                    let budget: usize = sc_budget.get().parse().unwrap_or(1800);
                                    let vault = sc_vault.get();
                                    let ok_msg = if edit_id.is_some() { t("场景已更新", "Scene updated") } else { t("场景已创建", "Scene created") }.to_string();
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
                                                set_show_scene_modal.set(false);
                                                set_toast.set(Some(ok_msg));
                                                on_hub_changed.run(());
                                            }
                                            Ok(r) => {
                                                let err = r.json::<Value>().await.ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| "Failed".into());
                                                set_toast.set(Some(err));
                                            }
                                            Err(e) => set_toast.set(Some(format!("{e}"))),
                                        }
                                    });
                                }>{move || t("保存场景", "Save Scene")}</button>
                            </div>
                        </div>
                    </div>
                </div>
            </Show>
        </div>
    }
}
