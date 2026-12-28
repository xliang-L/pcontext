#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pcontext_core::{endpoint::Endpoint, PContextStore};
use pcontext_daemon::{
    launch::{launch_url, LocalDaemon},
    AppState, DaemonEvent,
};
use std::net::SocketAddr;
use std::process::Command;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

type AppResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() -> AppResult<()> {
    // The .app is its own absolute-path MCP executable, independent of a GUI client's PATH.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [home, path, cmd, flag, binding] = args.as_slice() {
        if home == "--home" && cmd == "hook" && flag == "--binding" {
            pcontext_core::hooks::run(
                &PContextStore::new(path.into()),
                binding.to_str().unwrap_or_default(),
            );
            return Ok(());
        }
        if home == "--home" && cmd == "mcp" && flag == "--binding" {
            let store = PContextStore::new(path.into());
            let mut mcp =
                pcontext_mcp::McpServer::new(store, binding.to_str().ok_or("Invalid binding")?)?;
            mcp.run_io(std::io::stdin().lock(), std::io::stdout().lock())?;
            return Ok(());
        }
    }

    let store = PContextStore::open_default()?;
    if !store.is_initialized() {
        store.init()?;
    }
    let cfg = store.load_config()?;
    let (events_tx, mut events_rx) = tokio::sync::broadcast::channel(128);
    let daemon = if Endpoint::active(&store)?.is_none() {
        let addr = SocketAddr::new(cfg.daemon_host.parse()?, cfg.daemon_port);
        let dir = dirs::home_dir().ok_or("Cannot locate user home")?;
        let bin = std::env::current_exe()?.to_string_lossy().into_owned();
        let state = AppState::new(store.clone(), dir, bin);
        events_rx = state.events_tx.subscribe();
        Some(LocalDaemon::bind_preferred(state, addr)?)
    } else {
        None
    };
    let auth_url = launch_url(&store)?;

    tauri::Builder::default()
        .setup(move |app| {
            if let Some(daemon)=daemon {
                tauri::async_runtime::spawn(async move {
                    if let Err(e)=daemon.serve().await {eprintln!("PContext service ended: {e}");}
                });
            }else{
                let external=store.clone();
                tauri::async_runtime::spawn(async move {
                    while Endpoint::active(&external).ok().flatten().is_some() {
                        let _=forward_events(&external,&events_tx).await;
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    }
                });
            }
            let mut config=app.config().app.windows[0].clone();
            config.url=WebviewUrl::External(auth_url.parse()?);
            WebviewWindowBuilder::from_config(app,&config)?.build()?;

            // Menu bar and system tray controls
            let show_item =
                MenuItem::with_id(app, "show", "Open PContext Dashboard", true, None::<&str>)?;
            let web_item = MenuItem::with_id(
                app,
                "open-web",
                "Open Web UI in Browser",
                true,
                None::<&str>,
            )?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit PContext", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &web_item, &quit_item])?;

            let menu_store=store.clone();
            let mut tray_builder=TrayIconBuilder::new();
            if let Some(icon)=app.default_window_icon(){tray_builder=tray_builder.icon(icon.clone());}
            let tray = tray_builder
                .show_menu_on_left_click(false)
                .menu(&menu)
                .tooltip("PContext — Personal Context Hub")
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "open-web" => match launch_url(&menu_store) {
                        Ok(url)=>open_in_browser(&url),
                        Err(_)=>send_os_notification("PContext","Local service stopped. Restart PContext."),
                    },
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(win) = tray.app_handle().get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                })
                .build(app)?;

            // React to JIT requests, vault unlocks and pending reviews.
            let app_handle_ev = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let ev=match events_rx.recv().await {
                        Ok(ev)=>ev,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,
                        Err(_)=>break,
                    };
                    match ev {
                        DaemonEvent::ApprovalRequested { approval } => {
                            send_os_notification(
                                "PContext · JIT Vault Approval",
                                &format!(
                                    "{} ({}) requests {}: {}",
                                    approval.harness,
                                    approval.scene,
                                    approval.item_label,
                                    approval.reason
                                ),
                            );
                            if let Some(win) = app_handle_ev.get_webview_window("main") {
                                let _ = win.unminimize();
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                        }
                        DaemonEvent::VaultUnlockRequired {
                            harness,
                            item_id,
                            reason,
                        } => {
                            send_os_notification(
                                "PContext · Vault Unlock Required",
                                &format!("{harness} is waiting to access '{item_id}' ({reason}). Unlock L0 Vault in PContext."),
                            );
                            if let Some(win) = app_handle_ev.get_webview_window("main") {
                                let _ = win.unminimize();
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                        }
                        DaemonEvent::InboxUpdated { pending_count } => {
                            let tip = if pending_count > 0 {
                                format!("PContext · {pending_count} pending inbox item(s)")
                            } else {
                                "PContext — Personal Context Hub".to_string()
                            };
                            let _ = tray.set_tooltip(Some(&tip));
                        }
                        _ => {}
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())?
        .run(|_handle,_event| {
            #[cfg(target_os="macos")]
            if let tauri::RunEvent::Reopen{..}=_event {
                if let Some(win)=_handle.get_webview_window("main"){
                    let _=win.unminimize();
                    let _=win.show();
                    let _=win.set_focus();
                }
            }
        });
    Ok(())
}

/// When attached to a CLI daemon, relay its real SSE stream to the tray as well as the webview.
async fn forward_events(
    store: &PContextStore,
    tx: &tokio::sync::broadcast::Sender<DaemonEvent>,
) -> AppResult<()> {
    let Some(info) = Endpoint::active(store)? else {
        return Ok(());
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let resp = client.get(launch_url(store)?).send().await?;
    let cookie = resp
        .headers()
        .get("set-cookie")
        .ok_or("session unavailable")?
        .to_str()?
        .split(';')
        .next()
        .ok_or("bad session")?;
    let mut stream = client
        .get(format!("{}/api/events", info.base()))
        .header("Cookie", cookie)
        .send()
        .await?
        .error_for_status()?;
    let mut buf = Vec::new();
    while let Some(chunk) = stream.chunk().await? {
        buf.extend_from_slice(&chunk);
        while let Some(end) = buf.iter().position(|&c| c == b'\n') {
            let line: Vec<_> = buf.drain(..=end).collect();
            if let Some(data) = line.strip_prefix(b"data:") {
                if let Ok(event) = serde_json::from_slice(data) {
                    let _ = tx.send(event);
                }
            }
        }
        if buf.len() > 1024 * 1024 {
            return Err("event too long".into());
        }
    }
    Ok(())
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", url]).spawn();
}

fn send_os_notification(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let script = "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
        let _ = Command::new("osascript")
            .args(["-e", script, "--", title, body])
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send").args([title, body]).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (title, body);
    }
}
