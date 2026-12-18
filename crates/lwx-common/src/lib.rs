//! Shared code for LiveWallX: configuration, wallpaper library scanning,
//! Wallpaper Engine `project.json` parsing and the engine <-> studio protocol.

pub mod config;
pub mod ipc;
pub mod library;
pub mod paths;
pub mod scene;
pub mod state;

pub const APP_NAME: &str = "LiveWallX";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Write a file atomically (write to a temp file, then rename over the target)
/// so the engine never reads a half-written config.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
