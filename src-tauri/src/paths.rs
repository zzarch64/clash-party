use std::path::{Path, PathBuf};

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
/// marker selects the same layout for every other build.
pub fn data_dir(exe: &Path, packaged: bool) -> PathBuf {
    let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let portable = (cfg!(windows) && packaged) || exe_dir.join("PORTABLE").exists();
    if portable {
        return exe_dir.join("data");
    }
    app_data_dir().join(if packaged { "noahs-ark" } else { "noahs-ark-dev" })
}

pub fn bundled_dir(exe: &Path) -> PathBuf {
    let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let beside = exe_dir.join("resources");
    if beside.join("sidecar").exists() || beside.join("files").exists() {
        return beside;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../extra")
}

pub fn core_binary(exe: &Path, name: &str) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    bundled_dir(exe).join("sidecar").join(file)
}

pub fn geodata_dir(exe: &Path) -> PathBuf {
    bundled_dir(exe).join("files")
}
