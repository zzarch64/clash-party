use std::process::Command;

pub fn set_system_proxy(enable: bool, host: &str, port: u16, bypass: &[String]) -> Result<(), String> {
    if cfg!(windows) {
        return windows_proxy(enable, host, port, bypass);
    }
    if cfg!(target_os = "macos") {
        return Err("macOS system proxy still needs the privileged helper, which this portable build does not install".to_string());
    }
    linux_proxy(enable, host, port, bypass)
}

fn windows_proxy(enable: bool, host: &str, port: u16, bypass: &[String]) -> Result<(), String> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    run("reg", &["add", key, "/v", "ProxyEnable", "/t", "REG_DWORD", "/d", if enable { "1" } else { "0" }, "/f"])?;
    if enable {
        run("reg", &["add", key, "/v", "ProxyServer", "/t", "REG_SZ", "/d", &format!("{host}:{port}"), "/f"])?;
        let override_list = if bypass.is_empty() {
            "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>".to_string()
        } else {
            bypass.join(";")
        };
        run("reg", &["add", key, "/v", "ProxyOverride", "/t", "REG_SZ", "/d", &override_list, "/f"])?;
    }
    let script = r#"
$signature = @'
[DllImport("wininet.dll", SetLastError = true)]
public static extern bool InternetSetOption(IntPtr hInternet, int dwOption, IntPtr lpBuffer, int dwBufferLength);
'@
Add-Type -MemberDefinition $signature -Name WinInet -Namespace NoahsArk -ErrorAction SilentlyContinue
[NoahsArk.WinInet]::InternetSetOption([IntPtr]::Zero, 39, [IntPtr]::Zero, 0) | Out-Null
[NoahsArk.WinInet]::InternetSetOption([IntPtr]::Zero, 37, [IntPtr]::Zero, 0) | Out-Null
"#;
    run("powershell", &["-NoProfile", "-Command", script])?;
    Ok(())
}

fn linux_proxy(enable: bool, host: &str, port: u16, bypass: &[String]) -> Result<(), String> {
    if enable {
        run("gsettings", &["set", "org.gnome.system.proxy", "mode", "manual"])?;
        for protocol in ["http", "https", "socks"] {
            let schema = format!("org.gnome.system.proxy.{protocol}");
            let proxy_host = host;
            let proxy_port = if protocol == "socks" { port.to_string() } else { port.to_string() };
            run("gsettings", &["set", &schema, "host", proxy_host])?;
            run("gsettings", &["set", &schema, "port", &proxy_port])?;
        }
        let hosts = if bypass.is_empty() {
            "['localhost', '127.0.0.1', '::1']".to_string()
        } else {
            format!("[{}]", bypass.iter().map(|item| format!("'{item}'")).collect::<Vec<_>>().join(", "))
        };
        run("gsettings", &["set", "org.gnome.system.proxy", "ignore-hosts", &hosts])?;
    } else {
        run("gsettings", &["set", "org.gnome.system.proxy", "mode", "none"])?;
    }
    Ok(())
}

pub fn set_auto_run(enable: bool, exe: &std::path::Path) -> Result<(), String> {
    if cfg!(windows) {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if enable {
            run("reg", &["add", key, "/v", "noahs-ark", "/t", "REG_SZ", "/d", &exe.display().to_string(), "/f"])?;
        } else {
            let _ = run("reg", &["delete", key, "/v", "noahs-ark", "/f"]);
        }
        return Ok(());
    }
    let home = crate::paths::home_dir();
    let dir = home.join(".config").join("autostart");
    let file = dir.join("noahs-ark.desktop");
    if enable {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=Noah's Ark\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::write(file, desktop).map_err(|error| error.to_string())?;
    } else if file.exists() {
        std::fs::remove_file(file).map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub fn auto_run_enabled() -> bool {
    if cfg!(windows) {
        return run(
            "reg",
            &["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "noahs-ark"],
        )
        .is_ok();
    }
    crate::paths::home_dir().join(".config").join("autostart").join("noahs-ark.desktop").exists()
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program).args(args).output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}
