#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod commands;
mod js_override;
mod paths;
mod proxy;
mod runtime;
mod store;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, WindowEvent};

use crate::commands::Core;

fn main() {
    let packaged = !cfg!(debug_assertions);
    let exe = std::env::current_exe().expect("current executable");
    let data_dir = paths::data_dir(&exe, packaged);
    let _ = std::fs::create_dir_all(&data_dir);
    if forward_instance(&data_dir) {
        return;
    }

    let secret = format!(
        "{:x}{:x}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_nanos()).unwrap_or(0)
    );
    let core = Core {
        data: data_dir.clone(),
        exe: exe.clone(),
        secret,
        port: 9090,
        child: Mutex::new(None),
        streams: std::sync::atomic::AtomicBool::new(false),
    };

    tauri::Builder::default()
        .manage(core)
        .invoke_handler(tauri::generate_handler![ipc])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            let show = MenuItem::with_id(app, "show", "Show Noah's Ark", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("noahs-ark").menu(&menu).tooltip("Noah's Ark").on_menu_event(|app, event| {
                match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                }
            });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            let port = listen_for_second_instance(app.handle().clone(), &data_dir)?;
            let _ = port;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let core = handle.state::<Core>();
                if let Err(error) = core.restart(&handle).await {
                    eprintln!("Noah's Ark core did not start: {error}");
                }
                let config = store::read_json_yaml(&core.layout().app_config(), store::default_app_config());
                if config.pointer("/sysProxy/enable").and_then(|value| value.as_bool()).unwrap_or(false) {
                    let _ = commands::dispatch(&handle, "triggerSysProxy", &[Value::Bool(true)]).await;
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Noah's Ark failed to start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(core) = app.try_state::<Core>() {
                    let _ = proxy::set_system_proxy(false, "127.0.0.1", 0, &[]);
                    core.stop_child();
                }
            }
        });
}

#[tauri::command]
async fn ipc(app: tauri::AppHandle, channel: String, args: Option<Vec<Value>>) -> Result<Value, String> {
    commands::dispatch(&app, &channel, &args.unwrap_or_default()).await
}

fn forward_instance(data_dir: &std::path::Path) -> bool {
    let path = data_dir.join("instance.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let Some(port) = value.get("port").and_then(|port| port.as_u64()) else {
        return false;
    };
    let Ok(address) = format!("127.0.0.1:{port}").parse() else {
        return false;
    };
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(300)) else {
        return false;
    };
    let _ = stream.write_all(b"show\n");
    true
}

fn listen_for_second_instance(app: tauri::AppHandle, data_dir: &std::path::Path) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::fs::write(data_dir.join("instance.json"), format!(r#"{{"port":{port}}}"#))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut buffer = [0u8; 8];
            let mut stream = stream;
            let _ = stream.read(&mut buffer);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    });
    Ok(port)
}
