use std::path::PathBuf;

/// `%APPDATA%\LiveWallX`
pub fn app_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(crate::APP_NAME)
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

/// Live state written by the engine (monitors, what is playing, paused or not).
pub fn state_path() -> PathBuf {
    app_dir().join("state.json")
}

pub fn log_path() -> PathBuf {
    app_dir().join("engine.log")
}

/// The default place to put downloaded wallpapers (always in the library):
/// `Documents\LiveWallX\Wallpapers`.
pub fn wallpapers_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(crate::APP_NAME)
        .join("Wallpapers")
}

/// Folder where Studio saves wallpapers made in the editor.
pub fn creations_dir() -> PathBuf {
    app_dir().join("Creations")
}

/// Directory that contains the running executable (where libmpv-2.dll lives).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}
