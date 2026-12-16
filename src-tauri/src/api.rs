use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

pub async fn request(port: u16, secret: &str, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}{path}");
    let mut builder = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        "PUT" => client.put(url),
        "PATCH" => client.patch(url),
        "DELETE" => client.delete(url),
        other => return Err(format!("Unsupported method {other}")),
    };
    builder = builder
        .header("Authorization", format!("Bearer {secret}"))
        .timeout(Duration::from_secs(20));
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(if text.is_empty() { status.to_string() } else { text });
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

pub async fn wait_until_ready(port: u16, secret: &str) -> Result<Value, String> {
    let mut last = String::from("mihomo did not open its controller");
    for _ in 0..50 {
        match request(port, secret, "GET", "/version", None).await {
            Ok(version) => return Ok(version),
            Err(error) => last = error,
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(last)
}

pub fn spawn_streams(app: AppHandle, port: u16, secret: String) {
    for (path, channel) in [
        ("/traffic", "mihomoTraffic"),
        ("/connections", "mihomoConnections"),
        ("/logs?level=info", "mihomoLogs"),
        ("/memory", "mihomoMemory"),
    ] {
        let app = app.clone();
        let secret = secret.clone();
        let path = path.to_string();
        let channel = channel.to_string();
        tauri::async_runtime::spawn(async move {
            loop {
                if let Err(error) = stream(&app, port, &secret, &path, &channel).await {
                    eprintln!("Noah's Ark stream {channel} stopped: {error}");
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }
}

async fn stream(app: &AppHandle, port: u16, secret: &str, path: &str, channel: &str) -> Result<(), String> {
    let mut request = format!("ws://127.0.0.1:{port}{path}")
        .into_client_request()
        .map_err(|error| error.to_string())?;
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {secret}").parse().map_err(|error: reqwest::header::InvalidHeaderValue| error.to_string())?,
    );
    let (socket, _) = tokio_tungstenite::connect_async(request).await.map_err(|error| error.to_string())?;
    let (_, mut reader) = socket.split();
    while let Some(message) = reader.next().await {
        let message = message.map_err(|error| error.to_string())?;
        let text = match message {
            tokio_tungstenite::tungstenite::Message::Text(text) => text.to_string(),
            tokio_tungstenite::tungstenite::Message::Close(_) => break,
            _ => continue,
        };
        let payload = serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
        let _ = app.emit("ipc-event", json!({ "channel": channel, "args": [payload] }));
    }
    Ok(())
}

pub async fn groups(port: u16, secret: &str, runtime: &Value) -> Result<Value, String> {
    let proxies = request(port, secret, "GET", "/proxies", None).await?;
    let map = proxies.get("proxies").and_then(|value| value.as_object()).cloned().unwrap_or_default();
    let mut groups = Vec::new();
    let configured = runtime.get("proxy-groups").and_then(|value| value.as_array());
    let names: Vec<String> = if let Some(configured) = configured {
        configured
            .iter()
            .filter_map(|group| group.get("name").and_then(|name| name.as_str()).map(str::to_string))
            .collect()
    } else {
        map.keys().cloned().collect()
    };
    for name in names {
        let Some(group) = map.get(&name) else { continue };
        if group.get("all").is_none() || group.get("hidden").and_then(|hidden| hidden.as_bool()).unwrap_or(false) {
            continue;
        }
        let all = group
            .get("all")
            .and_then(|all| all.as_array())
            .map(|all| {
                all.iter()
                    .filter_map(|name| name.as_str().and_then(|name| map.get(name).cloned()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut next = group.clone();
        if let Some(object) = next.as_object_mut() {
            object.insert("all".to_string(), Value::Array(all));
        }
        groups.push(next);
    }
    if !groups.iter().any(|group| group.get("name").and_then(|name| name.as_str()) == Some("GLOBAL")) {
        if let Some(global) = map.get("GLOBAL") {
            groups.push(global.clone());
        }
    }
    Ok(Value::Array(groups))
}
