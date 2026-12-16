use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub fn read_yaml(path: &Path) -> Value {
    let Ok(text) = fs::read_to_string(path) else {
        return Value::Null;
    };
    serde_yaml::from_str(&text).unwrap_or(Value::Null)
}

pub fn write_yaml(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_yaml::to_string(value).map_err(|error| error.to_string())?;
    fs::write(path, text).map_err(|error| error.to_string())
}

pub fn read_json_yaml(path: &Path, fallback: Value) -> Value {
    let value = read_yaml(path);
    if value.is_null() {
        let _ = write_yaml(path, &fallback);
        fallback
    } else {
        value
    }
}

pub fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                if value.is_null() {
                    base.remove(key);
                } else {
                    let entry = base.entry(key.clone()).or_insert(Value::Null);
                    merge(entry, value);
                }
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

pub fn ensure_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|error| error.to_string())
}

pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn app_config(&self) -> PathBuf {
        self.root.join("config.yaml")
    }

    pub fn mihomo_config(&self) -> PathBuf {
        self.root.join("mihomo.yaml")
    }

    pub fn profile_config(&self) -> PathBuf {
        self.root.join("profile.yaml")
    }

    pub fn override_config(&self) -> PathBuf {
        self.root.join("override.yaml")
    }

    pub fn profiles(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn profile_file(&self, id: &str) -> PathBuf {
        self.profiles().join(format!("{id}.yaml"))
    }

    pub fn overrides(&self) -> PathBuf {
        self.root.join("override")
    }

    pub fn override_file(&self, id: &str, ext: &str) -> PathBuf {
        self.overrides().join(format!("{id}.{ext}"))
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn work_config(&self) -> PathBuf {
        self.work().join("config.yaml")
    }
}

pub fn default_app_config() -> Value {
    let language = if std::env::var("LANG").unwrap_or_default().starts_with("zh") {
        "zh-CN"
    } else {
        "en-US"
    };
    serde_json::json!({
        "core": "mihomo",
        "appTheme": "system",
        "language": language,
        "useWindowFrame": false,
        "silentStart": false,
        "siderWidth": 250,
        "siderOrder": ["sysproxy", "profile", "proxy", "rule", "resource", "override", "connection", "mihomo", "dns", "sniff", "log", "substore", "network", "usage"],
        "sysProxy": { "enable": false, "mode": "manual", "host": "127.0.0.1", "bypass": [] },
        "enableMixedPort": true,
        "showMixedPort": 7890,
        "enableTrafficLogger": false,
        "autoCheckUpdate": false,
        "useSubStore": false,
        "controlDns": false,
        "controlSniff": true,
        "diffWorkDir": false,
        "testProfileOnStart": false,
        "proxyInTray": true
    })
}

pub fn default_mihomo_config() -> Value {
    serde_json::json!({
        "mode": "rule",
        "ipv6": true,
        "mixed-port": 7890,
        "socks-port": 7891,
        "port": 7892,
        "redir-port": 0,
        "tproxy-port": 0,
        "allow-lan": false,
        "log-level": "info",
        "unified-delay": true,
        "find-process-mode": "strict",
        "bind-address": "*",
        "tun": { "enable": false, "stack": "mixed", "auto-route": true, "device": "Mihomo" },
        "external-controller": "",
        "secret": ""
    })
}

pub fn default_profile_config() -> Value {
    serde_json::json!({ "items": [], "current": "" })
}

pub fn default_override_config() -> Value {
    serde_json::json!({ "items": [] })
}
