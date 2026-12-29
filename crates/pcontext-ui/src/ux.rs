use crate::i18n::Lang;
use gloo_net::http::{Request, Response};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

pub fn operation_row(row: crate::api::OperationDto, lang: Lang) -> impl IntoView {
    let action = match row.action.as_str() {
        "project" => lang.t("同步工具", "Sync tool"),
        "inspect" => lang.t("查看指令", "View instructions"),
        "adopt" => lang.t("复制技能", "Import skills"),
        "takeover" => lang.t("接管技能", "Link skills"),
        "absorb" => lang.t("吸收规则", "Import rules"),
        "distill" => lang.t("会话提炼", "Distill sessions"),
        "queue" => lang.t("预览加入收件箱", "Queue preview suggestions"),
        "approve" => lang.t("批准候选", "Approve"),
        "dismiss" => lang.t("忽略候选", "Dismiss"),
        _ => lang.t("其他", "Other"),
    };
    let (state, class) = match row.outcome.as_str() {
        "ok" => (lang.t("完成", "Done"), "pill ok"),
        "partial" => (lang.t("部分完成", "Partial"), "pill warn"),
        _ => (lang.t("失败", "Failed"), "pill danger"),
    };
    let counts = row
        .counts
        .iter()
        .map(|(key, value)| {
            let label = match key.as_str() {
                "added" => "新增",
                "sessions" => "会话",
                "imported" => "导入",
                "skipped" => "跳过",
                "linked" => "链接",
                "reused" => "沿用",
                "conflicts" => "冲突",
                "duplicates" => "重复",
                "failed" => "失败",
                "filtered" => "过滤",
                "rejected" => "未通过",
                "existing" => "手写已有",
                "inline" => "写入",
                "deferred" => "按需",
                "readonly" => "只读",
                _ => key,
            };
            format!("{} {value}", lang.t(label, key))
        })
        .collect::<Vec<_>>()
        .join(" · ");
    view! {<div style="padding:8px 0;border-bottom:1px solid var(--border-subtle)">
        <div class="row-start"><strong>{action}</strong><span class=class>{state}</span>
            <span class="subtle">{format!("{} · {} ms",row.at,row.elapsed_ms)}</span></div>
        <div class="subtle">{counts}</div>
    </div>}
}

pub fn preference(key: &str) -> Option<String> {
    window().local_storage().ok()??.get_item(key).ok()?
}

pub fn save_preference(key: &str, value: &str) {
    if let Ok(Some(storage)) = window().local_storage() {
        let _ = storage.set_item(key, value);
    }
}

pub fn focus(id: &str) {
    if let Some(el) = document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<HtmlElement>().ok())
    {
        let _ = el.focus();
    }
}

/// Single keyboard handler for all presentation layers, including nested native inputs.
pub fn keyboard(search: impl Fn() + 'static) {
    let _listener = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.is_composing() || ev.default_prevented() {
            return;
        }
        let doc = document();
        let modal = doc
            .query_selector_all(".modal-backdrop")
            .ok()
            .and_then(|list| list.item(list.length().checked_sub(1)?))
            .and_then(|el| el.dyn_into::<HtmlElement>().ok());
        if ev.key() == "Escape" {
            if let Some(m) = modal {
                ev.prevent_default();
                m.click();
            } else if let Ok(Some(close)) = doc.query_selector("[data-dismiss]") {
                if let Some(button) = close.dyn_ref::<HtmlElement>() {
                    button.click();
                }
            }
        } else if ev.key() == "Tab" && modal.is_some() {
            if let Ok(list)=modal.unwrap().query_selector_all("button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),a[href]"){
                if list.length()==0{return;}
                let pos=(0..list.length()).find(|i|list.item(*i).is_some_and(|n|n.is_same_node(doc.active_element().as_ref().map(AsRef::as_ref))));
                let dest=match pos {
                    None=>Some(0),
                    Some(0) if ev.shift_key()=>Some(list.length()-1),
                    Some(n) if !ev.shift_key() && n+1==list.length()=>Some(0),
                    _=>None,
                };
                if let Some(node)=dest.and_then(|n|list.item(n)).and_then(|n|n.dyn_into::<HtmlElement>().ok()) {ev.prevent_default();let _=node.focus();}
            }
        } else if ev.key() == "Enter" {
            let Some(target) = ev.target().and_then(|x| x.dyn_into::<HtmlElement>().ok()) else {
                return;
            };
            if let Some(id) = target.get_attribute("data-enter") {
                if let Some(el) = doc
                    .get_element_by_id(&id)
                    .and_then(|e| e.dyn_into::<HtmlElement>().ok())
                {
                    ev.prevent_default();
                    el.click();
                }
            }
        } else if (ev.meta_key() || ev.ctrl_key())
            && ev.key().eq_ignore_ascii_case("k")
            && modal.is_none()
        {
            ev.prevent_default();
            search();
        }
    });
}

/// CLI diagnostics include both languages. Keep the client name, code and
/// action, and leave other error strings (especially URLs) as delivered.
pub fn model_problem(message: &str, lang: Lang) -> String {
    let raw = message
        .strip_prefix("distillation error: ")
        .unwrap_or(message);
    if let Some((left, right)) = raw.split_once(" / ") {
        let chinese = |s: &str| s.chars().any(|c| ('一'..='龥').contains(&c));
        if chinese(left) && !chinese(right) {
            if lang == Lang::Zh {
                return left.to_owned();
            }
            if let Some((tool, _)) = left.split_once(" · ").filter(|(s, _)| s.is_ascii()) {
                return format!("{tool} · {right}");
            }
            return right.to_owned();
        }
        if !chinese(left) && chinese(right) {
            return lang.t(right, left).to_owned();
        }
    }
    raw.to_owned()
}

pub async fn read_response(result: Result<Response, gloo_net::Error>) -> Result<Value, String> {
    let response =
        result.map_err(|_| "无法连接本地服务 · Local service unavailable".to_string())?;
    let status = response.status();
    let text = response.text().await.map_err(|e| e.to_string())?;
    let value = serde_json::from_str::<Value>(&text).unwrap_or_default();
    if !response.ok() {
        let msg = value["error"]
            .as_str()
            .unwrap_or(&text)
            .chars()
            .take(300)
            .collect::<String>();
        return Err(if msg.is_empty() {
            format!("HTTP {status}")
        } else {
            msg
        });
    }
    Ok(value)
}

pub async fn post(path: &str, body: Value) -> Result<Value, String> {
    read_response(
        Request::post(path)
            .json(&body)
            .map_err(|e| e.to_string())?
            .send()
            .await,
    )
    .await
}

#[component]
pub fn ReadMore(text: String, lang: ReadSignal<Lang>) -> impl IntoView {
    let (open, set_open) = signal(false);
    let t = move |zh: &'static str, en: &'static str| lang.get().t(zh, en);
    if text.chars().count() <= 38 && text.lines().count() <= 1 {
        return view! {<div class="muted plain-text">{text}</div>}.into_any();
    }
    view!{<button type="button" class="expand-text" aria-expanded=move ||open.get().to_string()
        on:click=move |_|set_open.update(|v|*v = !*v)>
        <span class=move||if open.get(){"muted plain-text"}else{"muted clamp-2"}>{text}</span>
        <span class="text-toggle">{move||if open.get(){t("收起","Show less")}else{t("展开全文","Read more")}}</span>
    </button>}.into_any()
}

pub fn priority(value: &str, lang: Lang) -> &'static str {
    match value {
        "critical" => lang.t("最高", "Critical"),
        "high" => lang.t("高", "High"),
        "low" => lang.t("低", "Low"),
        _ => lang.t("普通", "Normal"),
    }
}
