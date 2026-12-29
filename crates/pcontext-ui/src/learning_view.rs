use crate::{
    api::GuidanceDto,
    i18n::Lang,
    icons::{icon_refresh, icon_sparkles},
    ux,
};
use gloo_net::http::Request;
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use wasm_bindgen_futures::spawn_local;

#[derive(Default, Clone, Deserialize)]
struct Board {
    hosts: Vec<Host>,
    projects: BTreeMap<String, String>,
    lessons: Vec<Lesson>,
    shared: Vec<Idea>,
}
#[derive(Clone, Deserialize)]
struct Host {
    id: String,
    recall: bool,
    workflows: bool,
    pending: usize,
}
#[derive(Clone, Deserialize)]
struct Idea {
    title: String,
    version: String,
    projects: Vec<String>,
}
#[derive(Clone, Deserialize)]
struct Lesson {
    key: String,
    version: String,
    title: String,
    body: String,
    scenes: Vec<String>,
    guidance: GuidanceDto,
    evidence: Option<Evidence>,
    stats: Stats,
    needs_review: bool,
}
#[derive(Clone, Deserialize)]
struct Evidence {
    from: String,
    quote: Option<String>,
    model: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Stats {
    shown: u32,
    helpful: u32,
    harmful: u32,
}
#[derive(Clone, Deserialize)]
struct Hit {
    key: String,
    title: String,
    text: String,
    reason: String,
}

#[derive(Clone, Copy)]
struct Workspace {
    board: RwSignal<Board>,
    lang: ReadSignal<Lang>,
    host: RwSignal<String>,
    project: RwSignal<String>,
    task: RwSignal<String>,
    results: RwSignal<Option<Vec<Hit>>>,
    busy: RwSignal<bool>,
    note: RwSignal<Option<Result<String, String>>>,
    changed: Callback<()>,
    demo: ReadSignal<bool>,
}
impl Workspace {
    fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        self.lang.get().t(zh, en)
    }
    fn load(self) {
        self.busy.set(true);
        self.results.set(None);
        spawn_local(async move {
            let response = ux::read_response(Request::get("/api/learning").send().await)
                .await
                .and_then(|v| serde_json::from_value::<Board>(v).map_err(|e| e.to_string()));
            if self.busy.try_set(false).is_some() {
                return;
            }
            match response {
                Err(err) => self.note.set(Some(Err(err))),
                Ok(data) => {
                    if !data.hosts.iter().any(|b| b.id == self.host.get_untracked()) {
                        let first = data
                            .hosts
                            .iter()
                            .find(|b| b.recall)
                            .or_else(|| data.hosts.iter().find(|b| b.id == "codex"))
                            .or_else(|| data.hosts.first());
                        self.host
                            .set(first.map(|x| x.id.clone()).unwrap_or_default());
                    }
                    if !data.projects.contains_key(&self.project.get_untracked()) {
                        self.project.set(String::new())
                    }
                    self.board.set(data);
                }
            }
        });
    }
    fn update(self, action: &'static str, body: Value, msg: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.note.set(None);
        spawn_local(async move {
            let response = ux::post(&format!("/api/learning/{action}"), body).await;
            if self.busy.try_set(false).is_some() {
                return;
            }
            match response {
                Ok(_) => {
                    self.note.set(Some(Ok(msg.into())));
                    self.changed.run(());
                    self.load();
                }
                Err(e) => self.note.set(Some(Err(e))),
            }
        });
    }
    fn preview(self) {
        if self.busy.get_untracked() || self.task.get_untracked().trim().is_empty() {
            return;
        }
        self.note.set(None);
        self.results.set(None);
        self.busy.set(true);
        let data = json!({"binding":self.host.get_untracked(),"project":self.project.get_untracked(),"query":self.task.get_untracked()});
        spawn_local(async move {
            let reply = ux::post("/api/learning/preview", data)
                .await
                .and_then(|data| {
                    serde_json::from_value::<Vec<Hit>>(data["matches"].clone())
                        .map_err(|e| e.to_string())
                });
            if self.busy.try_set(false).is_some() {
                return;
            }
            match reply {
                Ok(hits) => self.results.set(Some(hits)),
                Err(err) => self.note.set(Some(Err(err))),
            }
        });
    }
}

#[component]
pub fn LearningView(
    lang: ReadSignal<Lang>,
    demo: ReadSignal<bool>,
    changed: Callback<()>,
    on_tools: Callback<()>,
    on_inbox: Callback<()>,
) -> impl IntoView {
    let w = Workspace {
        board: RwSignal::new(Board::default()),
        host: RwSignal::new(String::new()),
        project: RwSignal::new(String::new()),
        task: RwSignal::new(if demo.get_untracked() {
            lang.get_untracked()
                .t("准备上线，帮我核对一下。", "Check the production release.")
                .into()
        } else {
            String::new()
        }),
        results: RwSignal::new(None),
        busy: RwSignal::new(false),
        note: RwSignal::new(None),
        lang,
        demo,
        changed,
    };
    let t = move |zh, en| w.t(zh, en);
    let show = RwSignal::new("all".to_owned());
    let page = RwSignal::new(20usize);
    let filter = RwSignal::new(String::new());
    let reset = RwSignal::new(false);
    let matches = move |item: &Lesson| {
        let term = filter.get().trim().to_lowercase();
        let in_filter = match show.get().as_str() {
            "review" => item.needs_review,
            "project" => item.guidance.project.is_some(),
            "paused" => item.guidance.paused,
            _ => true,
        };
        in_filter
            && (term.is_empty()
                || [&item.title, &item.body, &item.guidance.trigger, &item.key]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&term)))
    };
    w.load();
    view! {
        <div class="page-header"><div><h2 class="page-title">{move||t("经验与调用","Experience")}</h2>
            <p class="page-desc">{move||t("查看一条经验何时出现，修正不合适的提醒。","See when an approved lesson appears and refine it.")}</p></div>
            <button class="btn secondary sm" disabled=move||w.busy.get() on:click=move |_|w.load()>{icon_refresh()}{move||t("刷新","Refresh")}</button>
        </div>
        <section class="card pc-preview">
            <div class="row"><h3>{icon_sparkles()}{move||t("试一条任务","Preview a task")}</h3>
                <span class="pill">{move||t("仅本机 · 不计次数","Local · no usage recorded")}</span>
            </div>
            <Show when=move||w.board.with(|b|b.hosts.is_empty()) && !w.busy.get()>
                <p class="muted">{move||t("在工具与挂载中接入一个助手后，可预览它能用到的经验。","Connect a tool to preview what it can recall.")}</p>
                <button class="btn secondary sm" on:click=move |_|on_tools.run(())>{move||t("去接入工具","Connect a tool")}</button>
            </Show>
            <Show when=move||w.board.with(|b|!b.hosts.is_empty())>
                <div class="pc-pickers">
                    <label>{move||t("目标工具","Tool")}
                        <select id="learning-host" disabled=move||w.busy.get() prop:value=move||w.host.get() on:change=move|ev|{w.host.set(event_target_value(&ev));w.results.set(None)}>
                            {move||w.board.with(|b|b.hosts.iter().map(|tool|{
                                let key=tool.id.clone();
                                view!{<option value=tool.id.clone() selected=move||w.host.get()==key>{tool.id.clone()}</option>}
                            }).collect_view())}
                        </select>
                    </label>
                    <label>{move||t("项目","Project")}
                        <select id="learning-project" disabled=move||w.busy.get() prop:value=move||w.project.get() on:change=move|ev|{w.project.set(event_target_value(&ev));w.results.set(None)}>
                            <option value="">{move||t("仅通用经验","Shared only")}</option>
                            {move||w.board.with(|b|b.projects.iter().map(|(id,name)|{
                                let key=id.clone();
                                view!{<option value=id.clone() selected=move||w.project.get()==key>{format!("{} · {}",name,id.chars().take(6).collect::<String>())}</option>}
                            }).collect_view())}
                        </select>
                    </label>
                </div>
                <div class="pc-task-line">
                    <input type="text" data-enter="run-recall" id="learning-task" disabled=move||w.busy.get()
                        placeholder=move||t("例如，发布前需要检查什么？","What should I check before a release?")
                        prop:value=move||w.task.get() on:input=move|ev|{w.task.set(event_target_value(&ev));w.results.set(None)}/>
                    <button id="run-recall" class="btn sm" disabled=move||w.busy.get()||w.task.get().trim().is_empty() on:click=move |_|w.preview()>{move||t("预览匹配","Preview")}</button>
                </div>
                <div class="row pc-recall-status">
                    {move||w.board.with(|b| b.hosts.iter().find(|h|h.id==w.host.get()).map(|h|{
                        let status=if h.recall{t("已配置动态调用","Recall configured")}else{t("仅预览，未开启动态调用","Preview only · recall off")};
                        let detail=if h.workflows{format!(" · {} {}",t("待提炼流程","Queued workflows"),h.pending)}else{String::new()};
                        view!{<span class="subtle">{format!("{status}{detail}")}
                        {(h.id=="codex" && h.recall).then(||view!{<span>" · " {t("请在 Codex 的 /hooks 中审核新增或变更的事件","Review new or changed handlers in Codex /hooks")}</span>})}
                    </span>}
                    }))}
                    <button class="btn ghost xs" on:click=move |_|on_tools.run(())>{move||t("工具与挂载","Manage tools")}</button>
                </div>
                {move||w.results.get().map(|items|if items.is_empty(){
                    view!{<p class="pc-empty">{t("没有适用的已批准经验。可换个项目或调整触发用语。","No matches. Check the project or add a trigger phrase.")}</p>}.into_any()
                }else{view!{<div class="pc-matches">{items.into_iter().map(|hit|{
                    let reason=match hit.reason.as_str(){"trigger"=>t("适用条件","Trigger"),"cue"=>t("同义说法","Alternate wording"),"related"=>t("相关任务","Related task"),"body"=>t("正文","Body"),_=>t("标题","Title")};
                    let item=w.board.with(|b| b.lessons.iter().find(|l|l.key==hit.key).cloned());
                    view!{<div><strong>{hit.title}</strong><span class="pill accent">{reason}</span>
                        {item.map(|row|{let g=row.guidance;
                            view!{
                                <p>{if row.body.is_empty(){t("匹配到技能，可按需读取完整步骤。","Matched skill. Load its steps on demand.").to_string()}else{row.body}}</p>
                                {(!g.trigger.is_empty()).then(||view!{<div class="pc-scope-line"><span>{t("适用","When")}</span>{g.trigger}</div>})}
                                {(!g.except.is_empty()).then(||view!{<div class="pc-scope-line"><span>{t("例外","Except")}</span>{g.except}</div>})}
                            }
                        })}
                        <details class="pc-details"><summary>{t("工具收到的原文","Exact context")}</summary><code>{hit.text}</code></details>
                    </div>}
                }).collect_view()}</div>}.into_any()})}
            </Show>
        </section>
        <div class="pc-learning-note" role="status" aria-live="polite">
            {move||w.note.get().map(|r|match r{Ok(msg)=>view!{<p class="feedback ok">{msg}</p>}.into_any(),Err(e)=>view!{<p class="feedback error">{e}</p>}.into_any()})}
        </div>
        {move||w.board.with(|b|b.shared.iter().map(|idea|{
            let version=idea.version.clone();
            view!{<div class="card pc-shared">
                <div class="row"><strong>{t("可跨项目复用","Ready to share")}</strong><button class="btn secondary xs" disabled=move||w.busy.get()
                    on:click=move |_|w.update("propose",json!({"version":version}),t("已送入收件箱，请核对适用范围。","Queued for review."))>{t("生成共享建议","Propose sharing")}</button></div>
                <p>{idea.title.clone()}</p><span class="muted">{idea.projects.join(" · ")}</span>
            </div>}
        }).collect_view())}
        <section class="card pc-library">
            <div class="row"><h3>{move||t("已批准的经验","Approved lessons")}</h3>
                <button class="btn secondary xs" on:click=move |_|on_inbox.run(())>{move||t("审核新建议","Review inbox")}</button></div>
            <p class="subtle">{move||t("送达只统计动态提示。请根据最终结果标记是否有用，负反馈会降低后续排序。","Delivery counts are not outcomes. Mark usefulness after the task. Negative feedback lowers ranking.")}</p>
            <div class="pc-task-line">
                <input id="learning-filter" type="search" placeholder=move||t("搜索标题、正文或适用条件","Search title, body or trigger")
                    on:input=move|ev|{filter.set(event_target_value(&ev));page.set(20)}/>
                <select prop:value=move||show.get() on:change=move|ev|{show.set(event_target_value(&ev));page.set(20)}>
                    <option value="all">{move||t("全部经验","All lessons")}</option>
                    <option value="project">{move||t("项目专属","Project only")}</option>
                    <option value="review">{move||t("建议复查","Needs review")}</option>
                    <option value="paused">{move||t("已暂停","Paused")}</option>
                </select>
            </div>
            {move||w.board.with(|b|{
                let visible:Vec<_>=b.lessons.iter().filter(|r|matches(r)).collect();
                let count=visible.len();
                view!{
                    {(count==0).then(||view!{<p class="pc-empty">{t("没有符合条件的经验。可以先在提炼收件箱批准一条建议。","No matching lessons. Approve suggestions in the inbox first.")}</p>})}
                    {visible.into_iter().take(page.get()).map(|item|view!{<LessonRow w=w item=item.clone()/>}).collect_view()}
                    {(count>page.get()).then(||view!{<button class="btn ghost sm" on:click=move |_|page.update(|p|*p+=20)>{t("显示更多","Show more")}</button>})}
                }
            })}
        </section>
        <div class="row pc-clear">
            <span class="subtle">{move||t("清空送达、反馈与待处理步骤，保留资料和收件箱。","Clear usage, feedback and queued steps. Library and inbox stay intact.")}</span>
            <button class="btn ghost xs" disabled=move||w.busy.get() on:click=move |_|{
                if reset.get_untracked(){reset.set(false);w.update("clear",json!({"confirm":true}),t("记录已清空","History cleared"))}else{reset.set(true)}
            }>{move||if reset.get(){t("确认清空记录","Confirm clear")}else{t("清空记录","Clear history")}}</button>
            <Show when=move||reset.get()><button class="btn ghost xs" on:click=move |_|reset.set(false)>{move||t("取消","Cancel")}</button></Show>
        </div>
    }
}

#[component]
fn LessonRow(w: Workspace, item: Lesson) -> impl IntoView {
    let t = move |zh, en| w.t(zh, en);
    let g = item.guidance;
    let trigger = RwSignal::new(g.trigger.clone());
    let rationale = RwSignal::new(g.rationale.clone());
    let except = RwSignal::new(g.except.clone());
    let cues = RwSignal::new(g.cues.join("，"));
    let project_dir = RwSignal::new(String::new());
    let share = RwSignal::new(false);
    let key = StoredValue::new(item.key);
    let version = StoredValue::new(item.version);
    let paused = g.paused;
    let limited = g.project.is_some();
    let note = move || {
        t(
            "经验已更新。已写入的文件请在工具页同步。",
            "Lesson updated. Sync the tools to refresh written files.",
        )
    };
    let feedback = move |vote: &'static str| {
        w.update(
            "feedback",
            json!({"version":version.get_value(),"vote":vote}),
            t("已记录本次反馈。", "Feedback recorded."),
        )
    };
    let stats = item.stats;
    let type_name = if key.get_value().starts_with("skill:") {
        "Skill"
    } else if key.get_value().starts_with("memory:") {
        t("偏好", "Preference")
    } else {
        t("规则", "Rule")
    };
    let save = move |_| {
        let dir = project_dir.get_untracked().trim().to_string();
        let aliases: Vec<_> = cues
            .get_untracked()
            .split(['，', ',', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        w.update("tune",json!({"key":key.get_value(),"version":version.get_value(),"trigger":trigger.get_untracked(),"except":except.get_untracked(),
            "rationale":rationale.get_untracked(),"cues":aliases,"project_dir":(!dir.is_empty()&&!share.get_untracked()).then_some(dir),
            "share_across_projects":share.get_untracked()}),note());
    };
    view! {
        <article class="pc-lesson">
            <div class="pc-lesson-top">
                <div><span class="pc-kind">{type_name}</span><strong>{item.title}</strong></div>
                <span class="pc-stats">{format!("{} {}  ·  {} {}  ·  {} {}",t("送达","Shown"),stats.shown,t("有用","Helpful"),stats.helpful,t("不合适","Off target"),stats.harmful)}</span>
            </div>
            <div class="pc-evidence">
                <span class="pill">{crate::scenes::display_names(&item.scenes)}</span>
                {g.project.map(|p|view!{<span class="pill accent">{if p.unassigned(){t("仅收藏 · 编辑以指定项目","Saved only · edit to assign a project").to_string()}else{p.label()}}</span>})}
                {g.reviewed.then(||view!{<span class="pill">{t("已复核","Reviewed")}</span>})}
                {paused.then(||view!{<span class="pill warn">{t("已暂停","Paused")}</span>})}
                {item.needs_review.then(||view!{<span class="pill warn">{t("建议复查","Review suggested")}</span>})}
            </div>
            {(!item.body.is_empty()).then(||view!{<div class="pc-content"><ux::ReadMore text=item.body lang=w.lang/></div>})}
            {item.evidence.map(|source| {
                let from = source.from;
                let model = source.model.map(|s|format!(" · {s}")).unwrap_or_default();
                view!{<details class="pc-details pc-original">
                    <summary>{if g.origin=="workflow" {t("查看操作依据","View recorded steps")}else{t("查看提炼依据","View source")}}</summary>
                    <div class="subtle">{format!("{from}{model}")}</div>
                    {(!g.replaces.is_empty()).then(||view!{<div class="subtle">{t("更新自","Updated from")} " · " {g.replaces}</div>})}
                    {source.quote.map(|quote|view!{<code>{quote}</code>})}
                </details>}
            })}
            <div class="row pc-lesson-actions">
                <span class="subtle">{if g.trigger.is_empty(){t("按标题和内容匹配","Match title and text").to_string()}else{format!("{} · {}",t("适用","When"),g.trigger)}}</span>
                <div class="row-start">
                    <button class="btn secondary xs" disabled=move||w.busy.get() on:click=move |_|feedback("helpful")>{t("有用","Helpful")}</button>
                    <button class="btn secondary xs" disabled=move||w.busy.get() on:click=move |_|feedback("harmful")>{t("不合适","Off target")}</button>
                    <button class="btn ghost xs" disabled=move||w.busy.get() on:click=move |_|w.update("tune",json!({"key":key.get_value(),"version":version.get_value(),"paused":!paused}),note())>{if paused{t("恢复使用","Resume")}else{t("暂停使用","Pause")}}</button>
                </div>
            </div>
            <details class="pc-details">
                <summary>{t("调整匹配与范围","Edit matching and scope")}</summary>
                <div class="pc-pickers">
                    <label>{t("适用条件","Use when")}<input type="text" prop:value=move||trigger.get() on:input=move|e|trigger.set(event_target_value(&e))/></label>
                    <label>{t("例外条件","Except when")}<input type="text" prop:value=move||except.get() on:input=move|e|except.set(event_target_value(&e))/></label>
                    <label>{t("同义说法 · 最多六项，逗号分隔","Aliases · up to six, comma separated")}<input type="text" prop:value=move||cues.get() on:input=move|e|cues.set(event_target_value(&e))/></label>
                    <label>{t("原因","Rationale")}<input type="text" prop:value=move||rationale.get() on:input=move|e|rationale.set(event_target_value(&e))/></label>
                </div>
                <Show when=move||!w.demo.get()>
                    <div class="pc-pickers">
                        <label>{t("指定项目目录 · 留空保留现状","Project path · blank keeps current scope")}
                        <input type="text" disabled=move||share.get() placeholder="/path/to/project" prop:value=move||project_dir.get() on:input=move|e|project_dir.set(event_target_value(&e))/></label>
                        {limited.then(||view!{<label class="row-start"><input type="checkbox" prop:checked=move||share.get() on:change=move|e|share.set(event_target_checked(&e))/>
                            {t("解除项目限制，分享给该场景的所有项目","Remove project restriction and share in this scene")}</label>})}
                    </div>
                </Show>
                <div class="row">
                    <button class="btn secondary sm" disabled=move||w.busy.get() on:click=save>{t("保存匹配设置","Save matching")}</button>
                    <button class="btn ghost xs" disabled=move||w.busy.get() on:click=move |_|feedback("reset")>{t("重置反馈","Reset feedback")}</button>
                </div>
            </details>
        </article>
    }
}
