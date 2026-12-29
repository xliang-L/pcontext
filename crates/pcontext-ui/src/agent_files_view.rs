use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::api::*;
use crate::i18n::Lang;
use crate::icons::*;

#[component]
pub fn AgentFilesView(
    lang: ReadSignal<Lang>,
    drafts: RwSignal<std::collections::HashMap<String, (String, String)>>,
    scenes: ReadSignal<Vec<SceneDto>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    let (workspace_roots, set_workspace_roots) = signal(Vec::<String>::new());
    let (new_root, set_new_root) = signal(String::new());
    let (file_filter, set_file_filter) = signal(String::new());
    let (create_path, set_create_path) = signal(String::new());
    let (show_create, set_show_create) = signal(false);
    let (scope_filter, set_scope_filter) = signal("all".to_string());

    let (files, set_files) = signal(Vec::<DiscoveredAgentFileDto>::new());
    let (selected_meta, set_selected_meta) = signal(Option::<DiscoveredAgentFileDto>::None);
    let (inspected, set_inspected) = signal(Option::<InspectedAgentFileDto>::None);
    let (editor_text, set_editor_text) = signal(String::new());
    let (conflict, set_conflict) = signal(false);
    let (diff_preview, set_diff_preview) = signal(Option::<DiffPreviewDto>::None);
    let (project_scenes, set_project_scenes) = signal(Vec::<String>::new());
    let (project_budget, set_project_budget) = signal(2400usize);
    let (attached, set_attached) = signal(false);
    let (previewing, set_previewing) = signal(false);
    let (confirm_restore, set_confirm_restore) = signal(Option::<String>::None);
    let (confirm_detach, set_confirm_detach) = signal(false);
    let (absorb_scene, set_absorb_scene) = signal("coding".to_string());

    Effect::new(move |_| {
        let list = scenes.get();
        if !list.is_empty() && !list.iter().any(|s| s.id == absorb_scene.get_untracked()) {
            set_absorb_scene.set(crate::scenes::work_default(&list));
        }
    });

    let load_files = move || {
        spawn_local(async move {
            if let Ok(resp) = Request::get("/api/agent-files").send().await {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(roots) =
                        serde_json::from_value::<Vec<String>>(v["workspace_roots"].clone())
                    {
                        set_workspace_roots.set(roots);
                    }
                    if let Ok(list) =
                        serde_json::from_value::<Vec<DiscoveredAgentFileDto>>(v["files"].clone())
                    {
                        set_files.set(list);
                    }
                }
            }
        });
    };

    let open_file = move |meta: DiscoveredAgentFileDto| {
        let path = meta.path.clone();
        set_selected_meta.set(Some(meta));
        set_conflict.set(false);
        set_diff_preview.set(None);
        set_inspected.set(None);
        set_previewing.set(false);
        set_confirm_restore.set(None);
        set_confirm_detach.set(false);
        spawn_local(async move {
            let result = crate::ux::post("/api/agent-files/inspect", json!({"path":path})).await;
            // A post-restore refresh can finish after navigation to the inbox.
            if !selected_meta
                .try_get_untracked()
                .flatten()
                .is_some_and(|m| m.path == path)
            {
                return;
            }
            match result {
                Ok(v) => {
                    if let Ok(f) =
                        serde_json::from_value::<InspectedAgentFileDto>(v["file"].clone())
                    {
                        set_show_create.set(false);
                        set_attached.set(!v["project"].is_null());
                        set_project_scenes.set(
                            serde_json::from_value(v["project"]["scenes"].clone()).unwrap_or_else(
                                |_| {
                                    if scenes.get_untracked().iter().any(|s| s.id == "coding") {
                                        vec!["coding".into()]
                                    } else {
                                        vec!["core".into()]
                                    }
                                },
                            ),
                        );
                        set_project_budget
                            .set(v["project"]["max_tokens"].as_u64().unwrap_or(2400) as usize);
                        let draft = drafts
                            .with_untracked(|d| d.get(&f.path).filter(|_| !f.read_only).cloned());
                        if let Some((original, value)) = draft {
                            if f.raw_content != original && f.user_content != value {
                                set_toast.set(Some(
                                    t(
                                        "文件已在外部变化，草稿仍保留，请核对后重新编辑。",
                                        "File changed externally. Draft retained for comparison.",
                                    )
                                    .into(),
                                ));
                                set_conflict.set(true);
                            }
                            set_editor_text.set(value);
                        } else {
                            set_editor_text.set(f.user_content.clone());
                        }
                        set_inspected.set(Some(f));
                    }
                }
                Err(e) => set_toast.set(Some(e)),
            }
        });
    };

    Effect::new(move |_| {
        if let Some(file) = inspected.get() {
            let txt = editor_text.get();
            if !file.read_only {
                let stale = conflict.get();
                drafts.update(|d| {
                    if txt == file.user_content {
                        d.remove(&file.path);
                    } else {
                        let base = if stale {
                            d.get(&file.path)
                                .map(|(v, _)| v.clone())
                                .unwrap_or(file.raw_content)
                        } else {
                            file.raw_content
                        };
                        d.insert(file.path, (base, txt));
                    }
                });
            }
        }
    });
    let filtered = move || {
        let scope = scope_filter.get();
        let q = file_filter.get().trim().to_lowercase();
        let mut fs = files
            .get()
            .into_iter()
            .filter(|f| {
                (scope == "all" || f.scope == scope)
                    && (q.is_empty()
                        || f.display_path.to_lowercase().contains(&q)
                        || f.harness.to_lowercase().contains(&q))
            })
            .collect::<Vec<_>>();
        fs.sort_by_key(|f| !f.exists);
        fs
    };
    let request_diff = move |action: &'static str| {
        let Some(file) = inspected.get_untracked() else {
            return;
        };
        let Some(meta) = selected_meta.get_untracked() else {
            return;
        };
        let path = file.path;
        let txt = editor_text.get_untracked();
        let data = json!({"path":path,"user_content":txt,"action":action,"kind_hint":meta.kind,"project_name":meta.project_name,"preserve_managed":true});
        spawn_local(async move {
            let result = crate::ux::post("/api/agent-files/diff", data).await;
            if !inspected.get_untracked().is_some_and(|f| f.path == path)
                || editor_text.get_untracked() != txt
            {
                return;
            }
            match result {
                Ok(v) => {
                    if let Ok(d) = serde_json::from_value::<DiffPreviewDto>(v["diff"].clone()) {
                        if action != "preview" {
                            if let Some(text) = v["proposed_user_content"].as_str() {
                                set_editor_text.set(text.into());
                            }
                        }
                        set_diff_preview.set(Some(d));
                        set_previewing.set(false);
                        request_animation_frame(|| {
                            if let Some(el) = document().get_element_by_id("file-diff") {
                                el.scroll_into_view_with_bool(false);
                            }
                        });
                    } else {
                        set_toast.set(Some(
                            t("无法读取文件差异", "Could not read the diff").into(),
                        ));
                    }
                }
                Err(e) => set_toast.set(Some(e)),
            }
        });
    };
    let change_project = move |action: &'static str| {
        let Some(f) = inspected.get() else {
            return;
        };
        let Some(meta) = selected_meta.get() else {
            return;
        };
        if editor_text.get() != f.user_content {
            set_toast.set(Some(t("请先保存手写内容", "Save your edits first").into()));
            return;
        }
        if action == "detach" && !confirm_detach.get() {
            set_confirm_detach.set(true);
            return;
        }
        let body = json!({"path":f.path,"scenes":project_scenes.get(),"max_tokens":project_budget.get(),"action":action,"expected_raw":f.raw_content});
        let ok = if action == "detach" {
            t("已解除项目挂载", "Project detached")
        } else {
            t("项目规则已应用", "Project rules applied")
        }
        .to_string();
        spawn_local(async move {
            match crate::ux::post("/api/agent-files/project", body.clone()).await {
                Ok(v) if action == "preview" => {
                    if selected_meta
                        .get_untracked()
                        .is_some_and(|m| m.path == meta.path)
                        && serde_json::to_value(project_scenes.get_untracked()).ok()
                            == Some(body["scenes"].clone())
                        && body["max_tokens"].as_u64()
                            == Some(project_budget.get_untracked() as u64)
                        && inspected
                            .get_untracked()
                            .is_some_and(|f| f.user_content == editor_text.get_untracked())
                    {
                        set_diff_preview
                            .set(serde_json::from_value(v["report"]["diff"].clone()).ok());
                        set_previewing.set(true);
                        request_animation_frame(|| {
                            if let Some(el) = document().get_element_by_id("file-diff") {
                                el.scroll_into_view_with_bool(false);
                            }
                        });
                    }
                }
                Ok(_) => {
                    set_toast.set(Some(ok));
                    load_files();
                    if selected_meta
                        .get_untracked()
                        .is_some_and(|m| m.path == meta.path)
                    {
                        open_file(meta);
                    }
                    on_hub_changed.run(());
                }
                Err(e) => {
                    set_previewing.set(false);
                    set_toast.set(Some(e));
                }
            }
        });
    };

    Effect::new(move |_| {
        load_files();
    });

    view! {
        <div>
            <div class="page-header">
                <div>
                    <h2 class="page-title">{move || t("指令文件", "Agent Files")}</h2>
                    <div class="page-desc">
                        {move || t(
                            "查看工具正在使用的规则。手写内容与托管内容分开，修改前会备份。",
                            "Review global and project instructions. Edits preserve managed content and create backups."
                        )}
                    </div>
                </div>
                <button class="btn secondary sm" on:click=move |_| load_files()>
                    {icon_refresh()}
                    <span>{move || t("重新扫描", "Rescan")}</span>
                </button>
            </div>

            // Compact Scope + Workspace Roots Bar
            <div class="card" style="padding:14px 16px;">
                <div class="row" style="margin-bottom:10px;">
                    <div class="segmented" style="margin-bottom:0;">
                        <button
                            class=move || if scope_filter.get() == "all" { "seg-btn active" } else { "seg-btn" }
                            on:click=move |_| set_scope_filter.set("all".into())
                        >{move || t("全部", "All")}</button>
                        <button
                            class=move || if scope_filter.get() == "global" { "seg-btn active" } else { "seg-btn" }
                            on:click=move |_| set_scope_filter.set("global".into())
                        >{move || t("全局工具", "Global")}</button>
                        <button
                            class=move || if scope_filter.get() == "project" { "seg-btn active" } else { "seg-btn" }
                            on:click=move |_| set_scope_filter.set("project".into())
                        >{move || t("项目工作区", "Projects")}</button>
                    </div>

                    <div class="row-start regular-only" style="flex:1; justify-content:flex-end; min-width:280px;">
                        <input
                            type="text"
                            style="flex:1; max-width:340px; padding:6px 10px;"
                            data-enter="add-workspace"
                            placeholder=move || t("添加工作区目录（如 ~/Projects）...", "Add workspace folder (e.g. ~/Projects)...")
                            prop:value=move || new_root.get()
                            on:input=move |ev| set_new_root.set(event_target_value(&ev))
                        />
                        <button class="btn secondary sm" id="add-workspace" on:click=move |_| {
                            let r = new_root.get().trim().to_string();
                            if r.is_empty() { return; }
                            let mut next = workspace_roots.get();
                            if !next.contains(&r) {
                                next.push(r);
                            }
                            let msg = t("工作区已添加并完成扫描", "Workspace added & scanned").to_string();
                            spawn_local(async move {
                                if let Err(e)=crate::ux::read_response(Request::post("/api/settings")
                                    .json(&json!({ "workspace_roots": next }))
                                    .unwrap()
                                    .send()
                                    .await).await{set_toast.set(Some(e));return;}
                                set_new_root.set(String::new());
                                set_toast.set(Some(msg));
                                load_files();
                            });
                        }>
                            {icon_plus()}
                            <span>{move || t("添加目录", "Add Folder")}</span>
                        </button>
                    </div>
                </div>

                <Show when=move || !workspace_roots.get().is_empty()>
                    <div class="chips">
                        <For
                            each=move || workspace_roots.get()
                            key=|r| r.clone()
                            children=move |r| {
                                let r_rm = r.clone();
                                view! {
                                    <span class="pill accent">
                                        {r}
                                        " "
                                        <button class="regular-only"
                                            style="background:none;border:none;color:inherit;cursor:pointer;padding:0 2px;font-weight:700;"
                                            on:click=move |_| {
                                                let rem = r_rm.clone();
                                                let next: Vec<String> = workspace_roots.get().into_iter().filter(|x| x != &rem).collect();
                                                spawn_local(async move {
                                                    if let Err(e)=crate::ux::read_response(Request::post("/api/settings")
                                                        .json(&json!({ "workspace_roots": next }))
                                                        .unwrap()
                                                        .send()
                                                        .await).await{set_toast.set(Some(e));return;}
                                                    load_files();
                                                });
                                            }
                                        >"×"</button>
                                    </span>
                                }
                            }
                        />
                    </div>
                </Show>
            </div>

            <div class="row file-controls">
                <div class="search-box">
                    {icon_search()}
                    <input type="search" prop:value=move||file_filter.get() on:input=move|e|set_file_filter.set(event_target_value(&e))
                        placeholder=move||t("按文件、项目或工具筛选","Filter by file, project or tool")/>
                </div>
                <span class="subtle">{move||format!("{} {}",filtered().len(),t("个文件位置","locations"))}</span>
                <Show when=move||!workspace_roots.get().is_empty()>
                    <button class="btn secondary sm" on:click=move |_|{set_show_create.update(|v|*v = !*v);request_animation_frame(||crate::ux::focus("project-new"));}>
                        {icon_plus()}{move||t("项目指令文件","Project file")}
                    </button>
                </Show>
            </div>
            <Show when=move||show_create.get()>
                <div class="card">
                    <label class="field-label" for="project-new">{move||t("输入工作区内的完整文件路径，可先预览再创建","Enter a workspace file path. Preview before creating it.")}</label>
                    <div class="row-start" style="margin-top:8px">
                        <input id="project-new" data-enter="open-project" type="text" style="flex:1;" placeholder="~/Projects/atlas/AGENTS.md"
                           prop:value=move||create_path.get() on:input=move|e|set_create_path.set(event_target_value(&e))/>
                        <button class="btn sm" id="open-project" disabled=move||create_path.get().trim().is_empty() on:click=move |_|{
                            let path=create_path.get().trim().to_string();
                            let kind=path.rsplit('/').next().unwrap_or("AGENTS.md").to_owned();
                            open_file(DiscoveredAgentFileDto{display_path:path.clone(),path,harness:"project".into(),scope:"project".into(),
                                kind,is_link:false,exists:false,has_managed_block:false,project_name:None,estimated_tokens:0});
                        }>{move||t("打开或新建","Open or create")}</button>
                    </div>
                </div>
            </Show>
            // Master / detail workbench
            <div class="workbench-grid">
                <div class="file-list">
                    <Show when=move||filtered().is_empty()>
                        <p class="muted">{move||t("没有匹配的文件。添加工作区或调整筛选条件。","No matching files. Add a folder or change filters.")}</p>
                    </Show>
                    <For
                        each=filtered
                        key=|f| (f.path.clone(),f.exists,f.estimated_tokens,f.has_managed_block,f.is_link)
                        children=move |f| {
                            let f_click = f.clone();
                            let draft_path=f.path.clone();
                            let p_check = f.path.clone();
                            let is_global = f.scope == "global";
                            let exists = f.exists;
                            let link = f.is_link;
                            let has_managed = f.has_managed_block;
                            view! {
                                <button
                                    class=move || {
                                        if selected_meta.get().as_ref().map(|m| m.path.as_str()) == Some(p_check.as_str()) {
                                            "file-row selected"
                                        } else {
                                            "file-row"
                                        }
                                    }
                                    on:click=move |_| open_file(f_click.clone())
                                >
                                    <div class="row" style="margin-bottom:4px;">
                                        <strong style="font-size:13px;">{f.kind.clone()}</strong>
                                        <Show when=move||drafts.with(|d|d.contains_key(&draft_path))><span class="pill warn">{move||t("草稿","Draft")}</span></Show>
                                        <span class=if !exists { "pill" } else if has_managed { "pill ok" } else { "pill accent" }>
                                            {move || if link {
                                                t("链接 · 只读", "Link · read only")
                                            } else if !exists {
                                                t("未创建", "Missing")
                                            } else if has_managed {
                                                t("已托管", "Managed")
                                            } else {
                                                t("手写", "User")
                                            }}
                                        </span>
                                    </div>
                                    <div class="row-start" style="gap:4px; margin-bottom:4px;">
                                        <span class="pill">{move || if is_global { t("全局", "Global") } else { t("项目", "Project") }}</span>
                                        <span class="pill">{f.harness.clone()}</span>
                                        {f.project_name.clone().map(|p| view! { <span class="pill warn">{p}</span> })}
                                    </div>
                                    <div class="subtle mono" style="font-size:11px;overflow-wrap:anywhere;">
                                        {f.display_path.clone()}
                                        {if exists && !link { format!(" · ~{} tok", f.estimated_tokens) } else { String::new() }}
                                    </div>
                                </button>
                            }
                        }
                    />
                </div>

                <div class="editor-pane">
                    <Show when=move || inspected.get().is_none()>
                        <div class="card">
                            <div class="empty-state" style="padding:48px 20px;">
                                <div class="empty-icon">{icon_file_code()}</div>
                                <div class="empty-title">{move || t("选择左侧任意指令文件开始查看或编辑", "Select an Instruction File on the Left")}</div>
                                <div class="empty-sub">
                                    {move || t(
                                        "支持分区编辑手写规则、保存前 Unified Diff 预览、一键去重、反向吸收规则到收件箱以及历史快照回滚。",
                                        "Safely edit hand-written rules with live unified diffs, auto-deduplicate, reverse-absorb into Inbox, and 1-click backup restore."
                                    )}
                                </div>
                            </div>
                        </div>
                    </Show>

                    <Show when=move || inspected.get().is_some()>
                        {move || inspected.get().map(|file| {
                            let fpath = file.path.clone();
                            let fpath_save = fpath.clone();
                            let fpath_abs = fpath.clone();
                            let fpath_rest = fpath.clone();
                            let dup_count = file.duplicate_lines.len();
                            let managed_opt = file.managed_block.clone();
                            let managed_scenes = file.managed_scenes.clone();
                            let backups = file.backups.clone();
                            let exists = file.exists;
                            let is_project=selected_meta.get().is_some_and(|m|m.scope=="project");
                            let original=file.raw_content.clone();
                            let readonly=file.read_only;
                            let linked=file.link_target.is_some();
                            let discard_path=fpath.clone();
                            let changed=move||inspected.with(|f|f.as_ref().is_some_and(|x| x.user_content!=editor_text.get()));
                            view! {
                                {(is_project && !readonly).then(||view!{
                                    <div class="card project-panel">
                                        <div class="row"><h3>{move||t("仅在此项目使用","Use only in this project")}</h3>
                                            <span class="pill accent">{move||if attached.get(){t("已挂载","Attached")}else{t("未挂载","Not attached")}}</span>
                                        </div>
                                        <p class="subtle">{move||t("只更新当前文件，保留手写规则。不会更改全局授权。","Updates only this file, preserving your rules and global permissions.")}</p>
                                        <div class="chips">
                                            <For each=move||scenes.get() key=SceneDto::key children=move|s|{
                                                let id=s.id.clone();let choose=s.id.clone();
                                                view!{<button class=move||if project_scenes.get().contains(&id){"chip selected"}else{"chip"}
                                                    on:click=move |_|{
                                                        set_project_scenes.update(|list|if list.contains(&choose){list.retain(|s|s!=&choose)}else{list.push(choose.clone());});
                                                        set_previewing.set(false);set_diff_preview.set(None);
                                                    }>{s.display(lang)}</button>}
                                            }/>
                                            <crate::scenes::NewScene/>
                                        </div>
                                        <div class="row-start" style="margin-top:12px">
                                            <span class="subtle">"Tokens"</span>
                                            <input type="number" min="200" max="16000" style="width:90px;" prop:value=move||project_budget.get().to_string()
                                              on:input=move|e|{set_previewing.set(false);set_diff_preview.set(None);set_project_budget.set(event_target_value(&e).parse().unwrap_or(2400));}/>
                                            <button class="btn secondary xs" disabled=move||project_scenes.get().is_empty() on:click=move |_|change_project("preview")>
                                                {move||t("预览项目规则","Preview project rules")}
                                            </button>
                                            <Show when=move||previewing.get()>
                                                <button class="btn xs" on:click=move |_|change_project("apply")>{move||t("应用到此文件","Apply to file")}</button>
                                            </Show>
                                            <Show when=move||attached.get()>
                                                <button class="btn ghost xs" on:click=move |_|change_project("detach")>{move||if confirm_detach.get(){t("确认解除","Confirm detach")}else{t("解除挂载","Detach")}}</button>
                                            </Show>
                                        </div>
                                    </div>
                                })}
                                <Show when=move||conflict.get()>
                                    <div class="card sync-report" role="alert">
                                        <strong>{move||t("磁盘文件已变更，草稿已保留","The file changed. Your draft is still here.")}</strong>
                                        <p>{move||t("可以放弃草稿并载入磁盘版本，或先对照差异再决定是否保留草稿。","Discard the draft to reload the file or review the diff before keeping your edits.")}</p>
                                        <div class="row-start">
                                            <button class="btn secondary sm" on:click=move |_|request_diff("preview")>{move||t("对照磁盘版本","Compare with disk")}</button>
                                            <button class="btn sm" disabled=move||diff_preview.get().is_none() on:click=move |_|{set_conflict.set(false);set_toast.set(Some(t("草稿已保留，确认后再保存","Draft retained. Save to apply it.").into()));}>
                                                {move||t("保留本地草稿","Keep draft")}
                                            </button>
                                        </div>
                                    </div>
                                </Show>
                                <Show when=move || diff_preview.get().is_some()>
                                    {move || diff_preview.get().map(|d| view! {
                                        <div class="card">
                                            <div class="row" style="margin-bottom:8px;">
                                                <div class="row-start">
                                                    <strong>{move || t("变更 Diff 预览", "Unified Diff")}</strong>
                                                    <span class="pill ok">{format!("+{}", d.added)}</span>
                                                    <span class="pill danger">{format!("-{}", d.removed)}</span>
                                                    {(!d.changed).then(|| view! { <span class="pill">{move || t("无变更", "No changes")}</span> })}
                                                </div>
                                                <button class="btn ghost xs" on:click=move |_| {set_diff_preview.set(None);set_previewing.set(false);}>"×"</button>
                                            </div>
                                            <div class="diff-viewer" id="file-diff">
                                                {d.lines.into_iter().map(|dl| {
                                                    let (cls, prefix) = match dl.kind.as_str() {
                                                        "add" => ("diff-line add", "+ "),
                                                        "del" => ("diff-line del", "- "),
                                                        _ => ("diff-line ctx", "  "),
                                                    };
                                                    view! { <div class=cls>{format!("{prefix}{}", dl.text)}</div> }
                                                }).collect::<Vec<_>>()}
                                            </div>
                                        </div>
                                    })}
                                </Show>

                                <div class="card" class:managed-only=readonly>
                                    <div class="row" style="margin-bottom:12px;">
                                        <div class="row-start" style="gap:6px;">
                                            <strong class="mono" style="font-size:12.5px;">{file.display_path.clone()}</strong>
                                            <span class="pill">{format!("~{} tok", file.estimated_tokens)}</span>
                                            {(dup_count > 0).then(|| view! {
                                                <span class="pill warn">
                                                    {move || if lang.get() == Lang::Zh {
                                                        format!("{dup_count} 条重复")
                                                    } else {
                                                        format!("{dup_count} dup")
                                                    }}
                                                </span>
                                            })}
                                        </div>
                                        <div class="row-start editor-actions" style="gap:6px;">
                                            {let meta=selected_meta.get(); let path=discard_path.clone();
                                              view!{<button class="btn ghost xs" disabled=move||!changed() on:click=move |_|{
                                                drafts.update(|d| {d.remove(&path);});
                                                if let Some(m)=meta.clone(){open_file(m);}
                                            }>{move||t("放弃草稿","Discard")}</button>}}
                                            {(!exists).then(|| view!{
                                                <button class="btn ok xs" disabled=changed on:click=move |_|request_diff("template")>{move||t("生成模板","Template")}</button>
                                            })}
                                            <button class="btn secondary xs" on:click=move |_|request_diff("preview")>{move||t("预览 Diff","Diff")}</button>
                                            {(dup_count>0).then(||view!{
                                                <button class="btn secondary xs" on:click=move |_|request_diff("deduplicate")>{move||t("去重","Deduplicate")}</button>
                                            })}

                                            <button class="btn xs" disabled=move||readonly||conflict.get()||!changed() on:click=move |_| {
                                                let p = fpath_save.clone();
                                                let expected=original.clone();
                                                let txt = editor_text.get();
                                                let ok_msg = t("已保存文件", "File saved").to_string();

                                                spawn_local(async move {
                                                    let resp = Request::post("/api/agent-files/save")
                                                        .json(&json!({"path": p, "user_content": txt, "preserve_managed": true,"expected_raw":expected}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    let stale=resp.as_ref().is_ok_and(|r|r.status()==409);
                                                    match crate::ux::read_response(resp).await{
                                                        Ok(v)=>{
                                                            if let Ok(nf)=serde_json::from_value::<InspectedAgentFileDto>(v["file"].clone()){
                                                                drafts.update(|d| {
                                                                    if let Some((base,current))=d.get_mut(&p) {
                                                                        if *current==txt {d.remove(&p);}else{base.clone_from(&nf.raw_content);}
                                                                    }
                                                                });
                                                                if inspected.get_untracked().is_some_and(|file|file.path==p){
                                                                    if editor_text.get_untracked()==txt {set_editor_text.set(nf.user_content.clone());}
                                                                    set_inspected.set(Some(nf));set_diff_preview.set(None);
                                                                    set_conflict.set(false);
                                                                }
                                                            }
                                                            set_toast.set(Some(ok_msg));load_files();on_hub_changed.run(());
                                                        }
                                                        Err(e)=>{
                                                            if stale && inspected.get_untracked().is_some_and(|file|file.path==p){
                                                                if let Some(m)=selected_meta.get_untracked(){open_file(m);}
                                                            }
                                                            set_toast.set(Some(e));
                                                        }
                                                    }
                                                });
                                            }>{move || t("安全保存", "Safe Save")}</button>
                                        </div>
                                    </div>

                                    <div class="subtle" style="margin-bottom:6px;">
                                        {move || if linked {t("链接目标只读，请在原文件中修改。","Read-only link. Edit the original file.")}else if readonly {t("此文件由工具挂载自动生成。请在知识与技能中修改来源。","Generated bundle. Edit the source in Context & Skills.")}else if changed(){t("手写规则 · 有未保存的更改","Your rules · Unsaved changes")}else{t("手写规则 · 保存时保留托管区","Your rules · Managed content stays intact")}}
                                    </div>
                                    {file.link_target.map(|target|view!{
                                        <div class="mono subtle" style="overflow-wrap:anywhere">{format!("→ {target}")}</div>
                                        <div class="code-block">{file.user_content}</div>
                                    })}
                                    <textarea
                                        class="code-editor"
                                        prop:value=move || editor_text.get()
                                        readonly=readonly on:input=move |ev| {set_editor_text.set(event_target_value(&ev));set_diff_preview.set(None);set_previewing.set(false);}
                                    ></textarea>

                                    <div class="row" style="margin-top:12px; padding-top:12px; border-top:1px solid var(--border-subtle);">
                                        <div class="row-start">
                                            <span class="subtle">{move || t("反向吸收到场景：", "Absorb into Scene:")}</span>
                                            <select
                                                style="padding:5px 9px; font-size:12px;"
                                                prop:value=move || absorb_scene.get()
                                                on:change=move |ev| set_absorb_scene.set(event_target_value(&ev))
                                            >
                                                <For
                                                    each=move || scenes.get()
                                                    key=SceneDto::key
                                                    children=move |s| {
                                                        let val = s.id.clone();
                                                        let id=val.clone(); view! { <option value=val selected=move||absorb_scene.get()==id>{s.display(lang)}</option> }
                                                    }
                                                />
                                            </select>
                                        </div>
                                        <button class="btn ok xs" disabled=move||changed()||!exists||readonly on:click=move |_| {
                                            let p = fpath_abs.clone();
                                            let sc = absorb_scene.get();
                                            let is_zh = lang.get() == Lang::Zh;
                                            spawn_local(async move {
                                                match crate::ux::post("/api/agent-files/absorb",json!({"path":p,"scenes":[sc],"auto_approve":false})).await{
                                                    Ok(v)=>{
                                                        let report=&v["report"];
                                                        let n=report["candidates_created"].as_u64().unwrap_or(0);
                                                        let scrub=report["secrets_scrubbed"].as_u64().unwrap_or(0);
                                                        let dup=report["duplicates_skipped"].as_u64().unwrap_or(0);
                                                        set_toast.set(Some(if is_zh{format!("新增 {n} 条待审 · 跳过 {dup} 条重复 · 脱敏 {scrub} 处")}else{format!("{n} queued · {dup} duplicates · {scrub} redactions")}));
                                                        on_hub_changed.run(());
                                                    }
                                                    Err(e)=>set_toast.set(Some(e))
                                                }
                                            });
                                        }>{move || t("吸收规则到收件箱", "Absorb to Inbox")}</button>
                                    </div>
                                </div>

                                {managed_opt.map(|block| view! {
                                    <div class="card">
                                        <div class="row" style="margin-bottom:8px;">
                                            <strong style="font-size:13px;">
                                                {move || t("PContext 场景托管块（只读预览）", "PContext Managed Block (Read-only)")}
                                            </strong>
                                            <span class="pill ok">{crate::scenes::display_names(&managed_scenes)}</span>
                                        </div>
                                        <div class="code-block">{block}</div>
                                    </div>
                                })}

                                <div class="card card-flush" hidden=linked>
                                    <div class="card-header">
                                        <h3>{move || t("历史快照", "Backup Snapshots")}</h3>
                                        <span class="subtle">{format!("{}", backups.len())}</span>
                                    </div>
                                    {if backups.is_empty() {
                                        view! {
                                            <div class="empty-state" style="padding:20px;">
                                                <div class="empty-sub">{move || t("保存文件后将自动在此留存快照。", "Backups are captured automatically before every edit.")}</div>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <div>
                                                {backups.into_iter().map(|b| {
                                                    let p = fpath_rest.clone();
                                                    let bname = b.filename.clone();
                                                    let check=bname.clone();
                                                    view! {
                                                        <div class="list-row" style="padding:10px 16px;">
                                                            <div class="mono">
                                                                {b.filename.clone()}
                                                                " "<span class="subtle">{format!("({} B)", b.size_bytes)}</span>
                                                            </div>
                                                            <button class="btn secondary xs" disabled=move||changed()||conflict.get() on:click=move |_| {
                                                                let Some(current)=inspected.get_untracked() else {return;};
                                                                let path = p.clone();
                                                                let bn = bname.clone();
                                                                if confirm_restore.get().as_ref()!=Some(&bn){set_confirm_restore.set(Some(bn));return;}
                                                                set_confirm_restore.set(None);
                                                                let msg = t("已恢复至该历史快照", "Restored snapshot").to_string();
                                                                spawn_local(async move {
                                                                    let data=json!({"path":path,"backup_filename":bn,"expected_raw":current.raw_content});
                                                                    match crate::ux::post("/api/agent-files/restore",data).await {
                                                                        Ok(_)=>{
                                                                            let Some(active) = inspected.try_get_untracked() else { return };
                                                                            if active.is_some_and(|f|f.path==path) {
                                                                                if let Some(m)=selected_meta.get_untracked(){open_file(m);}
                                                                            }
                                                                            set_toast.set(Some(msg));load_files();on_hub_changed.run(());
                                                                        }
                                                                        Err(e)=>set_toast.set(Some(e)),
                                                                    }
                                                                });
                                                            }>{move || if confirm_restore.get().as_ref()==Some(&check){t("确认恢复","Confirm restore")}else{t("恢复", "Restore")}}</button>
                                                        </div>
                                                    }
                                                }).collect::<Vec<_>>()}
                                            </div>
                                        }.into_any()
                                    }}
                                </div>
                            }
                        })}
                    </Show>
                </div>
            </div>
        </div>
    }
}
