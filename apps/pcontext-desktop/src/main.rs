#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::process::Command;

use pcontext_core::PContextStore;
use pcontext_daemon::{build_router, AppState, DaemonEvent};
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
    let web_url = format!("http://{addr}");

    let home_dir = dirs::home_dir().unwrap_or_else(|| store.root().to_path_buf());
    let state = AppState::new(store, home_dir, "pcontext".to_string());
    let mut events_rx = state.events_tx.subscribe();

    tauri::Builder::default()
        .setup(move |app| {
            // 1. Start embedded loopback daemon unless another pcontext daemon already owns the port
            let daemon_state = state.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(listener) = TcpListener::bind(addr).await {
                    let router = build_router(daemon_state);
                    let _ = axum::serve(listener, router).await;
                }
            });

            // 2. Pop window to front immediately whenever an AI harness requests JIT Vault Approval
            let app_handle_ev = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(ev) = events_rx.recv().await {
                    if matches!(ev, DaemonEvent::ApprovalRequested { .. }) {
                        if let Some(win) = app_handle_ev.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                }
            });

            // 3. Magpie-style Menu Bar / System Tray controls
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

            let web_url_menu = web_url.clone();
            TrayIconBuilder::new()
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
                    "open-web" => {
                        open_in_browser(&web_url_menu);
                    }
                    "quit" => {
                        app.exit(0);
                    }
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

            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep daemon alive in the Menu Bar when the window is closed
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
