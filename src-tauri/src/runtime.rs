use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};

use crate::paths;
use crate::store::{self, merge, Layout};

pub struct Runtime {
    pub config_path: std::path::PathBuf,
    pub core_path: std::path::PathBuf,
}

pub fn prepare(layout: &Layout, exe: &Path, secret: &str, port: u16) -> Result<Runtime, String> {
    let app = store::read_json_yaml(&layout.app_config(), store::default_app_config());
    let mut controlled = store::read_json_yaml(&layout.mihomo_config(), store::default_mihomo_config());
    let profiles = store::read_json_yaml(&layout.profile_config(), store::default_profile_config());
    let current = profiles.get("current").and_then(|value| value.as_str()).unwrap_or("");
    let mut profile = if current.is_empty() {
        json!({ "proxies": [], "proxy-groups": [], "rules": [] })
    } else {
        let loaded = store::read_yaml(&layout.profile_file(current));
        if loaded.is_null() {
            json!({ "proxies": [], "proxy-groups": [], "rules": [] })
        } else {
            loaded
        }
    };
    apply_yaml_overrides(layout, &profiles, current, &mut profile)?;
    if let Some(tun) = controlled.get_mut("tun") {
        if let Some(object) = tun.as_object_mut() {
            object.insert("enable".to_string(), Value::Bool(false));
        }
    }
    merge(&mut profile, &controlled);
    if let Some(tun) = profile.get_mut("tun").and_then(|tun| tun.as_object_mut()) {
        tun.insert("enable".to_string(), Value::Bool(false));
    }
    if let Some(object) = profile.as_object_mut() {
        object.insert("external-controller".to_string(), json!(format!("127.0.0.1:{port}")));
        object.insert("secret".to_string(), json!(secret));
        if object.get("log-level").and_then(|level| level.as_str()) != Some("debug") {
            object.insert("log-level".to_string(), json!("info"));
        }
    }
    store::ensure_dir(&layout.work())?;
    copy_geodata(exe, &layout.work());
    store::write_yaml(&layout.work_config(), &profile)?;
    let core_name = app.get("core").and_then(|core| core.as_str()).unwrap_or("mihomo");
    Ok(Runtime {
        config_path: layout.work_config(),
        core_path: paths::core_binary(exe, core_name),
    })
}

fn apply_yaml_overrides(layout: &Layout, profiles: &Value, current: &str, profile: &mut Value) -> Result<(), String> {
    let overrides = store::read_json_yaml(&layout.override_config(), store::default_override_config());
    let Some(items) = overrides.get("items").and_then(|items| items.as_array()) else {
        return Ok(());
    };
    let selected = profiles
        .get("items")
        .and_then(|items| items.as_array())
        .and_then(|items| items.iter().find(|item| item.get("id").and_then(|id| id.as_str()) == Some(current)))
        .and_then(|item| item.get("override"))
        .and_then(|ids| ids.as_array())
        .cloned()
        .unwrap_or_default();
    for item in items {
        let id = item.get("id").and_then(|id| id.as_str()).unwrap_or("");
        let ext = item.get("ext").and_then(|ext| ext.as_str()).unwrap_or("yaml");
        if ext != "yaml" {
            continue;
        }
        let global = item.get("global").and_then(|value| value.as_bool()).unwrap_or(false);
        let enabled = selected.iter().any(|value| value.as_str() == Some(id)) || global;
        if !enabled || id.is_empty() {
            continue;
        }
        let overlay = store::read_yaml(&layout.override_file(id, "yaml"));
        if !overlay.is_null() {
            merge(profile, &overlay);
        }
    }
    Ok(())
}

fn copy_geodata(exe: &Path, work: &Path) {
    let source = paths::geodata_dir(exe);
    for name in ["geoip.dat", "geosite.dat", "geoip.metadb", "country.mmdb", "ASN.mmdb"] {
        let from = source.join(name);
        let to = work.join(name);
        if from.exists() && !to.exists() {
            let _ = fs::copy(from, to);
        }
    }
}

pub fn spawn(runtime: &Runtime) -> Result<Child, String> {
    if !runtime.core_path.exists() {
        return Err(format!("Mihomo core was not found at {}", runtime.core_path.display()));
    }
    let mut command = Command::new(&runtime.core_path);
    command
        .arg("-d")
        .arg(runtime.config_path.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.spawn().map_err(|error| error.to_string())
}

pub fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
