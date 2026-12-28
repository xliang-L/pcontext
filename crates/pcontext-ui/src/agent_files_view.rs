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
    scenes: ReadSignal<Vec<SceneDto>>,
    set_toast: WriteSignal<Option<String>>,
    on_hub_changed: Callback<()>,
) -> impl IntoView {
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);

    let (workspace_roots, set_workspace_roots) = signal(Vec::<String>::new());
    let (new_root, set_new_root) = signal(String::new());
    let (scope_filter, set_scope_filter) = signal("all".to_string());

    let (files, set_files) = signal(Vec::<DiscoveredAgentFileDto>::new());
    let (selected_meta, set_selected_meta) = signal(Option::<DiscoveredAgentFileDto>::None);
    let (inspected, set_inspected) = signal(Option::<InspectedAgentFileDto>::None);
    let (editor_text, set_editor_text) = signal(String::new());
    let (diff_preview, set_diff_preview) = signal(Option::<DiffPreviewDto>::None);
    let (absorb_scene, set_absorb_scene) = signal("coding".to_string());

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
        set_diff_preview.set(None);
        spawn_local(async move {
            if let Ok(resp) = Request::post("/api/agent-files/inspect")
                .json(&json!({ "path": path }))
                .unwrap()
                .send()
                .await
            {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Ok(f) =
                        serde_json::from_value::<InspectedAgentFileDto>(v["file"].clone())
                    {
                        set_editor_text.set(f.user_content.clone());
                        set_inspected.set(Some(f));
                    }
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
                            "统一管理全局与项目级 CLAUDE.md / AGENTS.md / GEMINI.md；手写规则与 PContext 托管块分区隔离，每次保存自动留存快照。",
                            "Manage global and project CLAUDE.md / AGENTS.md / GEMINI.md files with split editing, live unified diffs, and 1-click backup restore."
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

                    <div class="row-start" style="flex:1; justify-content:flex-end; min-width:280px;">
                        <input
                            type="text"
                            style="flex:1; max-width:340px; padding:6px 10px;"
                            placeholder=move || t("添加工作区目录（如 ~/Projects）...", "Add workspace folder (e.g. ~/Projects)...")
                            prop:value=move || new_root.get()
                            on:input=move |ev| set_new_root.set(event_target_value(&ev))
                        />
                        <button class="btn secondary sm" on:click=move |_| {
                            let r = new_root.get().trim().to_string();
                            if r.is_empty() { return; }
                            let mut next = workspace_roots.get();
                            if !next.contains(&r) {
                                next.push(r);
                            }
                            let msg = t("工作区已添加并完成扫描", "Workspace added & scanned").to_string();
                            spawn_local(async move {
                                let _ = Request::post("/api/settings")
                                    .json(&json!({ "workspace_roots": next }))
                                    .unwrap()
                                    .send()
                                    .await;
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
                                        <button
                                            style="background:none;border:none;color:inherit;cursor:pointer;padding:0 2px;font-weight:700;"
                                            on:click=move |_| {
                                                let rem = r_rm.clone();
                                                let next: Vec<String> = workspace_roots.get().into_iter().filter(|x| x != &rem).collect();
                                                spawn_local(async move {
                                                    let _ = Request::post("/api/settings")
                                                        .json(&json!({ "workspace_roots": next }))
                                                        .unwrap()
                                                        .send()
                                                        .await;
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

            // Master / Detail Visual Workbench
            <div class="workbench-grid">
                <div class="file-list">
                    <For
                        each={move || {
                            let sf = scope_filter.get();
                            files
                                .get()
                                .into_iter()
                                .filter(|f| sf == "all" || f.scope == sf)
                                .collect::<Vec<_>>()
                        }}
                        key=|f| f.path.clone()
                        children=move |f| {
                            let f_click = f.clone();
                            let p_check = f.path.clone();
                            let is_global = f.scope == "global";
                            let exists = f.exists;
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
                                        <span class=if !exists { "pill" } else if has_managed { "pill ok" } else { "pill accent" }>
                                            {move || if !exists {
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
                                    <div class="subtle mono" style="font-size:10.5px; word-break:break-all;">
                                        {f.display_path.clone()}
                                        {if exists { format!(" · ~{} tok", f.estimated_tokens) } else { String::new() }}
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
                            let fpath_diff = fpath.clone();
                            let fpath_save = fpath.clone();
                            let fpath_dedup = fpath.clone();
                            let fpath_tpl = fpath.clone();
                            let fpath_abs = fpath.clone();
                            let fpath_rest = fpath.clone();
                            let dup_count = file.duplicate_lines.len();
                            let managed_opt = file.managed_block.clone();
                            let managed_scenes = file.managed_scenes.clone();
                            let backups = file.backups.clone();
                            let exists = file.exists;
                            let kind_hint = selected_meta.get().map(|m| m.kind).unwrap_or_else(|| "AGENTS.md".into());
                            let proj_hint = selected_meta.get().and_then(|m| m.project_name);

                            view! {
                                <div class="card">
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
                                        <div class="row-start" style="gap:6px;">
                                            {(!exists).then(|| {
                                                let p = fpath_tpl.clone();
                                                let kh = kind_hint.clone();
                                                let ph = proj_hint.clone();
                                                view! {
                                                    <button class="btn ok xs" on:click=move |_| {
                                                        let path = p.clone();
                                                        let k = kh.clone();
                                                        let pr = ph.clone();
                                                        spawn_local(async move {
                                                            if let Ok(r) = Request::post("/api/agent-files/diff")
                                                                .json(&json!({"path": path, "user_content": "", "action": "template", "kind_hint": k, "project_name": pr}))
                                                                .unwrap()
                                                                .send()
                                                                .await
                                                            {
                                                                if let Ok(v) = r.json::<Value>().await {
                                                                    if let Some(pu) = v["proposed_user_content"].as_str() {
                                                                        set_editor_text.set(pu.to_string());
                                                                    }
                                                                    if let Ok(d) = serde_json::from_value::<DiffPreviewDto>(v["diff"].clone()) {
                                                                        set_diff_preview.set(Some(d));
                                                                    }
                                                                }
                                                            }
                                                        });
                                                    }>{move || t("生成模板", "Template")}</button>
                                                }
                                            })}

                                            <button class="btn secondary xs" on:click=move |_| {
                                                let p = fpath_diff.clone();
                                                let txt = editor_text.get();
                                                spawn_local(async move {
                                                    if let Ok(r) = Request::post("/api/agent-files/diff")
                                                        .json(&json!({"path": p, "user_content": txt, "preserve_managed": true}))
                                                        .unwrap()
                                                        .send()
                                                        .await
                                                    {
                                                        if let Ok(v) = r.json::<Value>().await {
                                                            if let Ok(d) = serde_json::from_value::<DiffPreviewDto>(v["diff"].clone()) {
                                                                set_diff_preview.set(Some(d));
                                                            }
                                                        }
                                                    }
                                                });
                                            }>{move || t("预览 Diff", "Diff")}</button>

                                            {(dup_count > 0).then(|| {
                                                let p = fpath_dedup.clone();
                                                view! {
                                                    <button class="btn secondary xs" on:click=move |_| {
                                                        let path = p.clone();
                                                        let txt = editor_text.get();
                                                        let msg = t("已自动去重，请确认 Diff 后保存", "Deduplicated; review Diff and save").to_string();
                                                        spawn_local(async move {
                                                            if let Ok(r) = Request::post("/api/agent-files/diff")
                                                                .json(&json!({"path": path, "user_content": txt, "action": "deduplicate", "preserve_managed": true}))
                                                                .unwrap()
                                                                .send()
                                                                .await
                                                            {
                                                                if let Ok(v) = r.json::<Value>().await {
                                                                    if let Some(pu) = v["proposed_user_content"].as_str() {
                                                                        set_editor_text.set(pu.to_string());
                                                                    }
                                                                    if let Ok(d) = serde_json::from_value::<DiffPreviewDto>(v["diff"].clone()) {
                                                                        set_diff_preview.set(Some(d));
                                                                    }
                                                                    set_toast.set(Some(msg));
                                                                }
                                                            }
                                                        });
                                                    }>{move || t("去重", "Deduplicate")}</button>
                                                }
                                            })}

                                            <button class="btn xs" on:click=move |_| {
                                                let p = fpath_save.clone();
                                                let txt = editor_text.get();
                                                let ok_msg = t("已安全保存并自动创建备份", "Saved safely with automatic backup").to_string();
                                                let err_msg = t("保存失败", "Save failed").to_string();
                                                spawn_local(async move {
                                                    let resp = Request::post("/api/agent-files/save")
                                                        .json(&json!({"path": p, "user_content": txt, "preserve_managed": true}))
                                                        .unwrap()
                                                        .send()
                                                        .await;
                                                    match resp {
                                                        Ok(r) if r.ok() => {
                                                            if let Ok(v) = r.json::<Value>().await {
                                                                if let Ok(nf) = serde_json::from_value::<InspectedAgentFileDto>(v["file"].clone()) {
                                                                    set_editor_text.set(nf.user_content.clone());
                                                                    set_inspected.set(Some(nf));
                                                                }
                                                            }
                                                            set_diff_preview.set(None);
                                                            set_toast.set(Some(ok_msg));
                                                            load_files();
                                                        }
                                                        _ => set_toast.set(Some(err_msg)),
                                                    }
                                                });
                                            }>{move || t("安全保存", "Safe Save")}</button>
                                        </div>
                                    </div>

                                    <div class="subtle" style="margin-bottom:6px;">
                                        {move || t("手写规则区（保存时自动保留下方 PContext 托管块）", "Hand-Written Section (PContext managed block preserved automatically)")}
                                    </div>
                                    <textarea
                                        class="code-editor"
                                        prop:value=move || editor_text.get()
                                        on:input=move |ev| set_editor_text.set(event_target_value(&ev))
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
                                                    key=|s| s.id.clone()
                                                    children=move |s| {
                                                        let val = s.id.clone();
                                                        view! { <option value=val>{s.id}</option> }
                                                    }
                                                />
                                            </select>
                                        </div>
                                        <button class="btn ok xs" on:click=move |_| {
                                            let p = fpath_abs.clone();
                                            let sc = absorb_scene.get();
                                            let is_zh = lang.get() == Lang::Zh;
                                            spawn_local(async move {
                                                let resp = Request::post("/api/agent-files/absorb")
                                                    .json(&json!({"path": p, "scenes": [sc], "auto_approve": false}))
                                                    .unwrap()
                                                    .send()
                                                    .await;
                                                if let Ok(r) = resp {
                                                    if let Ok(v) = r.json::<Value>().await {
                                                        let n = v["report"]["candidates_created"].as_u64().unwrap_or(0);
                                                        let scrub = v["report"]["secrets_scrubbed"].as_u64().unwrap_or(0);
                                                        set_toast.set(Some(if is_zh {
                                                            format!("已吸收 {n} 条规则进收件箱（自动脱敏 {scrub} 处）")
                                                        } else {
                                                            format!("Absorbed {n} candidate(s) ({scrub} scrubbed)")
                                                        }));
                                                        on_hub_changed.run(());
                                                    }
                                                }
                                            });
                                        }>{move || t("吸收规则到收件箱", "Absorb to Inbox")}</button>
                                    </div>
                                </div>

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
                                                <button class="btn ghost xs" on:click=move |_| set_diff_preview.set(None)>"×"</button>
                                            </div>
                                            <div class="diff-viewer">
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

                                {managed_opt.map(|block| view! {
                                    <div class="card">
                                        <div class="row" style="margin-bottom:8px;">
                                            <strong style="font-size:13px;">
                                                {move || t("PContext 场景托管块（只读预览）", "PContext Managed Block (Read-only)")}
                                            </strong>
                                            <span class="pill ok">{format!("scenes: {}", managed_scenes.join(", "))}</span>
                                        </div>
                                        <div class="code-block">{block}</div>
                                    </div>
                                })}

                                <div class="card card-flush">
                                    <div class="card-header">
                                        <h3>{move || t("历史快照（时光机回滚）", "Backup Snapshots")}</h3>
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
                                                    view! {
                                                        <div class="list-row" style="padding:10px 16px;">
                                                            <div class="mono">
                                                                {b.filename.clone()}
                                                                " "<span class="subtle">{format!("({} B)", b.size_bytes)}</span>
                                                            </div>
                                                            <button class="btn secondary xs" on:click=move |_| {
                                                                let path = p.clone();
                                                                let bn = bname.clone();
                                                                let msg = t("已恢复至该历史快照", "Restored snapshot").to_string();
                                                                spawn_local(async move {
                                                                    if let Ok(r) = Request::post("/api/agent-files/restore")
                                                                        .json(&json!({"path": path, "backup_filename": bn}))
                                                                        .unwrap()
                                                                        .send()
                                                                        .await
                                                                    {
                                                                        if let Ok(v) = r.json::<Value>().await {
                                                                            if let Ok(nf) = serde_json::from_value::<InspectedAgentFileDto>(v["file"].clone()) {
                                                                                set_editor_text.set(nf.user_content.clone());
                                                                                set_inspected.set(Some(nf));
                                                                                set_toast.set(Some(msg));
                                                                                load_files();
                                                                            }
                                                                        }
                                                                    }
                                                                });
                                                            }>{move || t("恢复", "Restore")}</button>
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
