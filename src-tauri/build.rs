fn main() {
    // asInvoker: the portable Windows executable must not request UAC elevation.
    tauri_build::try_build(
        tauri_build::Attributes::new().windows_attributes(
            tauri_build::WindowsAttributes::new()
                .app_manifest(include_str!("windows-app-manifest.xml")),
        ),
    )
    .expect("failed to build the Noah's Ark desktop shell")
}
