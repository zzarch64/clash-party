use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};

use crate::js_override::{self, is_smart};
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
    apply_overrides(layout, &profiles, current, &mut profile)?;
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

fn apply_overrides(layout: &Layout, profiles: &Value, current: &str, profile: &mut Value) -> Result<(), String> {
    let overrides = store::read_json_yaml(&layout.override_config(), store::default_override_config());
    let items = overrides.get("items").and_then(|items| items.as_array()).cloned().unwrap_or_default();
    let selected = profiles
        .get("items")
        .and_then(|items| items.as_array())
        .and_then(|items| items.iter().find(|item| item.get("id").and_then(|id| id.as_str()) == Some(current)))
        .and_then(|item| item.get("override"))
        .and_then(|ids| ids.as_array())
        .cloned()
        .unwrap_or_default();
    let mut ordered = Vec::new();
    for item in &items {
        if item.get("global").and_then(|value| value.as_bool()).unwrap_or(false) {
            if let Some(id) = item.get("id").and_then(|id| id.as_str()) {
                if !ordered.iter().any(|existing: &String| existing == id) {
                    ordered.push(id.to_string());
                }
            }
        }
    }
    for id in selected.iter().filter_map(|id| id.as_str()) {
        if !ordered.iter().any(|existing| existing == id) {
            ordered.push(id.to_string());
        }
    }
    let (normal, smart): (Vec<_>, Vec<_>) = ordered.into_iter().partition(|id| !is_smart(id));
    for id in normal.into_iter().chain(smart) {
        apply_one(layout, &items, &id, profile)?;
    }
    Ok(())
}

fn apply_one(layout: &Layout, items: &[Value], id: &str, profile: &mut Value) -> Result<(), String> {
    let Some(item) = items.iter().find(|item| item.get("id").and_then(|value| value.as_str()) == Some(id)) else {
        return Ok(());
    };
    let ext = item.get("ext").and_then(|ext| ext.as_str()).unwrap_or("js");
    let path = layout.override_file(id, ext);
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(_) => return Ok(()),
    };
    match ext {
        "yaml" => {
            let overlay = store::read_yaml(&path);
            if !overlay.is_null() {
                merge(profile, &overlay);
            }
        }
        _ => {
            let output = js_override::run_script(&content, profile);
            write_override_log(&layout.override_file(id, "log"), &output.lines);
            if !output.failed {
                *profile = output.profile;
            }
        }
    }
    Ok(())
}

fn write_override_log(path: &Path, lines: &[(String, String)]) {
    let body = lines
        .iter()
        .map(|(kind, line)| format!("[{kind}] {line}\n"))
        .collect::<String>();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, body);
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

#[cfg(test)]
mod tests {
    use super::prepare;
    use crate::store::Layout;
    use serde_json::json;
    use std::fs;

    #[test]
    fn global_javascript_runs_before_a_profile_override() {
        let root = std::env::temp_dir().join(format!("noahs-override-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let layout = Layout::new(root.clone());
        fs::create_dir_all(layout.profiles()).unwrap();
        fs::create_dir_all(layout.overrides()).unwrap();
        crate::store::write_yaml(
            &layout.profile_config(),
            &json!({
                "current": "p1",
                "items": [{ "id": "p1", "override": ["profile-js"] }]
            }),
        )
        .unwrap();
        fs::write(layout.profile_file("p1"), "mode: rule\nrules:\n  - MATCH,DIRECT\n").unwrap();
        crate::store::write_yaml(
            &layout.override_config(),
            &json!({
                "items": [
                    { "id": "profile-js", "ext": "js", "global": false },
                    { "id": "global-js", "ext": "js", "global": true }
                ]
            }),
        )
        .unwrap();
        fs::write(
            layout.override_file("global-js", "js"),
            "function main(config) { config.rules.unshift('DOMAIN,global.example,DIRECT'); return config }\n",
        )
        .unwrap();
        fs::write(
            layout.override_file("profile-js", "js"),
            "function main(config) { config.rules.unshift('DOMAIN,profile.example,DIRECT'); return config }\n",
        )
        .unwrap();

        prepare(&layout, std::path::Path::new("/tmp"), "secret", 9090).unwrap();
        let runtime = crate::store::read_yaml(&layout.work_config());
        let rules = runtime.get("rules").and_then(|value| value.as_array()).unwrap();
        // Global runs first, then the profile override unshifts in front of it.
        assert_eq!(rules[0].as_str(), Some("DOMAIN,profile.example,DIRECT"));
        assert_eq!(rules[1].as_str(), Some("DOMAIN,global.example,DIRECT"));
        let log = fs::read_to_string(layout.override_file("global-js", "log")).unwrap();
        assert!(log.contains("[info] 开始执行脚本"));
        assert!(log.contains("[info] 脚本执行成功"));
        let _ = fs::remove_dir_all(root);
    }
}
