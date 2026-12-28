use gloo_net::http::Request;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen_futures::spawn_local;

use crate::api::*;
use crate::i18n::Lang;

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
            <div class="section-header">
                <div>
                    <h2>{move || t("指令文件工作台（Agent Files）", "Agent Files Workbench")}</h2>
                    <div class="muted" style="margin-top:3px;">
                        {move || t(
                            "直接扫描并安全编辑各工具与项目里的 CLAUDE.md / AGENTS.md / GEMINI.md；手写区与下方 PContext 场景托管块互不覆盖。",
                            "Discover and safely edit global & project CLAUDE.md / AGENTS.md / GEMINI.md files; hand-written rules stay cleanly separated from PContext's managed scene block."
                        )}
                    </div>
                </div>
                <button class="btn secondary" on:click=move |_| load_files()>
                    {move || t("重新扫描", "Rescan")}
                </button>
            </div>

            // Workspace Roots Configuration Bar
            <div class="card">
                <div class="row" style="margin-bottom:8px;">
                    <strong style="font-size:13px;">
                        {move || t("扫描范围：全部全局 Harness 指令文件 + 自定义项目工作区", "Scan Scope: Global Harness Files + Project Workspaces")}
                    </strong>
                    <div class="chips">
                        <button
                            class=move || if scope_filter.get() == "all" { "chip selected" } else { "chip" }
                            on:click=move |_| set_scope_filter.set("all".into())
                        >{move || t("全部", "All")}</button>
                        <button
                            class=move || if scope_filter.get() == "global" { "chip selected" } else { "chip" }
                            on:click=move |_| set_scope_filter.set("global".into())
                        >{move || t("全局 Harness", "Global")}</button>
                        <button
                            class=move || if scope_filter.get() == "project" { "chip selected" } else { "chip" }
                            on:click=move |_| set_scope_filter.set("project".into())
                        >{move || t("项目级", "Projects")}</button>
                    </div>
                </div>

                <div class="row-start" style="margin-bottom:8px;">
                    <input
                        type="text"
                        style="flex:1; min-width:260px;"
                        placeholder=move || t(
                            "添加项目工作区根目录（如 ~/Desktop/workspace）自动发现 AGENTS.md / CLAUDE.md...",
                            "Add a workspace folder (e.g. ~/Projects) to discover AGENTS.md / CLAUDE.md..."
                        )
                        prop:value=move || new_root.get()
                        on:input=move |ev| set_new_root.set(event_target_value(&ev))
                    />
                    <button class="btn sm" on:click=move |_| {
                        let r = new_root.get().trim().to_string();
                        if r.is_empty() { return; }
                        let mut next = workspace_roots.get();
                        if !next.contains(&r) {
                            next.push(r);
                        }
                        let msg = t("工作区目录已保存并重新扫描", "Workspace root saved & rescanned").to_string();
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
                    }>{move || t("+ 添加并扫描", "+ Add Workspace")}</button>
                </div>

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
            </div>

            // Master / Detail Visual Workbench
            <div class="workbench-grid">
                // Left Radar List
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
                                    <div class="row" style="margin-bottom:3px;">
                                        <strong>{f.kind.clone()}</strong>
                                        <span class=if !exists { "pill" } else if has_managed { "pill ok" } else { "pill accent" }>
                                            {move || if !exists {
                                                t("未创建", "Missing")
                                            } else if has_managed {
                                                t("PContext托管", "Managed")
                                            } else {
                                                t("手写文件", "User File")
                                            }}
                                        </span>
                                    </div>
                                    <div class="row-start" style="margin-bottom:3px;">
                                        <span class="pill">{move || if is_global { t("全局", "Global") } else { t("项目", "Project") }}</span>
                                        <span class="pill">{f.harness.clone()}</span>
                                        {f.project_name.clone().map(|p| view! { <span class="pill warn">{p}</span> })}
                                    </div>
                                    <div class="muted mono" style="font-size:11px; word-break:break-all;">
                                        {f.display_path.clone()}
                                        {if exists { format!(" · {} lines · ~{} tok", f.line_count, f.estimated_tokens) } else { String::new() }}
                                    </div>
                                </button>
                            }
                        }
                    />
                </div>

                // Right Split-Section Editor
                <div class="editor-pane">
                    <Show when=move || inspected.get().is_none()>
                        <div class="card">
                            <h3>{move || t("从左侧选择任意 AGENTS.md / CLAUDE.md / GEMINI.md", "Select any Agent Instruction File on the left")}</h3>
                            <p class="muted">
                                {move || t(
                                    "支持自动区分「你手写的指令区」与「PContext 托管场景块」、保存前可视化 Diff、一键去重、一键反向吸收已有规则进 PContext，以及历史快照一键回滚。",
                                    "Edit hand-written rules safely without touching PContext's managed block, preview unified diffs before saving, auto-deduplicate, reverse-absorb rules into PContext, and roll back any edit in 1 click."
                                )}
                            </p>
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
                                    <div class="row" style="margin-bottom:10px;">
                                        <div>
                                            <strong class="mono">{file.display_path.clone()}</strong>
                                            " "
                                            <span class="pill">{format!("~{} tok", file.estimated_tokens)}</span>
                                            {if dup_count > 0 {
                                                Some(view! {
                                                    <span class="pill warn">
                                                        {move || if lang.get() == Lang::Zh {
                                                            format!("发现 {dup_count} 条与托管块重复规则")
                                                        } else {
                                                            format!("{dup_count} duplicate line(s) vs managed block")
                                                        }}
                                                    </span>
                                                })
                                            } else {
                                                None
                                            }}
                                        </div>
                                        <div class="row-start">
                                            {(!exists).then(|| {
                                                let p = fpath_tpl.clone();
                                                let kh = kind_hint.clone();
                                                let ph = proj_hint.clone();
                                                view! {
                                                    <button class="btn ok sm" on:click=move |_| {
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
                                                    }>{move || t("一键生成模板", "Generate Template")}</button>
                                                }
                                            })}

                                            <button class="btn secondary sm" on:click=move |_| {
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
                                            }>{move || t("预览 Diff", "Preview Diff")}</button>

                                            {(dup_count > 0).then(|| {
                                                let p = fpath_dedup.clone();
                                                view! {
                                                    <button class="btn secondary sm" on:click=move |_| {
                                                        let path = p.clone();
                                                        let txt = editor_text.get();
                                                        let msg = t("已自动清理重复规则，请确认 Diff 后保存", "Duplicates cleaned; review Diff below and save").to_string();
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
                                                    }>{move || t("一键去重整理", "Auto-Deduplicate")}</button>
                                                }
                                            })}

                                            <button class="btn sm" on:click=move |_| {
                                                let p = fpath_save.clone();
                                                let txt = editor_text.get();
                                                let ok_msg = t("已安全保存并自动创建历史备份（托管块已无损保留）", "Saved safely with automatic backup (managed block preserved)").to_string();
                                                let err_msg = t("保存失败，请检查文件权限", "Save failed; check file permissions").to_string();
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
                                            }>{move || t("安全保存（自动备份）", "Safe Save + Backup")}</button>
                                        </div>
                                    </div>

                                    // Zone 1: User-Written Content
                                    <div class="muted" style="margin-bottom:5px;">
                                        {move || t("分区 1 · 你的手写指令区（可自由编辑，保存时不会破坏下方 PContext 托管块）", "Zone 1 · Your Hand-Written Rules (PContext managed block is safely preserved)")}
                                    </div>
                                    <textarea
                                        class="code-editor"
                                        prop:value=move || editor_text.get()
                                        on:input=move |ev| set_editor_text.set(event_target_value(&ev))
                                    ></textarea>

                                    // Reverse Absorb Bar
                                    <div class="row" style="margin-top:10px; padding-top:10px; border-top:1px solid var(--border);">
                                        <div class="row-start">
                                            <span class="muted">{move || t("反向吸收进 PContext：", "Absorb into PContext:")}</span>
                                            <select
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
                                        <button class="btn ok sm" on:click=move |_| {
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
                                                        let msg = if is_zh {
                                                            format!("已从该文件反向吸收 {n} 条规则进收件箱（自动脱敏 {scrub} 处敏感信息）")
                                                        } else {
                                                            format!("Absorbed {n} candidate(s) into Inbox ({scrub} secret(s) scrubbed)")
                                                        };
                                                        set_toast.set(Some(msg));
                                                        on_hub_changed.run(());
                                                    }
                                                }
                                            });
                                        }>{move || t("一键吸入收件箱 → 全 Harness 复用", "Absorb to Inbox")}</button>
                                    </div>
                                </div>

                                // Unified Diff Preview Card
                                <Show when=move || diff_preview.get().is_some()>
                                    {move || diff_preview.get().map(|d| view! {
                                        <div class="card">
                                            <div class="row" style="margin-bottom:8px;">
                                                <div class="row-start">
                                                    <strong>{move || t("改动 Diff 预览", "Unified Diff Preview")}</strong>
                                                    <span class="pill ok">{format!("+{}", d.added)}</span>
                                                    <span class="pill danger">{format!("-{}", d.removed)}</span>
                                                    {(!d.changed).then(|| view! { <span class="pill">{move || t("无变更", "No changes")}</span> })}
                                                </div>
                                                <button class="btn secondary sm" on:click=move |_| set_diff_preview.set(None)>"×"</button>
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

                                // Zone 2: PContext Managed Block Preview
                                {managed_opt.map(|block| view! {
                                    <div class="card">
                                        <div class="row" style="margin-bottom:8px;">
                                            <strong style="font-size:13.5px;">
                                                {move || t("分区 2 · PContext 场景托管块（由挂载策略自动生成）", "Zone 2 · PContext Managed Block (auto-compiled)")}
                                            </strong>
                                            <span class="pill ok">{format!("scenes: {}", managed_scenes.join(", "))}</span>
                                        </div>
                                        <div class="code-block">{block}</div>
                                    </div>
                                })}

                                // Zone 3: Backup Time Machine
                                <div class="card">
                                    <h3>{move || t("时光机历史快照（改坏一键回滚）", "Backup Time Machine (1-Click Restore)")}</h3>
                                    {if backups.is_empty() {
                                        view! { <div class="muted">{move || t("首次保存该文件后，系统会自动在此保留历史快照。", "Backups appear here automatically before every edit.")}</div> }.into_any()
                                    } else {
                                        view! {
                                            <div>
                                                {backups.into_iter().map(|b| {
                                                    let p = fpath_rest.clone();
                                                    let bname = b.filename.clone();
                                                    view! {
                                                        <div class="list-item row">
                                                            <div class="mono">
                                                                {b.filename.clone()}
                                                                " "<span class="muted">{format!("({} B)", b.size_bytes)}</span>
                                                            </div>
                                                            <button class="btn secondary sm" on:click=move |_| {
                                                                let path = p.clone();
                                                                let bn = bname.clone();
                                                                let ok_msg = t("已恢复到所选历史快照", "Restored selected backup snapshot").to_string();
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
                                                                                set_toast.set(Some(ok_msg));
                                                                                load_files();
                                                                            }
                                                                        }
                                                                    }
                                                                });
                                                            }>{move || t("恢复此版本", "Restore")}</button>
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
