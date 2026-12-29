//! One owner-side scene editor for the library and all inline pickers.
//! Names are display text. Stable IDs remain the only keys in grants and files.
use std::collections::{BTreeMap, HashSet};

use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::{api::SceneDto, i18n::Lang, icons::*, ux, vault_policy_badge};

impl SceneDto {
    pub fn label(&self, lang: Lang) -> String {
        if lang == Lang::Zh {
            match (self.id.as_str(), self.name.as_str()) {
                ("core", "Core Identity & Preferences") => return "通用偏好".into(),
                ("coding", "Software Engineering") => return "软件开发".into(),
                ("life-admin", "Personal Admin & Identity") => return "个人生活".into(),
                _ => {}
            }
        }
        self.name.clone()
    }

    pub fn display(&self, lang: ReadSignal<Lang>) -> impl Fn() -> String + 'static {
        let item = self.clone();
        move || item.label(lang.get())
    }

    fn summary(&self, lang: Lang) -> String {
        if lang == Lang::Zh {
            match self.description.as_str() {
                "Minimal always-on communication style, OS basics, and universal personal preferences." => return "在不同任务间通用的沟通习惯、系统环境和个人偏好。".into(),
                "Coding conventions, architecture taste, debugging methodologies, and dev skills." => return "编程规范、架构偏好、调试方法和开发技能。".into(),
                "Personal forms, registrations, travel, and strictly gated L0 identity vault access." => return "出行、注册、日常事务和需要授权的个人资料。".into(),
                _ => {}
            }
        }
        self.description.clone()
    }

    pub fn key(&self) -> (String, String, String, String) {
        (
            self.id.clone(),
            self.name.clone(),
            self.description.clone(),
            self.defaults.vault_access.clone(),
        )
    }
}

pub fn names(scenes: ReadSignal<Vec<SceneDto>>, ids: &[String], lang: Lang) -> String {
    scenes.with(|list| {
        ids.iter()
            .map(|id| {
                list.iter()
                    .find(|s| &s.id == id)
                    .map(|s| s.label(lang))
                    .unwrap_or_else(|| id.clone())
            })
            .collect::<Vec<_>>()
            .join(" · ")
    })
}

/// Named references for components that do not own an editable picker.
pub fn display_names(ids: &[String]) -> impl Fn() -> String + 'static {
    let ui = expect_context::<SceneUi>();
    let keys = ids.to_owned();
    move || names(ui.scenes, &keys, ui.lang.get())
}

/// Respect an explicitly removed starter. Do not pick another custom
/// scene just because it sorts first.
pub fn work_default(list: &[SceneDto]) -> String {
    if list.iter().any(|s| s.id == "coding") {
        "coding"
    } else {
        "core"
    }
    .into()
}

#[derive(Clone)]
enum Dialog {
    Edit(Option<SceneDto>),
    Remove(SceneDto),
}

#[derive(Clone, Copy)]
pub struct SceneUi {
    lang: ReadSignal<Lang>,
    scenes: ReadSignal<Vec<SceneDto>>,
    dialog: RwSignal<Option<Dialog>>,
    toast: WriteSignal<Option<String>>,
    refresh: Callback<()>,
    visit: Callback<(String, String)>,
}

impl SceneUi {
    pub fn install(
        lang: ReadSignal<Lang>,
        scenes: ReadSignal<Vec<SceneDto>>,
        toast: WriteSignal<Option<String>>,
        refresh: Callback<()>,
        visit: Callback<(String, String)>,
    ) {
        provide_context(Self {
            lang,
            scenes,
            dialog: RwSignal::new(None),
            toast,
            refresh,
            visit,
        });
    }
    fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        self.lang.get().t(zh, en)
    }
    fn done(self, message: &str) {
        self.dialog.set(None);
        self.toast.set(Some(message.to_owned()));
        self.refresh.run(());
    }
}

#[component]
pub fn NewScene(#[prop(optional)] primary: bool) -> impl IntoView {
    let ui = expect_context::<SceneUi>();
    view! {
        <button type="button" class=if primary {"btn sm"} else {"chip scene-add"} on:click=move |_|ui.dialog.set(Some(Dialog::Edit(None)))>
            {icon_plus()}<span>{move||ui.t("新建场景","New scene")}</span>
        </button>
    }
}

#[component]
pub fn SceneDialogs() -> impl IntoView {
    let ui = expect_context::<SceneUi>();
    move || {
        ui.dialog.get().map(|dialog| match dialog {
            Dialog::Edit(original) => view! {<Editor ui=ui original=original/>}.into_any(),
            Dialog::Remove(scene) => view! {<Removal ui=ui scene=scene/>}.into_any(),
        })
    }
}

fn initial_focus(id: &'static str) {
    request_animation_frame(move || {
        // Don't pull focus back from another field if the user already
        // moved on before the next frame.
        if document()
            .active_element()
            .and_then(|node| node.closest(".scene-layer").ok().flatten())
            .is_none()
        {
            ux::focus(id);
        }
    });
}

#[component]
pub fn SceneList() -> impl IntoView {
    let ui = expect_context::<SceneUi>();
    let query = RwSignal::new(String::new());
    Effect::new(move |previous: Option<usize>| {
        let count = ui.scenes.with(Vec::len);
        if previous.is_some_and(|n| count > n) {
            query.set(String::new());
        }
        count
    });
    let filtered = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        let lang = ui.lang.get();
        let mut rows = ui.scenes.get();
        rows.retain(|s| {
            q.is_empty()
                || [&s.id, &s.label(lang), &s.summary(lang)]
                    .into_iter()
                    .any(|v| v.to_lowercase().contains(&q))
        });
        rows.sort_by_key(|s| s.id != "core");
        rows
    });
    view! {
        <section class="scene-list card card-flush">
            <div class="card-header">
                <h3>{move||ui.t("我的场景","My scenes")}" · "{move||ui.scenes.with(Vec::len)}</h3>
                <Show when=move||ui.scenes.with(|s|s.len()>5)||!query.get().is_empty()>
                    <div class="search-box">{icon_search()}<input type="search" placeholder=move||ui.t("搜索名称、说明或 ID","Search name, description or ID")
                        prop:value=move||query.get() on:input=move|ev|query.set(event_target_value(&ev))/></div>
                </Show>
            </div>
            <Show when=move||filtered.with(Vec::is_empty)&&!query.get().is_empty()>
                <div class="list-row muted">{move||ui.t("没有匹配的场景","No matching scenes")}
                    <button class="btn secondary xs" on:click=move |_|query.set(String::new())>{move||ui.t("清空搜索","Clear search")}</button>
                </div>
            </Show>
            <For each=move||filtered.get() key=|s|(s.key(),s.inherits.clone(),s.token_budget) children=move|s|{
                let edit=s.clone();
                let remove=s.clone();
                let core=s.id=="core";
                let current=s.clone();
                let label=s.clone();
                let policy=s.defaults.vault_access.clone();
                view!{
                    <article class="list-row scene-row" data-scene=s.id.clone()>
                        <div class="list-row-body">
                            <div class="scene-heading">
                                <strong>{move||label.label(ui.lang.get())}</strong>
                                {core.then(||view!{<span class="pill accent">{move||ui.t("基础场景","Base")}</span>})}
                                <span class="subtle mono">{s.id.clone()}</span>
                            </div>
                            {(!s.description.is_empty()).then(||view!{<div class="muted scene-description">{move||current.summary(ui.lang.get())}</div>})}
                            <div class="scene-meta">
                                <span>{icon_shield()}{move||vault_policy_badge(&policy,ui.lang.get())}</span>
                                {(!s.inherits.is_empty()).then(||view!{<span>{icon_layers()}{move||format!("{} {}",ui.t("继承","Inherits"),names(ui.scenes,&s.inherits,ui.lang.get()))}</span>})}
                                <span>{format!("{} tokens",s.token_budget)}</span>
                            </div>
                        </div>
                        <div class="list-row-actions">
                            <button class="btn secondary sm" on:click=move |_|ui.dialog.set(Some(Dialog::Edit(Some(edit.clone()))))>{move||ui.t("编辑","Edit")}</button>
                            {(!core).then(||view!{
                                <button class="btn ghost sm scene-remove" on:click=move |_|ui.dialog.set(Some(Dialog::Remove(remove.clone())))>{move||ui.t("删除","Delete")}</button>
                            })}
                        </div>
                    </article>
                }
            }/>
        </section>
        <p class="subtle scene-help">{move||ui.t("基础场景可改名，始终保留。删除其他场景前会检查关联，不会自动转移资料或授予权限。","You can rename the base scene. Deleting other scenes checks for links first and never moves content or grants access.")}</p>
    }
}

// Exclude the scene itself and all its descendants. The store also checks
// the current graph inside its write lock.
fn parent_options(mut scenes: Vec<SceneDto>, id: &str) -> Vec<SceneDto> {
    scenes.sort_by_key(|s| s.id != "core");
    if id.is_empty() {
        return scenes;
    }
    let mut excluded = HashSet::from([id.to_owned()]);
    loop {
        let previous = excluded.len();
        for scene in &scenes {
            if scene.inherits.iter().any(|p| excluded.contains(p)) {
                excluded.insert(scene.id.clone());
            }
        }
        if previous == excluded.len() {
            break;
        }
    }
    scenes.retain(|s| !excluded.contains(&s.id));
    scenes
}

#[component]
fn Editor(ui: SceneUi, original: Option<SceneDto>) -> impl IntoView {
    let locale = ui.lang.get_untracked();
    let editing = original.is_some();
    let key = original.as_ref().map(|s| s.id.clone()).unwrap_or_default();
    let base = key == "core";
    let id = RwSignal::new(key.clone());
    let initial_name = original
        .as_ref()
        .map(|s| s.label(locale))
        .unwrap_or_default();
    let initial_desc = original
        .as_ref()
        .map(|s| s.summary(locale))
        .unwrap_or_default();
    let name = RwSignal::new(initial_name.clone());
    let desc = RwSignal::new(initial_desc.clone());
    let parents = RwSignal::new(
        original
            .as_ref()
            .map(|s| s.inherits.clone())
            .unwrap_or_else(|| vec!["core".to_owned()]),
    );
    let budget = RwSignal::new(
        original
            .as_ref()
            .map_or(1800, |s| s.token_budget)
            .to_string(),
    );
    let policy = RwSignal::new(
        original
            .as_ref()
            .map(|s| s.defaults.vault_access.clone())
            .unwrap_or_else(|| "deny".into()),
    );
    let error = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let close = move || {
        if !busy.get_untracked() {
            ui.dialog.set(None)
        }
    };
    let options = Memo::new(move |_| parent_options(ui.scenes.get(), &key));
    initial_focus("scene-name");
    let save = move || {
        if busy.get_untracked() {
            return;
        }
        let name = name.get_untracked().trim().to_owned();
        let desc = desc.get_untracked().trim().to_owned();
        let id = id.get_untracked().trim().to_owned();
        let Some(tokens) = budget.get_untracked().parse::<usize>().ok() else {
            error.set(
                ui.t(
                    "请输入非负整数作为 Token 预算。",
                    "Use a non-negative whole number for the token budget.",
                )
                .into(),
            );
            return;
        };
        if name.is_empty() {
            error.set(ui.t("请先写一个场景名称。", "Enter a scene name.").into());
            ux::focus("scene-name");
            return;
        }
        if !id.is_empty()
            && (id.len() > 64
                || !id.as_bytes()[0].is_ascii_alphanumeric()
                || !id.bytes().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_'
                }))
        {
            error.set(ui.t("ID 限 64 位，用小写字母或数字开头，可包含短横线和下划线。留空可自动生成。","Use up to 64 lowercase letters, digits, - or _. Start with a letter or digit, or leave blank.").into());
            return;
        }
        if ui.scenes.with_untracked(|list| {
            list.iter().any(|s| {
                (!editing || s.id != id)
                    && (s.label(locale).to_lowercase() == name.to_lowercase()
                        || s.name.to_lowercase() == name.to_lowercase()
                        || s.id == id)
            })
        }) {
            error.set(
                ui.t(
                    "已有同名或相同 ID 的场景，请换一个。",
                    "A scene already has this name or ID. Choose another.",
                )
                .into(),
            );
            return;
        }
        // Do not save a localized label back onto an untouched starter field.
        let mut payload = json!({"id":id,"name":name,"description":desc,"inherits":parents.get_untracked(),
            "token_budget":tokens,"vault_access":policy.get_untracked(),"expected":original});
        if let Some(before) = &original {
            if name == initial_name {
                payload["name"] = json!(before.name)
            }
            if desc == initial_desc {
                payload["description"] = json!(before.description)
            }
        }
        error.set(String::new());
        busy.set(true);
        spawn_local(async move {
            let result = if editing {
                let req = Request::put(&format!("/api/scenes/{id}"))
                    .json(&payload)
                    .expect("valid scene data");
                ux::read_response(req.send().await).await
            } else {
                ux::post("/api/scenes", payload).await
            };
            busy.try_set(false);
            match result {
                Ok(_) => ui.done(if editing {
                    locale.t("场景已更新", "Scene updated")
                } else {
                    locale.t(
                        "场景已创建，可在工具中选择挂载",
                        "Scene created. Choose it in a tool to mount it.",
                    )
                }),
                Err(e) => {
                    let msg = if e.contains("already exists") {
                        locale
                            .t(
                                "场景 ID 已被使用，请在高级设置里换一个。",
                                "This ID is taken. Choose another under Advanced.",
                            )
                            .to_owned()
                    } else if e.contains("scene not found") {
                        locale
                            .t(
                                "关联场景已删除，请重新打开编辑器。",
                                "A scene was deleted. Reopen the editor.",
                            )
                            .to_owned()
                    } else {
                        ux::model_problem(&e, locale)
                    };
                    error.try_set(msg);
                    ui.refresh.run(());
                }
            }
        });
    };

    view! {
        <div class="modal-backdrop scene-layer" on:click=move |ev|{ev.stop_propagation();close()}>
            <div class="modal-panel scene-editor" role="dialog" aria-modal="true" aria-labelledby="scene-editor-title" on:click=move |ev|ev.stop_propagation()>
                <div class="modal-header">
                    <h3 id="scene-editor-title">{move||if editing{ui.t("编辑场景","Edit scene")}else{ui.t("新建场景","New scene")}}</h3>
                    <button class="btn ghost sm" disabled=move||busy.get() aria-label=move||ui.t("关闭","Close") on:click=move |ev|{ev.stop_propagation();close()}>"×"</button>
                </div>
                <div class="scene-fields">
                    <label class="field-group">
                        <span class="field-label">{move||ui.t("场景名称","Scene name")}</span>
                        <input id="scene-name" type="text" autocomplete="off" data-enter="scene-save" placeholder=move||ui.t("例如 旅行摄影、写作、健身","Travel photography, Writing, Fitness")
                            prop:value=move||name.get() on:input=move|ev|{name.set(event_target_value(&ev));error.set(String::new())}/>
                    </label>
                    <label class="field-group">
                        <span class="field-label">{move||ui.t("用途说明（可选）","Description (optional)")}</span>
                        <textarea id="scene-description" rows="2" placeholder=move||ui.t("例如 整理拍摄清单、修图习惯和出行计划","Photo checklists, editing preferences and travel plans")
                            prop:value=move||desc.get() on:input=move|ev|desc.set(event_target_value(&ev))></textarea>
                        <span class="subtle">{move||ui.t("提炼时模型会看到场景名称和说明，请勿填写敏感内容。","Models can see the name and description during extraction. Keep sensitive details out.")}</span>
                    </label>
                    {(!base).then(||view!{
                        <div class="field-group">
                            <div class="field-label">{move||ui.t("继承哪些场景的规则和技能","Inherit rules and skills from")}</div>
                            <div id="scene-parents" class="chips">
                                <For each=move||options.get() key=SceneDto::key children=move|s|{
                                    let sid=s.id.clone();
                                    let active=Signal::derive(move||parents.with(|p|p.contains(&sid)));
                                    let select=s.id.clone();
                                    view!{
                                        <button class="chip" class:selected=move||active.get() aria-pressed=move||active.get()
                                            title=s.id.clone() on:click=move |_|parents.update(|p|{
                                                if p.contains(&select){p.retain(|id|id!=&select)}else{p.push(select.clone())}
                                            })>{s.display(ui.lang)}</button>
                                    }
                                }/>
                            </div>
                            <span class="subtle">{move||ui.t("不选则独立使用。保险库和个人记忆的权限不会继承。","Leave empty for an independent scene. Vault and memory access never flows through inheritance.")}</span>
                        </div>
                    })}
                    <label class="field-group">
                        <span class="field-label">{move||ui.t("保险库和个人记忆的权限上限","Vault and personal memory access limit")}</span>
                        <select id="scene-vault-limit" prop:value=move||policy.get() on:change=move|ev|policy.set(event_target_value(&ev))>
                            <option value="deny" selected=move||policy.get()=="deny">{move||ui.t("禁止访问","No access")}</option>
                            <option value="metadata-only" selected=move||policy.get()=="metadata-only">{move||ui.t("仅目录","Metadata only")}</option>
                            <option value="ask-each-time" selected=move||policy.get()=="ask-each-time">{move||ui.t("每次读取都需批准","Ask each time")}</option>
                        </select>
                        <span class="subtle">{move||ui.t("工具和资料还需分别授权。收紧限制对等待中的申请也生效。","Tool and item grants are also required. Tighter limits apply to pending requests.")}</span>
                    </label>
                    <details class="scene-advanced">
                        <summary>{move||ui.t("高级设置","Advanced")}" · ID / Token"</summary>
                        <div class="form-grid">
                            <label class="field-group"><span class="field-label">{move||ui.t("场景 ID","Scene ID")}</span>
                                <input id="scene-id" type="text" disabled=editing autocomplete="off" prop:value=move||id.get()
                                    placeholder=move||ui.t("留空自动生成","Auto-generated if blank") on:input=move|ev|{id.set(event_target_value(&ev));error.set(String::new())}/>
                            </label>
                            <label class="field-group"><span class="field-label">{move||ui.t("Token 预算","Token budget")}</span>
                                <input id="scene-budget" type="number" min="0" step="1" prop:value=move||budget.get() on:input=move|ev|{budget.set(event_target_value(&ev));error.set(String::new())}/>
                            </label>
                        </div>
                        <span class="subtle">{move||ui.t("ID 创建后固定，改名不会影响已有挂载。","IDs are permanent. Renaming preserves existing connections.")}</span>
                    </details>
                </div>
                <Show when=move||!error.get().is_empty()><div role="alert" class="scene-error">{move||error.get()}</div></Show>
                <div class="modal-footer">
                    <button class="btn secondary sm" disabled=move||busy.get() on:click=move |ev|{ev.stop_propagation();close()}>{move||ui.t("取消","Cancel")}</button>
                    <button class="btn sm" id="scene-save" disabled=move||busy.get() on:click=move |_|save()>
                        {move||if busy.get(){ui.t("保存中…","Saving…")}else{ui.t("保存场景","Save scene")}}
                    </button>
                </div>
            </div>
        </div>
    }
}

type References = BTreeMap<String, Vec<String>>;

fn group_references(value: &Value) -> Result<References, String> {
    let mut groups = References::new();
    let references: Vec<String> =
        serde_json::from_value(value["references"].clone()).map_err(|e| e.to_string())?;
    for item in references {
        let (kind, key) = item.split_once(':').unwrap_or(("other", &item));
        groups
            .entry(kind.to_owned())
            .or_default()
            .push(key.to_owned());
    }
    Ok(groups)
}

fn destination(kind: &str, lang: Lang) -> &'static str {
    match kind {
        "binding" => lang.t("工具与挂载", "Workspace"),
        "scene" => lang.t("子场景", "Child scenes"),
        "project" => lang.t("项目指令文件", "Project files"),
        "memory" => lang.t("偏好", "Preferences"),
        "methodology" => lang.t("准则", "Rules"),
        "inbox" => lang.t("待审核建议", "Pending suggestions"),
        "skill" => lang.t("技能库", "Skills"),
        "vault" => lang.t("保险库资料", "Vault items"),
        "moments" => lang.t("个人记忆", "Personal memories"),
        "default" => lang.t("资料库默认场景", "Library default"),
        _ => lang.t("其他关联", "Other links"),
    }
}

#[component]
fn Removal(ui: SceneUi, scene: SceneDto) -> impl IntoView {
    let target = StoredValue::new(scene);
    let busy = RwSignal::new(false);
    let refs = RwSignal::new(None::<References>);
    let error = RwSignal::new(String::new());
    let close = move || {
        if !busy.get_untracked() {
            ui.dialog.set(None)
        }
    };
    let check = move || {
        let expected = target.get_value();
        let locale = ui.lang.get_untracked();
        refs.set(None);
        error.set(String::new());
        spawn_local(async move {
            let response = ux::read_response(
                Request::get(&format!("/api/scenes/{}/usage", expected.id))
                    .send()
                    .await,
            )
            .await;
            match response.and_then(|v| {
                if v["scene"] != json!(expected) {
                    return Err(locale
                        .t(
                            "场景已变更，请关闭后重试。",
                            "Scene changed. Close and try again.",
                        )
                        .into());
                }
                group_references(&v)
            }) {
                Ok(r) => {
                    refs.try_set(Some(r));
                }
                Err(e) => {
                    error.try_set(e);
                }
            }
        });
    };
    check();
    initial_focus("scene-cancel");
    let free = move || refs.with(|r| r.as_ref().is_some_and(BTreeMap::is_empty));
    let remove = move || {
        if busy.get_untracked() || !free() {
            return;
        }
        let expected = target.get_value();
        let locale = ui.lang.get_untracked();
        busy.set(true);
        spawn_local(async move {
            let req = Request::delete(&format!("/api/scenes/{}", expected.id))
                .json(&expected)
                .expect("valid scene data");
            let response = req.send().await;
            busy.try_set(false);
            if response.as_ref().is_ok_and(|r| r.status() == 409) {
                check();
                ui.refresh.run(());
                return;
            }
            match ux::read_response(response).await {
                Ok(v) if v["deleted"] == true => ui.done(locale.t("场景已删除", "Scene deleted")),
                Ok(_) => ui.done(locale.t("此场景已不存在", "Scene already removed")),
                Err(e) => {
                    error.try_set(e);
                }
            }
        })
    };
    view! {
        <div class="modal-backdrop scene-layer" on:click=move |ev|{ev.stop_propagation();close()}>
            <div class="modal-panel scene-removal" role="dialog" aria-modal="true" aria-labelledby="scene-removal-title" on:click=move |ev|ev.stop_propagation()>
                <div class="modal-header">
                    <h3 id="scene-removal-title">{move||ui.t("删除场景","Delete scene")}" · "{move||target.with_value(|s|s.label(ui.lang.get()))}</h3>
                    <button class="btn ghost sm" disabled=move||busy.get() aria-label=move||ui.t("关闭","Close") on:click=move |ev|{ev.stop_propagation();close()}>"×"</button>
                </div>
                <div aria-live="polite">
                    {move||match refs.get(){
                        None=>view!{<span class="muted">{move||if error.get().is_empty(){ui.t("正在检查关联…","Checking usage…")}else{ui.t("无法确认关联，已暂停删除。","Could not verify usage. Deletion is blocked.")}}</span>}.into_any(),
                        Some(r) if r.is_empty()=>view!{<p>{move||ui.t("没有关联的工具或资料。确认后会永久删除这个场景及其设置。","No tools or content use this scene. Confirm to permanently delete the scene and its settings.")}</p>}.into_any(),
                        Some(groups)=>{
                            let lang=ui.lang.get();
                            view!{
                                <p>{ui.t("这个场景仍在使用。请先在下列位置改选场景或解除关联，再回来删除。","This scene is in use. Reassign or unlink these entries before deleting it.")}</p>
                                <div class="scene-links">
                                    {groups.into_iter().map(|(kind,keys)|{
                                        let label=destination(&kind,lang);
                                        let detail=match kind.as_str(){
                                            "vault"|"moments"=>format!("{} {}",keys[0],lang.t("条（仅显示数量）","records (counts only)")),
                                            "scene"=>names(ui.scenes,&keys,lang),
                                            "default"=>"pcontext.toml · default_scene".into(),
                                            _=>keys.join(" · "),
                                        };
                                        let data_kind=kind.clone();
                                        let child=if kind=="scene" && keys.len()==1 {
                                            ui.scenes.with(|list|list.iter().find(|s|s.id==keys[0]).cloned())
                                        }else{None};
                                        let scene_id=target.with_value(|s|s.id.clone());
                                        let can_visit=!matches!(kind.as_str(),"default"|"other");
                                        view!{
                                            <div data-kind=data_kind>
                                                <div><strong>{label}</strong><div class="subtle">{detail}</div></div>
                                                {can_visit.then(||view!{
                                                    <button class="btn secondary xs" on:click=move |ev|{
                                                        ev.stop_propagation();
                                                        if let Some(child)=child.clone(){
                                                            ui.dialog.set(Some(Dialog::Edit(Some(child))));
                                                        }else{
                                                            close();
                                                            ui.visit.run((kind.clone(),scene_id.clone()));
                                                        }
                                                    }>{lang.t("前往","Open")}" →"</button>
                                                })}
                                            </div>
                                        }
                                    }).collect_view()}
                                </div>
                            }.into_any()
                        }
                    }}
                </div>
                <Show when=move||!error.get().is_empty()><div role="alert" class="scene-error">{move||error.get()}</div></Show>
                <div class="modal-footer">
                    <button class="btn secondary sm" id="scene-cancel" disabled=move||busy.get() on:click=move |ev|{ev.stop_propagation();close()}>{move||ui.t("取消","Cancel")}</button>
                    <Show when=free fallback=move||view!{<button class="btn ghost sm" disabled=move||refs.with(Option::is_none)&&error.get().is_empty() on:click=move |_|check()>{move||ui.t("重新检查","Check again")}</button>}>
                        <button class="btn danger sm" id="scene-confirm" disabled=move||busy.get() on:click=move |_|remove()>{move||ui.t("确认删除","Confirm deletion")}</button>
                    </Show>
                </div>
            </div>
        </div>
    }
}
