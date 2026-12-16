use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::api;
use crate::proxy;
use crate::runtime;
use crate::store::{self, merge, Layout};

pub struct Core {
    pub data: PathBuf,
    pub exe: PathBuf,
    pub secret: String,
    pub port: u16,
    pub child: Mutex<Option<Child>>,
    pub streams: AtomicBool,
}

impl Core {
    pub fn layout(&self) -> Layout {
        Layout::new(self.data.clone())
    }

    pub fn emit(app: &AppHandle, channel: &str, payload: Value) {
        let _ = app.emit("ipc-event", json!({ "channel": channel, "args": [payload] }));
    }

    pub async fn restart(&self, app: &AppHandle) -> Result<(), String> {
        self.stop_child();
        let runtime = runtime::prepare(&self.layout(), &self.exe, &self.secret, self.port)?;
        let mut child = runtime::spawn(&runtime)?;
        if let Some(stdout) = child.stdout.take() {
            let app = app.clone();
            std::thread::spawn(move || {
                use std::io::{BufRead, BufReader};
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = app.emit(
                        "ipc-event",
                        json!({ "channel": "mihomoLogs", "args": [{ "type": "info", "payload": line }] }),
                    );
                }
            });
        }
        *self.child.lock().unwrap() = Some(child);
        api::wait_until_ready(self.port, &self.secret).await?;
        if !self.streams.swap(true, Ordering::SeqCst) {
            api::spawn_streams(app.clone(), self.port, self.secret.clone());
        }
        Core::emit(app, "core-started", Value::Null);
        Core::emit(app, "groupsUpdated", Value::Null);
        Core::emit(app, "rulesUpdated", Value::Null);
        Ok(())
    }

    pub fn stop_child(&self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            runtime::stop(&mut child);
        }
    }
}

pub async fn dispatch(app: &AppHandle, channel: &str, args: &[Value]) -> Result<Value, String> {
    let core = app.state::<Core>();
    match channel {
        "getVersion" => Ok(json!(env!("CARGO_PKG_VERSION"))),
        "platform" => Ok(json!(platform_name())),
        "getAppConfig" => Ok(load(&core.layout().app_config(), store::default_app_config())),
        "patchAppConfig" => {
            patch_file(&core.layout().app_config(), store::default_app_config(), arg(args, 0))?;
            Core::emit(app, "appConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "resetAppConfig" => {
            store::write_yaml(&core.layout().app_config(), &store::default_app_config())?;
            Core::emit(app, "appConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "getControledMihomoConfig" => Ok(load(&core.layout().mihomo_config(), store::default_mihomo_config())),
        "patchControledMihomoConfig" => {
            patch_file(&core.layout().mihomo_config(), store::default_mihomo_config(), arg(args, 0))?;
            let _ = core.restart(app).await;
            Core::emit(app, "controledMihomoConfigUpdated", Value::Null);
            Core::emit(app, "groupsUpdated", Value::Null);
            Ok(Value::Null)
        }
        "getProfileConfig" => Ok(load(&core.layout().profile_config(), store::default_profile_config())),
        "setProfileConfig" => {
            store::write_yaml(&core.layout().profile_config(), arg(args, 0))?;
            Core::emit(app, "profileConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "getCurrentProfileItem" => current_profile(&core),
        "getProfileItem" => Ok(profile_item(&core, arg(args, 0).as_str().unwrap_or("")).unwrap_or(Value::Null)),
        "getProfileStr" => read_text(&core.layout().profile_file(arg(args, 0).as_str().unwrap_or(""))),
        "setProfileStr" | "saveProfileStr" => {
            let id = arg(args, 0).as_str().unwrap_or("");
            write_text(&core.layout().profile_file(id), arg(args, 1).as_str().unwrap_or(""))?;
            let _ = core.restart(app).await;
            Ok(Value::Null)
        }
        "addProfileItem" => add_profile(&core, app, arg(args, 0)).await,
        "updateProfileItem" => update_profile(&core, app, arg(args, 0)).await,
        "removeProfileItem" => remove_profile(&core, app, arg(args, 0).as_str().unwrap_or("")).await,
        "changeCurrentProfile" => change_profile(&core, app, arg(args, 0).as_str().unwrap_or("")).await,
        "getProfileImportInfo" => fetch_profile_info(arg(args, 0)).await,
        "getOverrideConfig" => Ok(load(&core.layout().override_config(), store::default_override_config())),
        "setOverrideConfig" => {
            store::write_yaml(&core.layout().override_config(), arg(args, 0))?;
            Core::emit(app, "overrideConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "getOverrideItem" => Ok(override_item(&core, arg(args, 0).as_str().unwrap_or("")).unwrap_or(Value::Null)),
        "addOverrideItem" => add_override(&core, arg(args, 0)),
        "updateOverrideItem" => update_override(&core, arg(args, 0)),
        "removeOverrideItem" => remove_override(&core, arg(args, 0).as_str().unwrap_or("")),
        "getOverride" => {
            let id = arg(args, 0).as_str().unwrap_or("");
            let ext = arg(args, 1).as_str().unwrap_or("yaml");
            read_text(&core.layout().override_file(id, ext))
        }
        "setOverride" => {
            let id = arg(args, 0).as_str().unwrap_or("");
            let ext = arg(args, 1).as_str().unwrap_or("yaml");
            write_text(&core.layout().override_file(id, ext), arg(args, 2).as_str().unwrap_or(""))?;
            let _ = core.restart(app).await;
            Ok(Value::Null)
        }
        "getRuntimeConfig" | "getRuntimeConfigStr" => {
            let value = store::read_yaml(&core.layout().work_config());
            if channel.ends_with("Str") {
                Ok(Value::String(serde_yaml::to_string(&value).unwrap_or_default()))
            } else {
                Ok(value)
            }
        }
        "getLocalConfig" => local_draft(&core, arg(args, 0).as_str()),
        "getLocalRulesEditor" => local_rules(&core),
        "saveLocalRules" => save_rules(&core, app, arg(args, 0)).await,
        "restartCore" | "mihomoHotReloadConfig" => {
            core.restart(app).await?;
            Ok(Value::Null)
        }
        "quitWithoutCore" => {
            let _ = core.child.lock().unwrap().take();
            app.exit(0);
            Ok(Value::Null)
        }
        "mihomoVersion" => api::request(core.port, &core.secret, "GET", "/version", None).await,
        "mihomoProxies" => api::request(core.port, &core.secret, "GET", "/proxies", None).await,
        "mihomoGroups" => {
            let runtime = store::read_yaml(&core.layout().work_config());
            api::groups(core.port, &core.secret, &runtime).await
        }
        "mihomoRules" => api::request(core.port, &core.secret, "GET", "/rules", None).await,
        "mihomoRulesDisable" => {
            api::request(core.port, &core.secret, "PATCH", "/rules/disable", Some(arg(args, 0).clone())).await?;
            Ok(Value::Null)
        }
        "mihomoChangeProxy" => {
            let group = arg(args, 0).as_str().unwrap_or("");
            let proxy_name = arg(args, 1).as_str().unwrap_or("");
            let path = format!("/proxies/{}", urlencoding::encode(group));
            api::request(core.port, &core.secret, "PUT", &path, Some(json!({ "name": proxy_name }))).await?;
            Core::emit(app, "groupsUpdated", Value::Null);
            api::request(core.port, &core.secret, "GET", &path, None).await
        }
        "mihomoUnfixedProxy" => {
            let group = arg(args, 0).as_str().unwrap_or("");
            let path = format!("/proxies/{}", urlencoding::encode(group));
            api::request(core.port, &core.secret, "DELETE", &path, None).await?;
            Core::emit(app, "groupsUpdated", Value::Null);
            Ok(Value::Null)
        }
        "mihomoCloseConnection" => {
            let id = arg(args, 0).as_str().unwrap_or("");
            let path = format!("/connections/{}", urlencoding::encode(id));
            api::request(core.port, &core.secret, "DELETE", &path, None).await?;
            Ok(Value::Null)
        }
        "mihomoCloseAllConnections" => {
            api::request(core.port, &core.secret, "DELETE", "/connections", None).await?;
            Ok(Value::Null)
        }
        "mihomoProxyProviders" => api::request(core.port, &core.secret, "GET", "/providers/proxies", None).await,
        "mihomoRuleProviders" => api::request(core.port, &core.secret, "GET", "/providers/rules", None).await,
        "mihomoUpdateProxyProviders" => {
            let name = arg(args, 0).as_str().unwrap_or("");
            let path = format!("/providers/proxies/{}", urlencoding::encode(name));
            api::request(core.port, &core.secret, "PUT", &path, None).await?;
            Ok(Value::Null)
        }
        "mihomoUpdateRuleProviders" => {
            let name = arg(args, 0).as_str().unwrap_or("");
            let path = format!("/providers/rules/{}", urlencoding::encode(name));
            api::request(core.port, &core.secret, "PUT", &path, None).await?;
            Ok(Value::Null)
        }
        "mihomoProxyDelay" => {
            let proxy_name = arg(args, 0).as_str().unwrap_or("");
            let url = arg(args, 1).as_str().unwrap_or("https://www.gstatic.com/generate_204");
            let path = format!("/proxies/{}/delay?timeout=5000&url={}", urlencoding::encode(proxy_name), urlencoding::encode(url));
            api::request(core.port, &core.secret, "GET", &path, None).await
        }
        "mihomoGroupDelay" => {
            let group = arg(args, 0).as_str().unwrap_or("");
            let url = arg(args, 1).as_str().unwrap_or("https://www.gstatic.com/generate_204");
            let path = format!("/group/{}/delay?timeout=5000&url={}", urlencoding::encode(group), urlencoding::encode(url));
            api::request(core.port, &core.secret, "GET", &path, None).await
        }
        "patchMihomoConfig" => {
            api::request(core.port, &core.secret, "PATCH", "/configs", Some(arg(args, 0).clone())).await?;
            Core::emit(app, "controledMihomoConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "triggerSysProxy" => {
            let enable = arg(args, 0).as_bool().unwrap_or(false);
            let app_config = load(&core.layout().app_config(), store::default_app_config());
            let mihomo = load(&core.layout().mihomo_config(), store::default_mihomo_config());
            let host = app_config
                .pointer("/sysProxy/host")
                .and_then(|host| host.as_str())
                .unwrap_or("127.0.0.1");
            let port = mihomo.get("mixed-port").and_then(|port| port.as_u64()).unwrap_or(7890) as u16;
            let bypass = app_config
                .pointer("/sysProxy/bypass")
                .and_then(|bypass| bypass.as_array())
                .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect::<Vec<_>>())
                .unwrap_or_default();
            proxy::set_system_proxy(enable, host, port, &bypass)?;
            let mut patch = serde_json::Map::new();
            patch.insert("sysProxy".to_string(), json!({ "enable": enable }));
            patch_file(&core.layout().app_config(), store::default_app_config(), &Value::Object(patch))?;
            Core::emit(app, "appConfigUpdated", Value::Null);
            Ok(Value::Null)
        }
        "checkAutoRun" => Ok(json!(proxy::auto_run_enabled())),
        "enableAutoRun" => {
            proxy::set_auto_run(true, &core.exe)?;
            Ok(Value::Null)
        }
        "disableAutoRun" => {
            proxy::set_auto_run(false, &core.exe)?;
            Ok(Value::Null)
        }
        "startMonitor" => {
            if !core.streams.swap(true, Ordering::SeqCst) {
                api::spawn_streams(app.clone(), core.port, core.secret.clone());
            }
            Ok(Value::Null)
        }
        "showMainWindow" | "triggerMainWindow" => {
            show_main(app);
            Ok(Value::Null)
        }
        "closeMainWindow" => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }
            Ok(Value::Null)
        }
        "quitApp" => {
            let _ = proxy::set_system_proxy(false, "127.0.0.1", 0, &[]);
            core.stop_child();
            app.exit(0);
            Ok(Value::Null)
        }
        "relaunchApp" => {
            let _ = std::process::Command::new(&core.exe).spawn();
            core.stop_child();
            app.exit(0);
            Ok(Value::Null)
        }
        "setNativeTheme" | "setTitleBarOverlay" | "applyTheme" => Ok(Value::Null),
        "getFileStr" | "readTextFile" => read_text(std::path::Path::new(arg(args, 0).as_str().unwrap_or(""))),
        "setFileStr" => write_text(std::path::Path::new(arg(args, 0).as_str().unwrap_or("")), arg(args, 1).as_str().unwrap_or("")),
        "getFilePath" => pick_file(arg(args, 0)).await,
        "openFile" => {
            let kind = arg(args, 0).as_str().unwrap_or("profile");
            let id = arg(args, 1).as_str().unwrap_or("");
            let path = if kind == "override" {
                core.layout().override_file(id, arg(args, 2).as_str().unwrap_or("yaml"))
            } else {
                core.layout().profile_file(id)
            };
            open::that(path).map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "copyEnv" => {
            let mihomo = load(&core.layout().mihomo_config(), store::default_mihomo_config());
            let port = mihomo.get("mixed-port").and_then(|port| port.as_u64()).unwrap_or(7890);
            let shell = arg(args, 0).as_str().unwrap_or(if cfg!(windows) { "powershell" } else { "bash" });
            let text = match shell {
                "powershell" => format!("$env:HTTP_PROXY=\"http://127.0.0.1:{port}\"; $env:HTTPS_PROXY=\"http://127.0.0.1:{port}\""),
                "cmd" => format!("set http_proxy=http://127.0.0.1:{port}"),
                _ => format!("export http_proxy=http://127.0.0.1:{port} https_proxy=http://127.0.0.1:{port} all_proxy=http://127.0.0.1:{port}"),
            };
            let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
            clipboard.set_text(text).map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "fetchIPInfo" => fetch_json(arg(args, 0).as_str().unwrap_or("")).await,
        "getInterfaces" => Ok(interfaces()),
        "registerShortcut" => Ok(json!(true)),
        "getPluginConfig" => Ok(json!({ "items": [] })),
        "getSmartOverrideContent" => Ok(Value::Null),
        "shouldUseSubStoreNativeView" => Ok(json!(false)),
        "subStorePort" | "subStoreFrontendPort" => Ok(json!(0)),
        "checkUpdate" => Ok(Value::Null),
        "getAppInfo" => Ok(json!({ "name": "Noah's Ark", "version": env!("CARGO_PKG_VERSION") })),
        _ => Ok(Value::Null),
    }
}

fn arg<'a>(args: &'a [Value], index: usize) -> &'a Value {
    args.get(index).unwrap_or(&Value::Null)
}

fn platform_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    }
}

fn load(path: &std::path::Path, fallback: Value) -> Value {
    store::read_json_yaml(path, fallback)
}

fn patch_file(path: &std::path::Path, fallback: Value, patch: &Value) -> Result<(), String> {
    let mut value = load(path, fallback);
    merge(&mut value, patch);
    store::write_yaml(path, &value)
}

fn profile_item(core: &Core, id: &str) -> Option<Value> {
    let config = load(&core.layout().profile_config(), store::default_profile_config());
    config.get("items")?.as_array()?.iter().find(|item| item.get("id").and_then(|value| value.as_str()) == Some(id)).cloned()
}

fn current_profile(core: &Core) -> Result<Value, String> {
    let config = load(&core.layout().profile_config(), store::default_profile_config());
    let id = config.get("current").and_then(|value| value.as_str()).unwrap_or("");
    Ok(profile_item(core, id).unwrap_or(Value::Null))
}

fn override_item(core: &Core, id: &str) -> Option<Value> {
    let config = load(&core.layout().override_config(), store::default_override_config());
    config.get("items")?.as_array()?.iter().find(|item| item.get("id").and_then(|value| value.as_str()) == Some(id)).cloned()
}

async fn add_profile(core: &Core, app: &AppHandle, item: &Value) -> Result<Value, String> {
    let mut profile = item.clone();
    let id = profile.get("id").and_then(|id| id.as_str()).map(str::to_string).unwrap_or_else(new_id);
    if let Some(object) = profile.as_object_mut() {
        object.insert("id".to_string(), json!(id));
        object.entry("name").or_insert(json!("Remote File"));
        object.entry("type").or_insert(json!("local"));
        object.insert("updated".to_string(), json!(now_millis()));
    }
    let kind = profile.get("type").and_then(|kind| kind.as_str()).unwrap_or("local");
    if kind == "remote" {
        let url = profile.get("url").and_then(|url| url.as_str()).ok_or("Empty URL")?;
        let (body, extra) = download_profile(url, profile.get("userAgent").and_then(|agent| agent.as_str())).await?;
        write_text(&core.layout().profile_file(&id), &body)?;
        if let Some(object) = profile.as_object_mut() {
            if !extra.is_null() {
                object.insert("extra".to_string(), extra);
            }
        }
    } else {
        let body = profile.get("file").and_then(|file| file.as_str()).unwrap_or("");
        write_text(&core.layout().profile_file(&id), body)?;
    }
    let mut config = load(&core.layout().profile_config(), store::default_profile_config());
    let items = config.as_object_mut().ok_or("profile config")?.entry("items").or_insert(json!([]));
    let list = items.as_array_mut().ok_or("profile items")?;
    if let Some(existing) = list.iter_mut().find(|entry| entry.get("id").and_then(|id| id.as_str()) == Some(id.as_str())) {
        *existing = profile.clone();
    } else {
        list.push(profile.clone());
    }
    let current = config.get("current").and_then(|value| value.as_str()).unwrap_or("");
    if current.is_empty() {
        config.as_object_mut().unwrap().insert("current".to_string(), json!(id));
    }
    store::write_yaml(&core.layout().profile_config(), &config)?;
    core.restart(app).await?;
    Core::emit(app, "profileConfigUpdated", Value::Null);
    Ok(profile)
}

async fn update_profile(core: &Core, app: &AppHandle, item: &Value) -> Result<Value, String> {
    add_profile(core, app, item).await
}

async fn remove_profile(core: &Core, app: &AppHandle, id: &str) -> Result<Value, String> {
    let mut config = load(&core.layout().profile_config(), store::default_profile_config());
    if let Some(items) = config.get_mut("items").and_then(|items| items.as_array_mut()) {
        items.retain(|item| item.get("id").and_then(|value| value.as_str()) != Some(id));
    }
    if config.get("current").and_then(|value| value.as_str()) == Some(id) {
        let next = config.get("items").and_then(|items| items.as_array()).and_then(|items| items.first()).and_then(|item| item.get("id")).cloned().unwrap_or(json!(""));
        config.as_object_mut().unwrap().insert("current".to_string(), next);
    }
    store::write_yaml(&core.layout().profile_config(), &config)?;
    let _ = fs::remove_file(core.layout().profile_file(id));
    let _ = core.restart(app).await;
    Core::emit(app, "profileConfigUpdated", Value::Null);
    Ok(Value::Null)
}

async fn change_profile(core: &Core, app: &AppHandle, id: &str) -> Result<Value, String> {
    let mut config = load(&core.layout().profile_config(), store::default_profile_config());
    config.as_object_mut().ok_or("profile config")?.insert("current".to_string(), json!(id));
    store::write_yaml(&core.layout().profile_config(), &config)?;
    core.restart(app).await?;
    Core::emit(app, "profileConfigUpdated", Value::Null);
    Core::emit(app, "groupsUpdated", Value::Null);
    Core::emit(app, "rulesUpdated", Value::Null);
    Ok(Value::Null)
}

async fn download_profile(url: &str, user_agent: Option<&str>) -> Result<(String, Value), String> {
    let client = reqwest::Client::new();
    let response = client
        .get(url)
        .header("User-Agent", user_agent.unwrap_or("clash-meta"))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Subscription failed: {}", response.status()));
    }
    let info = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|value| value.to_str().ok())
        .map(parse_subscription_info)
        .unwrap_or(Value::Null);
    let body = response.text().await.map_err(|error| error.to_string())?;
    let parsed: serde_yaml::Value = serde_yaml::from_str(&body).map_err(|_| "Subscription failed: Profile is not a valid YAML".to_string())?;
    let parsed = serde_json::to_value(parsed).unwrap_or(Value::Null);
    let has_groups = parsed.get("proxy-groups").and_then(|groups| groups.as_array()).map(|groups| !groups.is_empty()).unwrap_or(false);
    if parsed.get("proxies").is_none() && parsed.get("proxy-providers").is_none() && !has_groups {
        return Err("Subscription failed: Profile missing proxies, providers or proxy groups".to_string());
    }
    Ok((body, info))
}

fn parse_subscription_info(header: &str) -> Value {
    let mut extra = serde_json::Map::new();
    for part in header.split(';') {
        let mut pair = part.trim().split('=');
        let Some(key) = pair.next() else { continue };
        let Some(value) = pair.next() else { continue };
        if let Ok(number) = value.parse::<u64>() {
            extra.insert(key.to_string(), json!(number));
        }
    }
    Value::Object(extra)
}

async fn fetch_profile_info(item: &Value) -> Result<Value, String> {
    let url = item.get("url").and_then(|url| url.as_str()).unwrap_or("");
    if url.is_empty() {
        return Ok(json!({}));
    }
    let (_, extra) = download_profile(url, item.get("userAgent").and_then(|agent| agent.as_str())).await?;
    Ok(json!({ "extra": extra }))
}

fn add_override(core: &Core, item: &Value) -> Result<Value, String> {
    let mut override_item = item.clone();
    let id = override_item.get("id").and_then(|id| id.as_str()).map(str::to_string).unwrap_or_else(new_id);
    let ext = override_item.get("ext").and_then(|ext| ext.as_str()).unwrap_or("yaml").to_string();
    if let Some(object) = override_item.as_object_mut() {
        object.insert("id".to_string(), json!(id));
        object.entry("name").or_insert(json!("Override"));
        object.entry("ext").or_insert(json!(ext));
    }
    write_text(&core.layout().override_file(&id, &ext), override_item.get("file").and_then(|file| file.as_str()).unwrap_or(""))?;
    let mut config = load(&core.layout().override_config(), store::default_override_config());
    config.as_object_mut().ok_or("override config")?.entry("items").or_insert(json!([])).as_array_mut().ok_or("items")?.push(override_item);
    store::write_yaml(&core.layout().override_config(), &config)?;
    Ok(Value::Null)
}

fn update_override(core: &Core, item: &Value) -> Result<Value, String> {
    let id = item.get("id").and_then(|id| id.as_str()).unwrap_or("");
    let mut config = load(&core.layout().override_config(), store::default_override_config());
    if let Some(items) = config.get_mut("items").and_then(|items| items.as_array_mut()) {
        if let Some(existing) = items.iter_mut().find(|entry| entry.get("id").and_then(|value| value.as_str()) == Some(id)) {
            *existing = item.clone();
        }
    }
    store::write_yaml(&core.layout().override_config(), &config)?;
    Ok(Value::Null)
}

fn remove_override(core: &Core, id: &str) -> Result<Value, String> {
    let mut config = load(&core.layout().override_config(), store::default_override_config());
    if let Some(items) = config.get_mut("items").and_then(|items| items.as_array_mut()) {
        items.retain(|item| item.get("id").and_then(|value| value.as_str()) != Some(id));
    }
    store::write_yaml(&core.layout().override_config(), &config)?;
    let _ = fs::remove_file(core.layout().override_file(id, "yaml"));
    let _ = fs::remove_file(core.layout().override_file(id, "js"));
    Ok(Value::Null)
}

fn local_draft(core: &Core, id: Option<&str>) -> Result<Value, String> {
    let config = load(&core.layout().profile_config(), store::default_profile_config());
    let current = id.filter(|id| !id.is_empty()).unwrap_or_else(|| config.get("current").and_then(|value| value.as_str()).unwrap_or(""));
    let profile = if current.is_empty() { json!({}) } else { store::read_yaml(&core.layout().profile_file(current)) };
    let module = |key: &str| serde_yaml::to_string(profile.get(key).unwrap_or(&Value::Null)).unwrap_or_else(|_| "null\n".to_string());
    let proxies = profile.get("proxies").cloned().unwrap_or(json!([]));
    Ok(json!({
        "sources": [{
            "id": "profile",
            "name": "Profile",
            "mode": "inline",
            "prefix": "",
            "interval": 0,
            "proxies": proxies
        }],
        "modules": {
            "general": module("mode"),
            "proxies": module("proxies"),
            "proxy-providers": module("proxy-providers"),
            "proxy-groups": module("proxy-groups"),
            "rules": module("rules"),
            "rule-providers": module("rule-providers"),
            "sub-rules": module("sub-rules"),
            "dns": module("dns"),
            "hosts": module("hosts"),
            "tun": module("tun"),
            "sniffer": module("sniffer")
        }
    }))
}

fn local_rules(core: &Core) -> Result<Value, String> {
    let config = load(&core.layout().profile_config(), store::default_profile_config());
    let current = config.get("current").and_then(|value| value.as_str()).unwrap_or("");
    let profile = if current.is_empty() { json!({}) } else { store::read_yaml(&core.layout().profile_file(current)) };
    Ok(json!({
        "rules": profile.get("rules").cloned().unwrap_or(json!([])),
        "ruleProviders": profile.get("rule-providers").cloned().unwrap_or(json!({})),
        "outbounds": [],
        "subRules": []
    }))
}

async fn save_rules(core: &Core, app: &AppHandle, change: &Value) -> Result<Value, String> {
    let config = load(&core.layout().profile_config(), store::default_profile_config());
    let current = config.get("current").and_then(|value| value.as_str()).unwrap_or("");
    if current.is_empty() {
        return Err("No profile is selected".to_string());
    }
    let path = core.layout().profile_file(current);
    let mut profile = store::read_yaml(&path);
    let rules = profile.as_object_mut().ok_or("profile")?.entry("rules").or_insert(json!([])).as_array_mut().ok_or("rules")?;
    let action = change.get("action").and_then(|action| action.as_str()).unwrap_or("");
    let index = change.get("index").and_then(|index| index.as_u64()).unwrap_or(0) as usize;
    match action {
        "add" => rules.insert(index.min(rules.len()), change.get("value").cloned().unwrap_or(Value::Null)),
        "edit" => {
            if let Some(rule) = rules.get_mut(index) {
                *rule = change.get("value").cloned().unwrap_or(Value::Null);
            }
        }
        "remove" => {
            if index < rules.len() {
                rules.remove(index);
            }
        }
        "reorder" => {
            if let Some(order) = change.get("order").and_then(|order| order.as_array()) {
                let current = rules.clone();
                *rules = order.iter().filter_map(|index| index.as_u64().and_then(|index| current.get(index as usize).cloned())).collect();
            }
        }
        _ => {}
    }
    store::write_yaml(&path, &profile)?;
    let _ = core.restart(app).await;
    Core::emit(app, "rulesUpdated", Value::Null);
    Ok(Value::Null)
}

fn read_text(path: &std::path::Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Value::String(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::String(String::new())),
        Err(error) => Err(error.to_string()),
    }
}

fn write_text(path: &std::path::Path, text: &str) -> Result<Value, String> {
    if let Some(parent) = path.parent() {
        store::ensure_dir(parent)?;
    }
    fs::write(path, text).map_err(|error| error.to_string())?;
    Ok(Value::Null)
}

async fn pick_file(extensions: &Value) -> Result<Value, String> {
    let extensions = extensions.as_array().map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
    let picked = tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new();
        if !extensions.is_empty() {
            let refs = extensions.iter().map(String::as_str).collect::<Vec<_>>();
            dialog = dialog.add_filter("Subscription", &refs);
        }
        dialog.pick_file()
    })
    .await
    .map_err(|error| error.to_string())?;
    Ok(picked.map(|path| json!([path.display().to_string()])).unwrap_or(Value::Null))
}

async fn fetch_json(url: &str) -> Result<Value, String> {
    if url.is_empty() {
        return Ok(Value::Null);
    }
    let text = reqwest::Client::new().get(url).send().await.map_err(|error| error.to_string())?.text().await.map_err(|error| error.to_string())?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn interfaces() -> Value {
    let output = if cfg!(windows) {
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", "Get-NetAdapter | Select-Object -ExpandProperty Name"]).output()
    } else {
        std::process::Command::new("ip").args(["-o", "link", "show"]).output()
    };
    let Ok(output) = output else { return json!([]) };
    let text = String::from_utf8_lossy(&output.stdout);
    let names = text.lines().filter_map(|line| {
        if cfg!(windows) {
            let name = line.trim();
            if name.is_empty() { None } else { Some(name.to_string()) }
        } else {
            line.split(':').nth(1).map(|name| name.trim().to_string())
        }
    }).collect::<Vec<_>>();
    json!(names)
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn new_id() -> String {
    format!("{:x}", now_millis())
}

fn now_millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis()).unwrap_or(0)
}
