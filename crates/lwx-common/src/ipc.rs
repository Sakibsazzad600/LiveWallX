//! Studio -> Engine commands. Sent as JSON inside a WM_COPYDATA message to the
//! engine's hidden window (class [`ENGINE_WINDOW_CLASS`]).

use crate::config::WallpaperSettings;
use serde::{Deserialize, Serialize};

pub const ENGINE_WINDOW_CLASS: &str = "LiveWallX.Engine.Ipc";
/// `dwData` marker of our WM_COPYDATA messages ("LWX1").
pub const COPYDATA_MAGIC: usize = 0x4C57_5831;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Config file changed: re-read and apply it.
    Reload,
    /// Next item of the playlist on a monitor (None = all monitors).
    Next { monitor: Option<String> },
    Previous { monitor: Option<String> },
    TogglePause,
    SetPaused { paused: bool },
    ToggleMute,
    ToggleIcons,
    /// Apply settings to a playing wallpaper right away without saving (live preview while editing).
    PreviewSettings { wallpaper: String, settings: WallpaperSettings },
    /// Ask the engine to write state.json now.
    RefreshState,
    Quit,
}

impl Command {
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    pub fn from_bytes(b: &[u8]) -> Option<Command> {
        serde_json::from_slice(b).ok()
    }
}
