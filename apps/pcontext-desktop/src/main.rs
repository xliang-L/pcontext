#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::process::Command;

use pcontext_core::PContextStore;
use pcontext_daemon::{
    build_router, spawn_auto_sync_loop, spawn_vault_autolock_loop, AppState, DaemonEvent,
};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};
use tokio::net::TcpListener;

fn main() {
    let store = PContextStore::open_default().expect("resolve ~/.pcontext");
    let _ = store.init();
    let cfg = store.load_config().unwrap_or_default();
    let addr: SocketAddr = format!("{}:{}", cfg.daemon_host, cfg.daemon_port)
        .parse()
        .unwrap_or_else(|_| ([127, 0, 0, 1], 4720).into());

    let home_dir = dirs::home_dir().unwrap_or_else(|| store.root().to_path_buf());
    let state = AppState::new(store, home_dir, "pcontext".to_string());
    state.set_listen_port(addr.port());
    let auth_url = format!("http://{addr}/auth?token={}", state.admin_token());
    let mut events_rx = state.events_tx.subscribe();

    // Pre-bind loopback port BEFORE opening WebView so http://127.0.0.1:4720 is guaranteed ready.
    let prebound = StdTcpListener::bind(addr).ok();
    if let Some(ref listener) = prebound {
        let _ = listener.set_nonblocking(true);
    }

    let auth_url_setup = auth_url.clone();
    tauri::Builder::default()
        .setup(move |app| {
            // 1. Serve embedded Axum daemon + background auto-sync & vault auto-lock loops
            if let Some(std_listener) = prebound {
                let daemon_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    spawn_auto_sync_loop(daemon_state.clone());
                    spawn_vault_autolock_loop(daemon_state.clone());
                    if let Ok(listener) = TcpListener::from_std(std_listener) {
                        let router = build_router(daemon_state);
                        let _ = axum::serve(listener, router).await;
                    }
                });

                // Seamlessly authenticate the embedded WebView using the in-RAM session token
                if let Some(win) = app.get_webview_window("main") {
                    if let Ok(parsed) = auth_url_setup.parse() {
                        let _ = win.navigate(parsed);
                    }
                }
            }

            // 2. Magpie-style Menu Bar / System Tray controls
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

            let web_url_menu = auth_url.clone();
            let tray = TrayIconBuilder::new()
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
                    "open-web" => open_in_browser(&web_url_menu),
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

            // 3. React to live events: JIT Approval, Vault Unlock Required & Menu Bar Inbox badge
            let app_handle_ev = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(ev) = events_rx.recv().await {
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
        .run(tauri::generate_context!())
        .expect("error while running PContext Desktop");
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
        let clean_title = title.replace('"', "'");
        let clean_body = body.replace('"', "'");
        let script = format!(
            "display notification \"{clean_body}\" with title \"{clean_title}\" sound name \"Submarine\""
        );
        let _ = Command::new("osascript").args(["-e", &script]).spawn();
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
