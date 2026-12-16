use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use base64::Engine;
use serde_json::{json, Value};
use tauri::menu::{ContextMenu, Menu, MenuItemKind};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::broadcast;

use crate::paths;

pub struct ShellState {
    windows: Mutex<HashMap<String, WebviewWindow>>,
    urls: Mutex<HashMap<String, String>>,
    tray: Mutex<Option<TrayIcon>>,
    pub shortcuts: Mutex<Vec<(Shortcut, String)>>,
}

static EVENTS: OnceLock<broadcast::Sender<String>> = OnceLock::new();
static TOKEN: OnceLock<String> = OnceLock::new();

fn events() -> &'static broadcast::Sender<String> {
    EVENTS.get_or_init(|| broadcast::channel(256).0)
}

fn emit(event: &str, data: Value) {
    let _ = events().send(json!({ "event": event, "data": data }).to_string());
}

fn token() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = file.read_exact(&mut bytes);
    } else {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn forward_instance(data_dir: &std::path::Path, argv: &[String]) -> bool {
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
    let token = value.get("token").and_then(|token| token.as_str()).unwrap_or("");
    let address = format!("127.0.0.1:{port}");
    let Ok(address) = address.parse() else {
        return false;
    };
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &address,
        std::time::Duration::from_millis(400),
    ) else {
        return false;
    };
    stream
        .set_read_timeout(Some(std::time::Duration::from_millis(800)))
        .ok();
    use std::io::{Read, Write};
    let message = json!({
        "id": 1,
        "cmd": "second-instance",
        "token": token,
        "args": { "argv": argv }
    })
    .to_string();
    if stream.write_all(format!("{message}\n").as_bytes()).is_err() {
        return false;
    }
    let mut buffer = [0u8; 1024];
    let _ = stream.read(&mut buffer);
    true
}

pub struct NodeChild {
    pub child: Mutex<Option<std::process::Child>>,
    pub relaunch: Mutex<bool>,
}

pub fn spawn_node(port: u16, token: &str) -> std::io::Result<std::process::Child> {
    let packaged = !cfg!(debug_assertions);
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().unwrap_or_else(|| std::path::Path::new(".")).to_path_buf();
    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let script = if packaged {
        exe_dir.join("core").join("index.cjs")
    } else {
        repo.join("out").join("host").join("index.cjs")
    };
    let cwd = if packaged { exe_dir.clone() } else { repo.clone() };
    let resources = if packaged {
        exe_dir.join("resources")
    } else {
        repo.join("extra")
    };
    let mut command = std::process::Command::new(paths::node_binary(&exe_dir));
    command
        .arg(&script)
        .current_dir(cwd)
        .env("NOAHS_ARK_CONTROL_PORT", port.to_string())
        .env("NOAHS_ARK_TOKEN", token)
        .env("NOAHS_ARK_EXE", &exe)
        .env("NOAHS_ARK_PACKAGED", if packaged { "1" } else { "0" })
        .env("NOAHS_ARK_DEV", if packaged { "0" } else { "1" })
        .env("NOAHS_ARK_VERSION", env!("CARGO_PKG_VERSION"))
        .env("NOAHS_ARK_RESOURCES", resources)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    for arg in std::env::args().skip(1) {
        command.arg(arg);
    }
    command.spawn()
}

pub fn serve(app: AppHandle, data_dir: std::path::PathBuf) -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let generated = token();
    let _ = TOKEN.set(generated.clone());
    let _ = events();
    std::fs::create_dir_all(&data_dir)?;
    std::fs::write(
        data_dir.join("instance.json"),
        json!({ "port": port, "token": generated }).to_string(),
    )?;
    let std_listener = listener;
    let app_for_loop = app.clone();
    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(std_listener) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("Noah's Ark control socket failed: {error}");
                return;
            }
        };
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let app = app_for_loop.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(error) = connection(app, stream).await {
                    eprintln!("Noah's Ark shell connection closed: {error}");
                }
            });
        }
    });
    Ok(port)
}

async fn connection(app: AppHandle, stream: tokio::net::TcpStream) -> std::io::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut incoming = events().subscribe();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                let response = handle_line(&app, &line).await;
                writer.write_all(response.as_bytes()).await?;
                writer.write_all(b"\n").await?;
            }
            event = incoming.recv() => {
                match event {
                    Ok(event) => {
                        writer.write_all(event.as_bytes()).await?;
                        writer.write_all(b"\n").await?;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    Ok(())
}

async fn handle_line(app: &AppHandle, line: &str) -> String {
    let request: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => return json!({ "id": 0, "ok": false, "error": error.to_string() }).to_string(),
    };
    let id = request.get("id").and_then(|id| id.as_u64()).unwrap_or(0);
    let cmd = request.get("cmd").and_then(|cmd| cmd.as_str()).unwrap_or("");
    let supplied = request.get("token").and_then(|token| token.as_str()).unwrap_or("");
    if supplied != TOKEN.get().map(String::as_str).unwrap_or("") {
        return json!({ "id": id, "ok": false, "error": "unauthorized" }).to_string();
    }
    let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
    let result = dispatch(app, cmd, &args).await;
    match result {
        Ok(result) => json!({ "id": id, "ok": true, "result": result }).to_string(),
        Err(error) => json!({ "id": id, "ok": false, "error": error }).to_string(),
    }
}

async fn dispatch(app: &AppHandle, cmd: &str, args: &Value) -> Result<Value, String> {
    match cmd {
        "window.create" => create_window(app, args).await,
        "window.navigate" => navigate(app, args).await,
        "window.reload" => reload(app, args).await,
        "window.show" => with_window(app, args, |window| window.show()),
        "window.hide" => with_window(app, args, |window| window.hide()),
        "window.focus" => with_window(app, args, |window| window.set_focus()),
        "window.maximize" => with_window(app, args, |window| window.maximize()),
        "window.unmaximize" => with_window(app, args, |window| window.unmaximize()),
        "window.destroy" => destroy_window(app, args),
        "window.setAlwaysOnTop" => with_window(app, args, |window| {
            window.set_always_on_top(args.get("flag").and_then(|flag| flag.as_bool()).unwrap_or(false))
        }),
        "window.setOverlay" => Ok(Value::Null),
        "window.isAlwaysOnTop" => {
            let window = window(app, args)?;
            Ok(json!(window.is_always_on_top().unwrap_or(false)))
        }
        "screen.displays" => displays(app),
        "dialog.message" => Ok(message_dialog(args)),
        "dialog.open" => Ok(file_dialog(args, false)),
        "dialog.save" => Ok(file_dialog(args, true)),
        "shell.open" => {
            let target = args.get("target").and_then(|target| target.as_str()).unwrap_or("");
            open::that(target).map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "tray.update" => update_tray(app, args),
        "tray.tooltip" => {
            if let Some(state) = app.try_state::<ShellState>() {
                if let Some(tray) = state.tray.lock().unwrap().as_ref() {
                    let _ = tray.set_tooltip(args.get("tooltip").and_then(|tooltip| tooltip.as_str()));
                }
            }
            Ok(Value::Null)
        }
        "tray.destroy" => {
            if let Some(state) = app.try_state::<ShellState>() {
                state.tray.lock().unwrap().take();
            }
            Ok(Value::Null)
        }
        "menu.popup" => popup_menu(app, args),
        "notification.show" => {
            let title = args.get("title").and_then(|title| title.as_str()).unwrap_or("Noah's Ark");
            let body = args.get("body").and_then(|body| body.as_str()).unwrap_or("");
            let _ = notify_rust::Notification::new().summary(title).body(body).show();
            Ok(Value::Null)
        }
        "shortcut.register" => register_shortcut(app, args),
        "shortcut.unregister" => unregister_shortcut(app, args),
        "theme.set" => {
            let theme = match args.get("theme").and_then(|theme| theme.as_str()).unwrap_or("system") {
                "light" => tauri::Theme::Light,
                "dark" => tauri::Theme::Dark,
                _ => return Ok(Value::Null),
            };
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_theme(Some(theme));
            }
            Ok(Value::Null)
        }
        "second-instance" => {
            emit("second-instance", json!({ "argv": args.get("argv").cloned().unwrap_or(json!([])) }));
            Ok(Value::Null)
        }
        "app.relaunch" => {
            if let Some(state) = app.try_state::<NodeChild>() {
                *state.relaunch.lock().unwrap() = true;
            }
            Ok(Value::Null)
        }
        "app.exit" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                app.exit(0);
            });
            Ok(Value::Null)
        }
        other => Err(format!("Unknown command {other}")),
    }
}

fn shell_state(app: &AppHandle) -> Result<tauri::State<'_, ShellState>, String> {
    app.try_state::<ShellState>().ok_or_else(|| "Shell is not ready".to_string())
}

fn window(app: &AppHandle, args: &Value) -> Result<WebviewWindow, String> {
    let label = args.get("label").and_then(|label| label.as_str()).unwrap_or("main");
    shell_state(app)?
        .windows
        .lock()
        .unwrap()
        .get(label)
        .cloned()
        .ok_or_else(|| format!("Window {label} does not exist"))
}

fn with_window(
    app: &AppHandle,
    args: &Value,
    action: impl FnOnce(&WebviewWindow) -> tauri::Result<()>,
) -> Result<Value, String> {
    action(&window(app, args)?).map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

async fn create_window(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let label = args.get("label").and_then(|label| label.as_str()).unwrap_or("main").to_string();
    if app.get_webview_window(&label).is_some() {
        return Ok(json!({ "label": label }));
    }
    let width = args.get("width").and_then(|value| value.as_f64()).unwrap_or(800.0);
    let height = args.get("height").and_then(|value| value.as_f64()).unwrap_or(600.0);
    let frame = args.get("frame").and_then(|value| value.as_bool()).unwrap_or(true);
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External("about:blank".parse().unwrap()))
        .title("Noah's Ark")
        .inner_size(width, height)
        .visible(false)
        .resizable(args.get("resizable").and_then(|value| value.as_bool()).unwrap_or(true))
        .transparent(args.get("transparent").and_then(|value| value.as_bool()).unwrap_or(false))
        .always_on_top(args.get("alwaysOnTop").and_then(|value| value.as_bool()).unwrap_or(false))
        .skip_taskbar(args.get("skipTaskbar").and_then(|value| value.as_bool()).unwrap_or(false));
    if let (Some(x), Some(y)) = (
        args.get("x").and_then(|value| value.as_f64()),
        args.get("y").and_then(|value| value.as_f64()),
    ) {
        builder = builder.position(x, y);
    }
    #[cfg(target_os = "macos")]
    if !frame {
        builder = builder
            .decorations(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    #[cfg(not(target_os = "macos"))]
    if !frame {
        // Windows caption overlay is not available in this Tauri version.
        // Keep native decorations so the window can still be moved and closed
        // without an installer or an elevated helper.
        let _ = frame;
    }
    if label == "main" {
        builder = builder.min_inner_size(800.0, 600.0);
    }
    let window = builder.build().map_err(|error| error.to_string())?;
    watch_window(&window, &label);
    shell_state(app)?.windows.lock().unwrap().insert(label.clone(), window);
    Ok(json!({ "label": label }))
}

fn watch_window(window: &WebviewWindow, label: &str) {
    let watch = window.clone();
    let label = label.to_string();
    window.on_window_event(move |event| {
        match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                emit("window", json!({ "label": label, "name": "close" }));
            }
            WindowEvent::Resized(_) => emit_bounds(&watch, &label, "resize"),
            WindowEvent::Moved(_) => emit_bounds(&watch, &label, "move"),
            WindowEvent::Focused(true) => emit("window", json!({ "label": label, "name": "focus" })),
            _ => {}
        }
    });
}

fn emit_bounds(window: &WebviewWindow, label: &str, name: &str) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window.inner_size().unwrap_or(PhysicalSize::new(800, 600));
    let position = window.inner_position().unwrap_or(PhysicalPosition::new(0, 0));
    emit(
        "window",
        json!({
            "label": label,
            "name": name,
            "x": (position.x as f64 / scale).round() as i64,
            "y": (position.y as f64 / scale).round() as i64,
            "width": (size.width as f64 / scale).round() as i64,
            "height": (size.height as f64 / scale).round() as i64,
            "maximized": window.is_maximized().unwrap_or(false)
        }),
    );
}

async fn navigate(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let url = args.get("url").and_then(|url| url.as_str()).unwrap_or("about:blank");
    let parsed = url::Url::parse(url).map_err(|error| error.to_string())?;
    let window = window(app, args)?;
    window.navigate(parsed).map_err(|error| error.to_string())?;
    if let Some(label) = args.get("label").and_then(|label| label.as_str()) {
        shell_state(app)?.urls.lock().unwrap().insert(label.to_string(), url.to_string());
    }
    Ok(Value::Null)
}

async fn reload(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let label = args.get("label").and_then(|label| label.as_str()).unwrap_or("main");
    let url = shell_state(app)?.urls.lock().unwrap().get(label).cloned();
    if let Some(url) = url {
        let mut next = args.clone();
        next["url"] = json!(url);
        return Box::pin(navigate(app, &next)).await;
    }
    Ok(Value::Null)
}

fn destroy_window(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let label = args.get("label").and_then(|label| label.as_str()).unwrap_or("main");
    if let Some(window) = shell_state(app)?.windows.lock().unwrap().remove(label) {
        let _ = window.destroy();
    }
    Ok(Value::Null)
}

fn displays(app: &AppHandle) -> Result<Value, String> {
    let monitors = app.available_monitors().map_err(|error| error.to_string())?;
    let displays: Vec<Value> = monitors
        .into_iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let position = monitor.position();
            let size = monitor.size();
            let bounds = json!({
                "x": (position.x as f64 / scale).round() as i64,
                "y": (position.y as f64 / scale).round() as i64,
                "width": (size.width as f64 / scale).round() as i64,
                "height": (size.height as f64 / scale).round() as i64
            });
            json!({ "bounds": bounds, "workArea": bounds, "scaleFactor": scale })
        })
        .collect();
    if displays.is_empty() {
        return Ok(json!([{
            "bounds": { "x": 0, "y": 0, "width": 1920, "height": 1080 },
            "workArea": { "x": 0, "y": 0, "width": 1920, "height": 1080 },
            "scaleFactor": 1
        }]));
    }
    Ok(Value::Array(displays))
}

fn message_dialog(args: &Value) -> Value {
    let title = args.get("title").and_then(|title| title.as_str()).unwrap_or("Noah's Ark");
    let message = args.get("message").and_then(|message| message.as_str()).unwrap_or("");
    let detail = args.get("detail").and_then(|detail| detail.as_str()).unwrap_or("");
    let description = if detail.is_empty() {
        message.to_string()
    } else {
        format!("{message}\n\n{detail}")
    };
    let buttons = args
        .get("buttons")
        .and_then(|buttons| buttons.as_array())
        .map(|buttons| {
            buttons
                .iter()
                .filter_map(|button| button.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .filter(|buttons| !buttons.is_empty())
        .unwrap_or_else(|| vec!["OK".to_string()]);
    let level = match args.get("type").and_then(|kind| kind.as_str()).unwrap_or("info") {
        "error" => rfd::MessageLevel::Error,
        "warning" => rfd::MessageLevel::Warning,
        _ => rfd::MessageLevel::Info,
    };
    let mut dialog = rfd::MessageDialog::new()
        .set_title(title)
        .set_description(&description)
        .set_level(level);
    dialog = if buttons.len() == 1 {
        dialog.set_buttons(rfd::MessageButtons::Ok)
    } else {
        dialog.set_buttons(rfd::MessageButtons::OkCancelCustom(
            buttons[0].clone(),
            buttons[1].clone(),
        ))
    };
    let response = match dialog.show() {
        rfd::MessageDialogResult::Ok | rfd::MessageDialogResult::Yes => 0,
        rfd::MessageDialogResult::Cancel | rfd::MessageDialogResult::No => 1,
        rfd::MessageDialogResult::Custom(_) => 0,
    };
    json!({ "response": response, "checkboxChecked": false })
}

fn file_dialog(args: &Value, save: bool) -> Value {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = args.get("title").and_then(|title| title.as_str()) {
        dialog = dialog.set_title(title);
    }
    if let Some(filters) = args.get("filters").and_then(|filters| filters.as_array()) {
        for filter in filters {
            let name = filter.get("name").and_then(|name| name.as_str()).unwrap_or("Files");
            let extensions = filter
                .get("extensions")
                .and_then(|extensions| extensions.as_array())
                .map(|extensions| {
                    extensions
                        .iter()
                        .filter_map(|extension| extension.as_str())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if !extensions.is_empty() {
                dialog = dialog.add_filter(name, &extensions);
            }
        }
    }
    if let Some(default_path) = args.get("defaultPath").and_then(|path| path.as_str()) {
        let path = std::path::Path::new(default_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                dialog = dialog.set_directory(parent);
            }
        }
        if let Some(name) = path.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
    }
    let directory = args
        .get("properties")
        .and_then(|properties| properties.as_array())
        .map(|properties| properties.iter().any(|property| property.as_str() == Some("openDirectory")))
        .unwrap_or(false);
    let multiple = args
        .get("properties")
        .and_then(|properties| properties.as_array())
        .map(|properties| properties.iter().any(|property| property.as_str() == Some("multiSelections")))
        .unwrap_or(false);
    if save {
        return match dialog.save_file() {
            Some(path) => json!({ "canceled": false, "filePath": path.display().to_string() }),
            None => json!({ "canceled": true, "filePath": "" }),
        };
    }
    if directory {
        return match dialog.pick_folder() {
            Some(path) => json!({ "canceled": false, "filePaths": [path.display().to_string()] }),
            None => json!({ "canceled": true, "filePaths": [] }),
        };
    }
    if multiple {
        return match dialog.pick_files() {
            Some(paths) => json!({
                "canceled": paths.is_empty(),
                "filePaths": paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>()
            }),
            None => json!({ "canceled": true, "filePaths": [] }),
        };
    }
    match dialog.pick_file() {
        Some(path) => json!({ "canceled": false, "filePaths": [path.display().to_string()] }),
        None => json!({ "canceled": true, "filePaths": [] }),
    }
}

fn load_icon(args: &Value) -> Option<tauri::image::Image<'static>> {
    if let Some(encoded) = args.get("iconBase64").and_then(|icon| icon.as_str()) {
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) {
            let owned = bytes.into_boxed_slice();
            let leaked: &'static [u8] = Box::leak(owned);
            if let Ok(icon) = tauri::image::Image::from_bytes(leaked) {
                return Some(icon);
            }
        }
    }
    if let Some(path) = args.get("iconPath").and_then(|path| path.as_str()) {
        if let Ok(icon) = tauri::image::Image::from_path(path) {
            return Some(icon);
        }
    }
    None
}

fn build_menu(app: &AppHandle, items: &[Value]) -> Result<Menu<Wry>, String> {
    let mut built: Vec<MenuItemKind<Wry>> = Vec::new();
    for item in items {
        let id = item.get("id").and_then(|id| id.as_str()).unwrap_or("item");
        let label = item.get("label").and_then(|label| label.as_str()).unwrap_or("");
        let enabled = item.get("enabled").and_then(|enabled| enabled.as_bool()).unwrap_or(true);
        let kind = item.get("type").and_then(|kind| kind.as_str()).unwrap_or("normal");
        if kind == "separator" {
            built.push(MenuItemKind::Predefined(
                tauri::menu::PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?,
            ));
            continue;
        }
        if kind == "submenu" {
            let children = item
                .get("children")
                .and_then(|children| children.as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            built.push(MenuItemKind::Submenu(submenu_from(app, id, label, enabled, children)?));
            continue;
        }
        let accelerator = item.get("accelerator").and_then(|accelerator| accelerator.as_str());
        if kind == "checkbox" || kind == "radio" {
            let checked = item.get("checked").and_then(|checked| checked.as_bool()).unwrap_or(false);
            built.push(MenuItemKind::Check(
                tauri::menu::CheckMenuItem::with_id(app, id, label, enabled, checked, accelerator)
                    .map_err(|error| error.to_string())?,
            ));
            continue;
        }
        built.push(MenuItemKind::MenuItem(
            tauri::menu::MenuItem::with_id(app, id, label, enabled, accelerator)
                .map_err(|error| error.to_string())?,
        ));
    }
    let refs = built.iter().map(|item| item as &dyn tauri::menu::IsMenuItem<Wry>).collect::<Vec<_>>();
    Menu::with_items(app, &refs).map_err(|error| error.to_string())
}

fn submenu_from(app: &AppHandle, id: &str, label: &str, enabled: bool, children: &[Value]) -> Result<tauri::menu::Submenu<Wry>, String> {
    let menu = build_menu(app, children)?;
    let items = menu.items().map_err(|error| error.to_string())?;
    let refs = items.iter().map(|item| item as &dyn tauri::menu::IsMenuItem<Wry>).collect::<Vec<_>>();
    tauri::menu::Submenu::with_id_and_items(app, id, label, enabled, &refs).map_err(|error| error.to_string())
}

fn update_tray(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let menu = args
        .get("menu")
        .and_then(|menu| menu.as_array())
        .map(|items| build_menu(app, items))
        .transpose()?;
    let icon = load_icon(args);
    let state = shell_state(app)?;
    let exists = state.tray.lock().unwrap().is_some();
    if !exists {
        let mut builder = TrayIconBuilder::with_id("noahs-ark")
            .show_menu_on_left_click(false)
            .on_menu_event(move |_app, event| emit("menu", json!({ "id": event.id.as_ref() })));
        builder = builder.on_tray_icon_event(|_tray, event| {
            if let TrayIconEvent::Click { button, button_state, .. } = event {
                if button_state == MouseButtonState::Up {
                    let action = if button == MouseButton::Right { "right-click" } else { "click" };
                    emit("tray", json!({ "action": action }));
                }
            }
        });
        if let Some(icon) = icon {
            builder = builder.icon(icon);
            let built = if let Some(menu) = menu {
                builder.menu(&menu).build(app)
            } else {
                builder.build(app)
            };
            *state.tray.lock().unwrap() = Some(built.map_err(|error| error.to_string())?);
            return Ok(Value::Null);
        }
        let built = if let Some(menu) = menu {
            builder.menu(&menu).build(app)
        } else {
            builder.build(app)
        };
        *state.tray.lock().unwrap() = Some(built.map_err(|error| error.to_string())?);
        return Ok(Value::Null);
    }
    let tray = state.tray.lock().unwrap();
    if let Some(tray) = tray.as_ref() {
        if let Some(icon) = icon {
            let _ = tray.set_icon(Some(icon));
        }
        if let Some(menu) = menu {
            let _ = tray.set_menu(Some(menu));
        }
    }
    Ok(Value::Null)
}

fn popup_menu(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let items = args.get("items").and_then(|items| items.as_array()).map(Vec::as_slice).unwrap_or(&[]);
    let menu = build_menu(app, items)?;
    if let Some(window) = app.get_window("main") {
        let _ = menu.popup(window);
    }
    Ok(Value::Null)
}

fn register_shortcut(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let accelerator = args.get("accelerator").and_then(|value| value.as_str()).unwrap_or("");
    let shortcut: Shortcut = accelerator.parse().map_err(|error| format!("{error}"))?;
    app.global_shortcut()
        .register(shortcut.clone())
        .map_err(|error| error.to_string())?;
    shell_state(app)?.shortcuts.lock().unwrap().push((shortcut, accelerator.to_string()));
    Ok(json!(true))
}

fn unregister_shortcut(app: &AppHandle, args: &Value) -> Result<Value, String> {
    let accelerator = args.get("accelerator").and_then(|value| value.as_str()).unwrap_or("");
    if let Ok(shortcut) = accelerator.parse::<Shortcut>() {
        let _ = app.global_shortcut().unregister(shortcut.clone());
        if let Ok(state) = shell_state(app) {
            state.shortcuts.lock().unwrap().retain(|(known, _)| known != &shortcut);
        }
    }
    Ok(Value::Null)
}

pub fn install_shell(app: &AppHandle) {
    app.manage(ShellState {
        windows: Mutex::new(HashMap::new()),
        urls: Mutex::new(HashMap::new()),
        tray: Mutex::new(None),
        shortcuts: Mutex::new(Vec::new()),
    });
}

pub fn emit_shortcut(accelerator: &str) {
    emit("shortcut", json!({ "accelerator": accelerator }));
}

pub fn current_token() -> &'static str {
    TOKEN.get().map(String::as_str).unwrap_or("")
}

