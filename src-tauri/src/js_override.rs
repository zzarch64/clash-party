use serde_json::Value;

const SMART_OVERRIDE_ID: &str = "smart-core-override";

pub struct ScriptOutput {
    pub profile: Value,
    pub lines: Vec<(String, String)>,
    pub failed: bool,
}

/// Run a Mihomo override script the same way the Electron app does:
/// the script defines `main(config)` and its return value replaces the profile.
pub fn run_script(script: &str, profile: &Value) -> ScriptOutput {
    let mut lines = vec![("info".to_string(), "开始执行脚本".to_string())];
    match eval(script, profile) {
        Ok((next, console_lines)) => {
            lines.extend(console_lines);
            if next.is_object() {
                lines.push(("info".to_string(), "脚本执行成功".to_string()));
                ScriptOutput { profile: next, lines, failed: false }
            } else {
                lines.push(("exception".to_string(), "脚本执行失败：脚本返回值必须是对象".to_string()));
                ScriptOutput { profile: profile.clone(), lines, failed: true }
            }
        }
        Err(error) => {
            lines.push(("exception".to_string(), format!("脚本执行失败：{error}")));
            ScriptOutput { profile: profile.clone(), lines, failed: true }
        }
    }
}

fn eval(script: &str, profile: &Value) -> Result<(Value, Vec<(String, String)>), String> {
    let mut context = boa_engine::Context::default();
    context
        .eval(boa_engine::Source::from_bytes(CONSOLE_SHIM))
        .map_err(|error| error.to_string())?;
    let profile_json = serde_json::to_string(profile).map_err(|error| error.to_string())?;
    // Same program shape as the Electron vm: the script, then main(profile).
    let source = format!("{script}\nmain({profile_json})");
    let result = context
        .eval(boa_engine::Source::from_bytes(source.as_bytes()))
        .map_err(|error| error.to_string())?;
    context
        .global_object()
        .set(boa_engine::js_string!("__result"), result, false, &mut context)
        .map_err(|error| error.to_string())?;
    let encoded = context
        .eval(boa_engine::Source::from_bytes(
            b"JSON.stringify({ result: globalThis.__result, logs: globalThis.__logs, type: typeof globalThis.__result })",
        ))
        .map_err(|error| error.to_string())?;
    let encoded = encoded.to_string(&mut context).map_err(|error| error.to_string())?.to_std_string_escaped();
    let parsed: Value = serde_json::from_str(&encoded).map_err(|error| error.to_string())?;
    let type_name = parsed.get("type").and_then(|value| value.as_str()).unwrap_or("");
    if type_name != "object" {
        return Err("脚本返回值必须是对象".to_string());
    }
    let logs = parsed
        .get("logs")
        .and_then(|value| value.as_array())
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let profile = parsed.get("result").cloned().unwrap_or(Value::Null);
    Ok((profile, logs))
}

const CONSOLE_SHIM: &[u8] = br#"
globalThis.__logs = [];
globalThis.console = Object.freeze({
  log(data) { globalThis.__logs.push(["log", JSON.stringify(data)]); },
  info(data) { globalThis.__logs.push(["info", JSON.stringify(data)]); },
  error(data) { globalThis.__logs.push(["error", JSON.stringify(data)]); },
  debug(data) { globalThis.__logs.push(["debug", JSON.stringify(data)]); }
});
"#;

pub fn is_smart(id: &str) -> bool {
    id == SMART_OVERRIDE_ID
}

#[cfg(test)]
mod tests {
    use super::run_script;
    use serde_json::json;

    #[test]
    fn javascript_override_transforms_the_profile_and_records_logs() {
        let profile = json!({
            "mode": "rule",
            "rules": ["MATCH,DIRECT"],
            "proxy-groups": [{ "name": "Proxy", "type": "select", "proxies": ["DIRECT"] }]
        });
        let script = r#"
function main(config) {
  console.log({ rules: config.rules.length });
  config.mode = "global";
  config.rules.unshift("DOMAIN-SUFFIX,example.com,Proxy");
  config["proxy-groups"][0].proxies.push("REJECT");
  return config;
}
"#;
        let output = run_script(script, &profile);
        assert!(!output.failed);
        assert_eq!(output.profile.get("mode").and_then(|value| value.as_str()), Some("global"));
        assert_eq!(
            output.profile.get("rules").and_then(|value| value.as_array()).map(|rules| rules.len()),
            Some(2)
        );
        assert!(output.lines.iter().any(|(_, line)| line.contains("rules")));
    }

    #[test]
    fn a_failing_script_keeps_the_original_profile() {
        let profile = json!({ "mode": "rule" });
        let output = run_script("function main() { throw new Error('boom') }", &profile);
        assert!(output.failed);
        assert_eq!(output.profile, profile);
        assert!(output.lines.iter().any(|(kind, _)| kind == "exception"));
    }
}
