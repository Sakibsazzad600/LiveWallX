//! User configuration, stored as JSON in `%APPDATA%\LiveWallX\config.json`.
//! Every field has a default so old config files keep loading after updates.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    /// Folders that hold the user's wallpaper collection.
    pub library_folders: Vec<PathBuf>,
    pub layout: Layout,
    /// What each monitor shows, keyed by monitor device name (e.g. `\\.\DISPLAY1`).
    /// The key `"*"` is used for Clone and Span layouts and as fallback.
    pub monitors: BTreeMap<String, Source>,
    pub general: General,
    pub performance: Performance,
    pub app_rules: Vec<AppRule>,
    pub playlists: Vec<Playlist>,
    pub profiles: Vec<Profile>,
    pub hotkeys: Hotkeys,
    /// Per-wallpaper overrides, keyed by wallpaper id (its path).
    pub wallpapers: BTreeMap<String, WallpaperSettings>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            library_folders: Vec::new(),
            layout: Layout::PerMonitor,
            monitors: BTreeMap::new(),
            general: General::default(),
            performance: Performance::default(),
            app_rules: Vec::new(),
            playlists: Vec::new(),
            profiles: Vec::new(),
            hotkeys: Hotkeys::default(),
            wallpapers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Each monitor has its own wallpaper.
    PerMonitor,
    /// Same wallpaper on every monitor (one player per monitor).
    Clone,
    /// One wallpaper stretched across all monitors (single player).
    Span,
}

/// What a monitor plays: a single wallpaper or a playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Source {
    Wallpaper(String),
    Playlist(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub start_with_windows: bool,
    /// Master volume 0..=100.
    pub volume: u8,
    pub muted: bool,
    /// Use GPU video decoding (much lower CPU/RAM). Leave on.
    pub hardware_decoding: bool,
    /// Faster, lower quality scaling. Good for laptops / weak GPUs.
    pub low_quality: bool,
    /// Hide desktop icons while LiveWallX runs.
    pub hide_desktop_icons: bool,
    /// Frame rate cap for web and scene wallpapers (videos play at their own rate).
    pub fps_limit: u32,
    /// Forward mouse movement/clicks on the desktop to interactive wallpapers.
    pub mouse_input: bool,
    /// Capture system audio for audio-reactive wallpapers.
    pub audio_capture: bool,
    /// Show the tray icon.
    pub tray_icon: bool,
    /// Texture resolution for scene wallpapers: "screen" (default), "full", "low".
    pub texture_quality: String,
    /// Keep big scene textures GPU-compressed (BC1/BC3): ~4-8x less VRAM.
    pub compress_textures: bool,
    /// How wallpapers are attached behind the icons: "auto", "legacy",
    /// "raised" (Windows 11 24H2+) or "raised_layered". Only change if nothing shows.
    pub desktop_mode: String,
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_with_windows: true,
            volume: 50,
            muted: true,
            hardware_decoding: true,
            low_quality: false,
            hide_desktop_icons: false,
            fps_limit: 30,
            mouse_input: true,
            audio_capture: true,
            tray_icon: true,
            texture_quality: "screen".into(),
            compress_textures: true,
            desktop_mode: "auto".into(),
        }
    }
}

/// What to do with wallpapers when something happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Keep running.
    Keep,
    /// Only mute audio.
    Mute,
    /// Freeze the current frame (instant resume, keeps memory).
    Pause,
    /// Unload the wallpaper completely (frees RAM/VRAM, shows a static frame).
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Performance {
    /// Another app is fullscreen (games, videos, presentations).
    pub on_fullscreen: Action,
    /// Another app is maximized on the same monitor.
    pub on_maximized: Action,
    /// Another app has focus (anything other than the desktop).
    pub on_other_focused: Action,
    /// Running on battery.
    pub on_battery: Action,
    /// Battery saver is on.
    pub on_battery_saver: Action,
    /// Workstation locked or connected through Remote Desktop.
    pub on_locked_or_remote: Action,
    /// Mute when another app is playing sound.
    pub mute_when_other_audio: bool,
    /// When paused for longer than this many minutes, stop (free memory). 0 = never.
    pub stop_after_paused_minutes: u32,
    /// Apply pause rules per monitor (only pause the monitor the game is on).
    pub per_monitor_pause: bool,
}

impl Default for Performance {
    fn default() -> Self {
        Self {
            on_fullscreen: Action::Pause,
            on_maximized: Action::Pause,
            on_other_focused: Action::Keep,
            on_battery: Action::Pause,
            on_battery_saver: Action::Stop,
            on_locked_or_remote: Action::Pause,
            mute_when_other_audio: true,
            stop_after_paused_minutes: 10,
            per_monitor_pause: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleCondition {
    /// The process is running at all.
    Running,
    /// The process owns the foreground window.
    Focused,
    /// The process is fullscreen.
    Fullscreen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRule {
    /// Executable name, e.g. `valorant.exe` (case-insensitive).
    pub process: String,
    pub condition: RuleCondition,
    pub action: Action,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistMode {
    /// Change every `interval_minutes`.
    Timer,
    /// Change when Windows starts / LiveWallX starts.
    OnStartup,
    /// Pick by time of day (see `time_slots`).
    TimeOfDay,
    /// Only change with the "next" button / hotkey.
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSlot {
    /// Minutes after midnight when this slot starts.
    pub start_minute: u32,
    pub wallpaper: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub name: String,
    pub items: Vec<String>,
    pub mode: PlaylistMode,
    pub interval_minutes: u32,
    pub shuffle: bool,
    pub time_slots: Vec<TimeSlot>,
    /// Short fade between items (milliseconds, 0 = cut).
    pub transition_ms: u32,
}

impl Default for Playlist {
    fn default() -> Self {
        Self {
            name: "Playlist".into(),
            items: Vec::new(),
            mode: PlaylistMode::Timer,
            interval_minutes: 30,
            shuffle: false,
            time_slots: Vec::new(),
            transition_ms: 500,
        }
    }
}

/// A saved setup: layout plus what each monitor shows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub layout: Layout,
    pub monitors: BTreeMap<String, Source>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub enabled: bool,
    pub next: String,
    pub previous: String,
    pub pause: String,
    pub mute: String,
    pub toggle_icons: String,
    pub open_studio: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            enabled: true,
            next: "Ctrl+Alt+Right".into(),
            previous: "Ctrl+Alt+Left".into(),
            pause: "Ctrl+Alt+P".into(),
            mute: "Ctrl+Alt+M".into(),
            toggle_icons: "Ctrl+Alt+H".into(),
            open_studio: "Ctrl+Alt+W".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Fill the screen, crop the overflow (default, like Wallpaper Engine "Cover").
    Fill,
    /// Show everything, letterbox.
    Fit,
    /// Stretch to the screen, ignore aspect ratio.
    Stretch,
    /// Original size, centered.
    Center,
}

/// Per-wallpaper settings the user can change in Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperSettings {
    /// Volume 0..=100 relative to the master volume.
    pub volume: u8,
    /// Playback speed (1.0 = normal).
    pub speed: f32,
    pub fit: Fit,
    /// -100..=100
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
    /// Horizontal / vertical alignment for Fill & Center (-1.0..=1.0).
    pub align_x: f32,
    pub align_y: f32,
    pub mirror: bool,
    /// User values for Wallpaper Engine properties (`general.properties`),
    /// keyed by property name. Missing keys use the wallpaper's default.
    pub properties: serde_json::Map<String, serde_json::Value>,
    pub favorite: bool,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            volume: 100,
            speed: 1.0,
            fit: Fit::Fill,
            brightness: 0,
            contrast: 0,
            saturation: 0,
            gamma: 0,
            align_x: 0.0,
            align_y: 0.0,
            mirror: false,
            properties: serde_json::Map::new(),
            favorite: false,
        }
    }
}

impl Config {
    pub fn load() -> Config {
        Self::load_from(&crate::paths::config_path())
    }

    pub fn load_from(path: &std::path::Path) -> Config {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                // Keep the broken file so the user doesn't lose it.
                let _ = std::fs::copy(path, path.with_extension("broken.json"));
                eprintln!("config parse error: {e}");
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::write_atomic(&crate::paths::config_path(), &data)
    }

    pub fn wallpaper_settings(&self, id: &str) -> WallpaperSettings {
        self.wallpapers.get(id).cloned().unwrap_or_default()
    }

    pub fn playlist(&self, name: &str) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.name == name)
    }

    /// Source for a monitor, honoring the layout and the `"*"` fallback.
    pub fn source_for(&self, monitor: &str) -> Option<&Source> {
        match self.layout {
            Layout::PerMonitor => self.monitors.get(monitor).or_else(|| self.monitors.get("*")),
            Layout::Clone | Layout::Span => self.monitors.get("*"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let mut c = Config::default();
        c.monitors.insert("*".into(), Source::Playlist("Chill".into()));
        let s = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back.monitors["*"], Source::Playlist("Chill".into()));
        // Partial files still load.
        let partial: Config = serde_json::from_str(r#"{"general":{"volume":10}}"#).unwrap();
        assert_eq!(partial.general.volume, 10);
        assert!(partial.general.hardware_decoding);
    }
}
