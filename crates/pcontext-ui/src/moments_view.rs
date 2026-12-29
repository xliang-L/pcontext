//! The owner's private timeline. A vault lock unmounts the complete view,
//! including all pending edits, model output, search and image previews.
use crate::{api::*, i18n::Lang, icons::*, ux, vault_view::VaultUnlock};
use gloo_net::http::Request;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use wasm_bindgen_futures::spawn_local;

#[path = "moment_editor.rs"]
mod editor;
#[path = "moment_model.rs"]
mod model;

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
struct Body {
    kind: String,
    title: String,
    date: String,
    place: String,
    people: String,
    story: String,
    tags: Vec<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Origin {
    source: String,
    model: String,
    quote: String,
    verified: bool,
    references: Vec<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Row {
    id: String,
    revision: String,
    body: Body,
    origin: Origin,
    scene: String,
    policy: String,
    pending: bool,
    photos: Vec<String>,
    updated_at: String,
}
impl Row {
    fn reference(&self) -> Value {
        json!({"id":self.id,"revision":self.revision})
    }
    fn display_date(&self, lang: Lang) -> String {
        if self.body.date.is_empty() {
            return lang.t("日期未定", "Undated").to_owned();
        }
        if lang == Lang::En {
            return self.body.date.clone();
        }
        let mut text = String::new();
        for (part, label) in self.body.date.split('-').zip([" 年 ", " 月 ", " 日"]) {
            text.push_str(part.trim_start_matches('0'));
            text.push_str(label);
        }
        text.trim().to_owned()
    }
    fn category(&self, lang: Lang) -> &'static str {
        match self.body.kind.as_str() {
            "travel" => lang.t("旅行", "Travel"),
            "photo" => lang.t("摄影", "Photo"),
            "milestone" => lang.t("里程碑", "Milestone"),
            "recap" => lang.t("回顾", "Recap"),
            _ => lang.t("日常", "Everyday"),
        }
    }
    fn access(&self, lang: Lang) -> &'static str {
        match self.policy.as_str() {
            "ask-each-time" => lang.t("逐次申请", "Ask each time"),
            "metadata-only" => lang.t("仅计数量", "Count only"),
            _ => lang.t("仅自己", "Only me"),
        }
    }
    fn matches(&self, query: &str, year: &str) -> bool {
        let b = &self.body;
        (year.is_empty() || b.date.starts_with(year))
            && [&b.title, &b.story, &b.place, &b.date, &b.people]
                .into_iter()
                .chain(b.tags.iter())
                .any(|s| s.to_lowercase().contains(query))
    }
}
#[derive(Clone, Deserialize)]
struct Asset {
    id: String,
    label: String,
}
#[derive(Clone, Deserialize)]
struct Release {
    id: String,
    harness: String,
    scene: String,
    query: String,
    reason: String,
    candidates: Vec<String>,
}
#[derive(Clone, Default, Deserialize)]
struct Library {
    moments: Vec<Row>,
    images: Vec<Asset>,
    requests: Vec<Release>,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Timeline,
    Places,
    Photos,
    Recaps,
    Review,
}
#[derive(Clone)]
struct Edit {
    row: Row,
    preview: Option<(String, usize)>,
}
#[derive(Clone, Copy)]
struct Desk {
    lang: ReadSignal<Lang>,
    demo: ReadSignal<bool>,
    scenes: ReadSignal<Vec<SceneDto>>,
    bindings: ReadSignal<Vec<BindingDto>>,
    budgets: ReadSignal<HashMap<String, TokenBudgetDto>>,
    sources: ReadSignal<Vec<(String, String)>>,
    installed: RwSignal<HashMap<String, bool>>,
    saved: ReadSignal<DistillSettingsDto>,
    toast: WriteSignal<Option<String>>,
    refresh: Callback<()>,
    settings: Callback<()>,
    tick: RwSignal<u64>,
    library: RwSignal<Library>,
    mode: RwSignal<Mode>,
    query: RwSignal<String>,
    year: RwSignal<String>,
    place: RwSignal<String>,
    detail: RwSignal<String>,
    edit: RwSignal<Option<Edit>>,
    viewer: RwSignal<Option<(String, String)>>,
    ai: RwSignal<Option<bool>>,
    saved_ai: RwSignal<HashSet<usize>>,
    loaded: RwSignal<bool>,
    load_error: RwSignal<String>,
    serial: RwSignal<u64>,
}
fn picture(id: &str, file: &str, thumb: bool) -> String {
    format!("/api/moments/{id}/photo/{file}?thumb={thumb}")
}
impl Desk {
    fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        self.lang.get().t(zh, en)
    }
    fn tell(&self, msg: impl Into<String>) {
        self.toast.try_set(Some(msg.into()));
    }
    fn row(self, id: &str) -> Option<Row> {
        self.library
            .with(|db| db.moments.iter().find(|x| x.id == id).cloned())
    }
    fn default_scene(self) -> String {
        self.scenes.with_untracked(|list| {
            list.iter()
                .find(|s| s.id == "life-admin")
                .or_else(|| list.iter().find(|s| s.id == "core"))
                .map(|s| s.id.clone())
                .unwrap_or_else(|| "core".into())
        })
    }
    fn fresh(self) {
        let row = Row {
            body: Body {
                kind: "everyday".into(),
                ..Default::default()
            },
            scene: self.default_scene(),
            policy: "deny".into(),
            ..Default::default()
        };
        self.edit.set(Some(Edit { row, preview: None }));
    }
    fn start_ai(self, recap: bool) {
        self.saved_ai.set(HashSet::new());
        self.ai.set(Some(recap))
    }
    fn reload(self) {
        let serial = self.serial.get_untracked() + 1;
        self.serial.set(serial);
        spawn_local(async move {
            let result = ux::read_response(Request::get("/api/moments").send().await)
                .await
                .and_then(|v| serde_json::from_value::<Library>(v).map_err(|e| e.to_string()));
            if self.serial.try_get_untracked() != Some(serial) {
                return;
            }
            self.loaded.set(true);
            match result {
                Ok(db) => {
                    self.load_error.set(String::new());
                    self.library.set(db);
                }
                Err(e) => {
                    self.library.set(Library::default());
                    self.load_error
                        .set(ux::model_problem(&e, self.lang.get_untracked()));
                }
            }
        })
    }
    fn clear_filter(self) {
        self.query.set(String::new());
        self.year.set(String::new());
        self.place.set(String::new());
    }
    fn filtered(self) -> Vec<Row> {
        let query = self.query.get().trim().to_lowercase();
        let year = self.year.get();
        let place = self.place.get();
        let mode = self.mode.get();
        self.library.with(|db| {
            db.moments
                .iter()
                .filter(|x| {
                    let tab = match mode {
                        Mode::Review => x.pending,
                        Mode::Recaps => !x.pending && x.body.kind == "recap",
                        Mode::Photos => !x.pending && !x.photos.is_empty(),
                        Mode::Places => {
                            !x.pending && !x.body.place.is_empty() && x.body.kind != "recap"
                        }
                        Mode::Timeline => !x.pending && x.body.kind != "recap",
                    };
                    tab && (place.is_empty() || x.body.place == place) && x.matches(&query, &year)
                })
                .cloned()
                .collect()
        })
    }
}

#[component]
pub fn Memories(
    lang: ReadSignal<Lang>,
    demo: ReadSignal<bool>,
    initialized: ReadSignal<bool>,
    unlocked: ReadSignal<bool>,
    unlock_mode: ReadSignal<String>,
    set_toast: WriteSignal<Option<String>>,
    scenes: ReadSignal<Vec<SceneDto>>,
    bindings: ReadSignal<Vec<BindingDto>>,
    budgets: ReadSignal<HashMap<String, TokenBudgetDto>>,
    saved: ReadSignal<DistillSettingsDto>,
    installed: RwSignal<HashMap<String, bool>>,
    sources: ReadSignal<Vec<(String, String)>>,
    tick: RwSignal<u64>,
    refresh: Callback<()>,
    settings: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    view! {
        <Show when=move||unlocked.get() fallback=move||view!{
            <div class="page-header">
                <div><h2 class="page-title">{move||t("个人记忆","Personal memories")}</h2>
                <div class="page-desc">{move||t("记录走过的地方、拍下的照片和重要时刻。","Save your experiences, places and photographs.")}</div></div>
            </div>
            <div class="vault-hero life-gate">
                <div class="vault-hero-icon">{icon_album()}</div>
                <h3>{move||if initialized.get(){t("解锁个人记忆","Unlock your memories")}else{t("为你的记忆设置一把锁","Protect your memories")}}</h3>
                <p class="muted">{move||t("与个人保险库共用一把锁。经历和照片在本机加密，默认只有你能看。","Uses the same lock as your vault. Experiences and photos are encrypted on this device and private by default.")}</p>
                <VaultUnlock lang=lang vault_initialized=initialized unlock_mode=unlock_mode set_toast=set_toast on_hub_changed=refresh/>
            </div>
        }>
            <Unlocked d=Desk{lang,demo,scenes,bindings,budgets,sources,saved,installed,toast:set_toast,refresh,settings,tick,
                library:RwSignal::new(Library::default()),mode:RwSignal::new(Mode::Timeline),query:RwSignal::new(String::new()),year:RwSignal::new(String::new()),place:RwSignal::new(String::new()),
                detail:RwSignal::new(String::new()),edit:RwSignal::new(None),viewer:RwSignal::new(None),ai:RwSignal::new(None),saved_ai:RwSignal::new(HashSet::new()),
                loaded:RwSignal::new(false),load_error:RwSignal::new(String::new()),serial:RwSignal::new(0)}/>
        </Show>
    }
}

#[component]
fn Unlocked(d: Desk) -> impl IntoView {
    Effect::new(move |_| {
        d.tick.get();
        d.reload()
    });
    let years = move || {
        d.library.with(|db| {
            db.moments
                .iter()
                .filter_map(|m| m.body.date.get(..4).map(str::to_owned))
                .collect::<BTreeSet<_>>()
        })
    };
    let modes = [
        (Mode::Timeline, "时间线", "Timeline"),
        (Mode::Places, "地点", "Places"),
        (Mode::Photos, "相册", "Photos"),
        (Mode::Recaps, "回顾", "Recaps"),
        (Mode::Review, "待确认", "Review"),
    ];
    let t = move |a, b| d.t(a, b);
    view! {
        <section class="life">
            <div class="page-header life-header">
                <div>
                    <h2 class="page-title">{move||t("个人记忆","Personal memories")}</h2>
                    <div class="page-desc">{move||d.library.with(|db|{
                        let entries=db.moments.iter().filter(|r|!r.pending&&r.body.kind!="recap").collect::<Vec<_>>();
                        let n=entries.len();
                        let places=entries.iter().filter_map(|r|(!r.body.place.is_empty()).then_some(&r.body.place)).collect::<HashSet<_>>().len();
                        let photos=entries.iter().map(|r|r.photos.len()).sum::<usize>();
                        if d.lang.get()==Lang::Zh{format!("{n} 段经历  ·  {places} 个地点  ·  {photos} 张照片")}
                        else{format!("{n} experiences  ·  {places} places  ·  {photos} photos")}
                    })}</div>
                </div>
                <div class="row-start">
                    <button class="btn secondary" on:click=move |_|d.start_ai(false)>{icon_sparkles()}{move||t("提炼经历","Extract memories")}</button>
                    <button class="btn" id="new-moment" on:click=move |_|d.fresh()>{icon_plus()}{move||t("记一件事","New memory")}</button>
                </div>
            </div>
            <Requests d=d/>
            <div class="life-actions">
                <div class="life-nav">{modes.into_iter().map(|(mode,zh,en)|view!{
                    <button class:current=move||d.mode.get()==mode aria-pressed=move||(d.mode.get()==mode).to_string()
                        on:click=move |_|{d.mode.set(mode);d.clear_filter();}>
                        {move||d.t(zh,en)}
                        {(mode==Mode::Review).then(||view!{
                            {move||{let n=d.library.with(|l|l.moments.iter().filter(|m|m.pending).count());
                                (n>0).then(||view!{<span class="pill warn">{n}</span>})}}
                        })}
                    </button>
                }).collect_view()}</div>
                <button class="btn ghost sm" on:click=move |_|d.start_ai(true)>{icon_sparkles()}{move||t("生成回顾","Create recap")}</button>
            </div>
            <div class="life-search">
                <div class="search-box">{icon_search()}<input type="search" id="life-search" prop:value=move||d.query.get()
                    aria-label=move||t("搜索个人记忆","Search personal memories")
                    placeholder=move||t("搜索地点、同行人、事件或标签","Find a place, person, story or tag")
                    on:input=move|ev|d.query.set(event_target_value(&ev))/></div>
                <select id="life-year" aria-label=move||t("按年份筛选","Filter by year") prop:value=move||d.year.get() on:change=move|ev|d.year.set(event_target_value(&ev))>
                    <option value="" selected=move||d.year.get().is_empty()>{move||t("所有年份","All years")}</option>
                    {move||years().into_iter().rev().map(|year|{
                        let key=year.clone();
                        view!{<option value=year.clone() selected=move||d.year.get()==key>{year.clone()}</option>}
                    }).collect_view()}
                </select>
                <Show when=move||!d.demo.get()>
                    <button class="btn ghost sm" title=move||t("同时锁定个人保险库","Also locks the vault") on:click=move |_|{
                        spawn_local(async move{
                            match ux::post("/api/vault/lock",json!({})).await{
                                Ok(_)=>{d.library.try_set(Library::default()); d.refresh.run(())}
                                Err(e)=>d.tell(e)
                            }
                        });
                    }>{icon_lock()}{move||t("锁定","Lock")}</button>
                </Show>
            </div>
            <Show when=move||!d.place.get().is_empty()>
                <button class="btn secondary sm life-filter" on:click=move |_|d.place.set(String::new())>
                    {icon_pin()}{move||d.place.get()}<span>{move||t("清除地点","Clear place")}" ×"</span>
                </button>
            </Show>
            <Show when=move||!d.load_error.get().is_empty()>
                <div class="feedback error" role="alert">{move||d.load_error.get()}<button class="btn secondary sm" on:click=move |_|d.reload()>{move||t("重试","Retry")}</button></div>
            </Show>
            {move||{
                let lang=d.lang.get();let mode=d.mode.get();
                let rows=d.filtered();
                if !d.loaded.get(){return view!{<p class="muted">{t("正在解锁记忆…","Loading memories…")}</p>}.into_any()}
                if rows.is_empty(){
                    let filtered=!d.query.get().is_empty()||!d.year.get().is_empty()||!d.place.get().is_empty();
                    let (message,detail)=if filtered{(t("没找到这段记忆","No matching memories"),t("试试其他地点、人物或年份。","Try another place, person or year."))}else{match mode{
                        Mode::Review=>(t("没有待确认的经历","Nothing to review"),t("工具提交的经历会先到这里。你确认后才进入时间线。","Experiences proposed by tools appear here until you approve them.")),
                        Mode::Recaps=>(t("为一段时光写回顾","Look back on a chapter"),t("勾选几段经历，让模型整理主题，保留每段回顾的出处。","Choose memories and let a model organize them into themes with sources.")),
                        Mode::Photos=>(t("还没有照片","No photos yet"),t("记一件事时，选择本机照片或保险库中的图片。","Attach local photos or copy an image from the vault when saving a memory.")),
                        Mode::Places=>(t("还没有标记地点","No places yet"),t("记录时填入地点，就能在这里按地点重温。","Add a place to a memory to find it here.")),
                        _=>(t("第一段记忆，可以从一张照片开始","Start with a photo"),t("亲手记一件事，或从一段话中提炼真实经历。个人记忆与工作指令分开保存。","Write a memory or extract experiences from a passage. They stay separate from work instructions.")),
                    }};
                    return view!{<div class="life-empty">
                        {icon_album()}<h3>{message}</h3><p>{detail}</p>
                        {if filtered{
                            view!{<button class="btn secondary sm" on:click=move |_|{d.clear_filter()}>{t("清除筛选","Reset filters")}</button>}.into_any()
                        }else if matches!(mode,Mode::Timeline|Mode::Photos|Mode::Places){
                            view!{<button class="btn secondary sm" on:click=move |_|d.fresh()>{t("添加第一段经历","Add a memory")}</button>}.into_any()
                        }else{().into_any()}}
                    </div>}.into_any()
                }
                match mode{
                    Mode::Photos=>album(d,&rows,lang).into_any(),
                    Mode::Places=>places(d,rows,lang).into_any(),
                    _=>timeline(d,rows,lang).into_any()
                }
            }}
            <Show when=move||!d.detail.get().is_empty()><editor::Details d=d/></Show>
            <Show when=move||d.ai.get().is_some()><model::Generate d=d/></Show>
            <Show when=move||d.edit.get().is_some()><editor::Editor d=d/></Show>
            <Show when=move||d.viewer.get().is_some()><editor::Lightbox d=d/></Show>
        </section>
    }
}

fn timeline(d: Desk, mut rows: Vec<Row>, lang: Lang) -> impl IntoView {
    if d.mode.get() != Mode::Timeline {
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    }
    let mut previous = String::new();
    view! {
        <div class="life-timeline">
            {rows.into_iter().map(|row|{
                let year=row.body.date.get(..4).unwrap_or_default().to_owned();
                let heading=if row.pending{lang.t("来自 Agent 的建议","Agent suggestions").into()}
                    else if row.body.kind=="recap"{lang.t("已保存的回顾","Saved recaps").into()}
                    else if year.is_empty(){lang.t("日期未定","Undated").into()}else{year};
                let label=(previous!=heading).then(||view!{<h3 class="life-year">{heading.clone()}</h3>});
                previous=heading;
                let id=row.id.clone();let title=row.body.title.clone();let category=row.category(lang);let access=row.access(lang);
                let date=if row.body.kind=="recap" {row.updated_at.get(..10).unwrap_or_default().to_owned()}else{row.display_date(lang)};
                let cover=row.photos.first().map(|file|picture(&row.id,file,true));
                let total=row.photos.len();
                view!{
                    {label}
                    <article class="life-entry" class:with-cover={total>0}>
                        <button class="life-open" on:click=move |_|d.detail.set(id.clone())>
                            <span class="life-meta"><time>{date}</time><span class="life-separator">"·"</span><span>{category}</span>
                                {(!row.body.place.is_empty()).then(||view!{<span class="life-place">{icon_pin()}{row.body.place.clone()}</span>})}
                            </span>
                            <strong>{title}</strong>
                            <span class="life-story">{row.body.story.clone()}</span>
                            <span class="life-tags">
                                {(!row.body.people.is_empty()).then(||view!{<span>{row.body.people.clone()}</span>})}
                                {row.body.tags.iter().take(4).map(|s|view!{<span>"#"{s.clone()}</span>}).collect_view()}
                                <span class="life-access">{access}</span>
                            </span>
                        </button>
                        {cover.map(|url|{
                            let id=row.id.clone();let file=row.photos[0].clone();
                            view!{<button class="life-thumb" aria-label=lang.t("查看照片","View photo")
                                on:click=move |_|d.viewer.set(Some((id.clone(),file.clone())))>
                                <img loading="lazy" src=url alt=row.body.title.clone()/>
                                {(total>1).then(||view!{<span>{total}</span>})}
                            </button>}
                        })}
                    </article>
                }
            }).collect_view()}
        </div>
    }
}

fn places(d: Desk, rows: Vec<Row>, lang: Lang) -> impl IntoView {
    let mut groups = BTreeMap::<String, Vec<Row>>::new();
    for row in rows {
        groups.entry(row.body.place.clone()).or_default().push(row)
    }
    let mut by_date = groups.into_iter().collect::<Vec<_>>();
    by_date.sort_by(|a, b| b.1[0].body.date.cmp(&a.1[0].body.date));
    view! {
        <div class="life-photo-grid">
            {by_date.into_iter().map(|(place,items)|{
                let key=place.clone();let cover=items.iter().find_map(|r|r.photos.first().map(|f|picture(&r.id,f,true)));
                let stamp=items[0].display_date(lang);let count=items.len();
                view!{
                    <button class="life-location" on:click=move |_|{d.mode.set(Mode::Timeline);d.place.set(key.clone());}>
                        <span class="life-photo-frame">{match cover{Some(src)=>view!{<img alt=place.clone() loading="lazy" src=src/>}.into_any(),None=>icon_pin().into_any()}}</span>
                        <strong>{icon_pin()}{place}</strong>
                        <span class="muted">{count}{lang.t(" 段经历 · "," memories · ")}{stamp}</span>
                    </button>
                }
            }).collect_view()}
        </div>
    }
}
fn album(d: Desk, rows: &[Row], lang: Lang) -> impl IntoView {
    let mut photos = vec![];
    for row in rows {
        for photo in &row.photos {
            let id = row.id.clone();
            let key = photo.clone();
            let url = picture(&id, &key, true);
            photos.push(view!{
                <button class="life-location" on:click=move |_|d.viewer.set(Some((id.clone(),key.clone())))>
                    <span class="life-photo-frame"><img alt=row.body.title.clone() loading="lazy" src=url/></span>
                    <strong>{row.body.title.clone()}</strong>
                    <span class="muted">{row.display_date(lang)}"  "{row.body.place.clone()}</span>
                </button>
            })
        }
    }
    view! {<div class="life-photo-grid">{photos}</div>}
}

#[component]
fn Requests(d: Desk) -> impl IntoView {
    view! {
        <For each=move||d.library.get().requests key=|r|format!("{}-{}",r.id,r.candidates.join("-"))
            children=move|req|{
                let selected=RwSignal::new(HashSet::<String>::new());
                let busy=RwSignal::new(false);
                let t=move|a,b|d.t(a,b);
                let id=StoredValue::new(req.id.clone());
                let send=move|yes:bool|{
                    if busy.get_untracked(){return}
                    let refs=if yes{selected.get_untracked().iter().filter_map(|id|d.row(id).map(|r|r.reference())).collect::<Vec<_>>()}else{vec![]};
                    if yes&&refs.is_empty(){return}
                    busy.set(true);
                    let data=json!({"id":id.get_value(),"selected":refs});
                    spawn_local(async move{
                        let result=ux::post("/api/moments/decide",data).await;
                        busy.try_set(false);
                        match result{
                            Ok(_)=>d.tell(if yes{t("已提交本次授权","Decision sent")}else{t("已拒绝","Declined")}),
                            Err(e)=>d.tell(ux::model_problem(&e,d.lang.get_untracked()))
                        }
                        d.refresh.run(());
                    });
                };
                view!{
                    <div class="card life-request">
                        <strong>{req.harness}" · "{crate::scenes::display_names(std::slice::from_ref(&req.scene))}" · "{move||t("申请查看个人记忆","Memory request")}</strong>
                        <p>{req.reason}</p>
                        <p class="muted">{move||t("查询内容","Query")}" · "{req.query}</p>
                        <p>{move||t("最多选择三条，仅发送下方文字。照片、标签和原话不发送。","Share up to three entries once. Only the text below is sent. Photos, tags and quotes stay private.")}</p>
                        {req.candidates.is_empty().then(||view!{<p class="muted">{t("没有符合当前权限的结果。","No matches under the current permissions.")}</p>})}
                        {req.candidates.into_iter().filter_map(|id|d.row(&id).map(|row|{
                            let key=id.clone();let active=move||selected.with(|s|s.contains(&key));
                            view!{<label class="life-check">
                                <input type="checkbox" prop:checked=active.clone() disabled=move||{busy.get()||(!active()&&selected.with(|s|s.len()>=3))}
                                    on:change=move|ev|selected.update(|s|{if event_target_checked(&ev){s.insert(id.clone());}else{s.remove(&id);}})/>
                                <span><strong>{row.body.title}</strong><small>{row.body.date}"  "{row.body.place}"  "{row.body.people}</small>{row.body.story}</span>
                            </label>}
                        })).collect_view()}
                        <div class="row-start">
                            <button class="btn secondary sm" disabled=move||busy.get() on:click=move |_|send(false)>{move||t("拒绝申请","Decline")}</button>
                            <button class="btn sm" disabled=move||busy.get()||selected.with(|s|s.is_empty()) on:click=move |_|send(true)>{move||t("仅发送勾选内容","Share selected once")}</button>
                        </div>
                    </div>
                }
            }/>
    }
}
