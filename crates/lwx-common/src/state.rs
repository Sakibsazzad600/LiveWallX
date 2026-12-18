//! Live engine state, written by the engine to `state.json` so Studio can show
//! the monitors and what is currently playing.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineState {
    pub running: bool,
    pub pid: u32,
    pub version: String,
    pub monitors: Vec<MonitorState>,
    pub paused_by_user: bool,
    pub muted: bool,
    pub icons_hidden: bool,
    /// Human readable reason when wallpapers are paused automatically.
    pub auto_pause_reason: Option<String>,
    /// Set when libmpv could not be loaded.
    pub mpv_missing: bool,
    /// Last error to show in Studio.
    pub last_error: Option<String>,
    /// Desktop attach method that worked ("workerw", "progman-24h2", ...).
    pub desktop_mode: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorState {
    /// Device name, e.g. `\\.\DISPLAY1`.
    pub id: String,
    /// 1-based number shown to the user.
    pub index: usize,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Wallpaper id playing now.
    pub wallpaper: Option<String>,
    pub title: Option<String>,
    /// "playing", "paused", "stopped", "muted"
    pub status: String,
}

impl EngineState {
    pub fn load() -> Option<EngineState> {
        let b = std::fs::read(crate::paths::state_path()).ok()?;
        serde_json::from_slice(&b).ok()
    }
    pub fn save(&self) {
        if let Ok(d) = serde_json::to_vec_pretty(self) {
            let _ = crate::write_atomic(&crate::paths::state_path(), &d);
        }
    }
}
