/// The version. `rook/package` adds the commit it built from.
pub const VERSION: &str = match option_env!("ROOK_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// The running Rook's version, as shown in the window.
#[tauri::command]
pub fn app_version() -> &'static str {
    VERSION
}
