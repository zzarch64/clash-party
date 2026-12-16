#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod host;
mod paths;

use std::sync::Mutex;

use tauri::Manager;
use tauri_plugin_global_shortcut::ShortcutState;

use crate::host::{install_shell, NodeChild};

fn main() {
    let packaged = !cfg!(debug_assertions);
    let exe = std::env::current_exe().expect("current executable");
    let data_dir = paths::data_dir(&exe, packaged);
    let _ = std::fs::create_dir_all(&data_dir);
    let argv: Vec<String> = std::env::args().collect();
    if host::forward_instance(&data_dir, &argv) {
        return;
    }

    let data_dir_for_setup = data_dir.clone();
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state != ShortcutState::Pressed {
                        return;
                    }
                    let Some(state) = app.try_state::<host::ShellState>() else {
                        return;
                    };
                    let original = state
                        .shortcuts
                        .lock()
                        .ok()
                        .and_then(|shortcuts| {
                            shortcuts
                                .iter()
                                .find(|(known, _)| known == shortcut)
                                .map(|(_, original)| original.clone())
                        });
                    if let Some(original) = original {
                        host::emit_shortcut(&original);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            install_shell(app.handle());
            let port = host::serve(app.handle().clone(), data_dir_for_setup.clone())
                .expect("Noah's Ark control port");
            let child = host::spawn_node(port, host::current_token()).expect("Noah's Ark core");
            app.manage(NodeChild {
                child: Mutex::new(Some(child)),
                relaunch: Mutex::new(false),
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Noah's Ark failed to start")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { api, .. } => {
                let relaunch = app
                    .try_state::<NodeChild>()
                    .and_then(|state| state.relaunch.lock().ok().map(|flag| *flag))
                    .unwrap_or(false);
                if relaunch {
                    api.prevent_exit();
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn();
                    }
                    app.exit(0);
                }
            }
            tauri::RunEvent::Exit => {
                if let Some(state) = app.try_state::<NodeChild>() {
                    if let Ok(mut child) = state.child.lock() {
                        if let Some(mut process) = child.take() {
                            let _ = process.kill();
                        }
                    }
                }
            }
            _ => {}
        });
}
