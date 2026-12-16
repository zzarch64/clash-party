use std::path::PathBuf;

pub fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn app_data_dir() -> PathBuf {
    if cfg!(windows) {
        return std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home_dir().join("AppData").join("Roaming"));
    }
    if cfg!(target_os = "macos") {
        return home_dir().join("Library").join("Application Support");
    }
    std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home_dir().join(".config"))
}

/// Windows packaged builds keep user data beside the executable. A PORTABLE
/// marker selects the same layout for every other build. Nothing here asks
/// for administrator rights.
pub fn data_dir(exe: &std::path::Path, packaged: bool) -> PathBuf {
    let exe_dir = exe.parent().unwrap_or_else(|| std::path::Path::new("."));
    let portable = (cfg!(windows) && packaged) || exe_dir.join("PORTABLE").exists();
    if portable {
        return exe_dir.join("data");
    }
    app_data_dir().join(if packaged { "noahs-ark" } else { "noahs-ark-dev" })
}

pub fn node_binary(exe_dir: &std::path::Path) -> PathBuf {
    let bundled = if cfg!(windows) {
        exe_dir.join("node.exe")
    } else {
        exe_dir.join("node")
    };
    if bundled.exists() {
        bundled
    } else {
        PathBuf::from(if cfg!(windows) { "node.exe" } else { "node" })
    }
}
