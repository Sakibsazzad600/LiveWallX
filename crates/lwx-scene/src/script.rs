//! SceneScript support types. The JavaScript engine itself lives in `js.rs`.

use crate::render::SceneRenderer;
use crate::gpu::Gl;
use serde_json::Value;

/// "Now playing" information from Windows (for media widgets in wallpapers).
#[derive(Clone, Default, Debug)]
pub struct Media {
    pub enabled: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub position: f64,
    pub duration: f64,
    /// Album art as an encoded image (PNG/JPEG).
    pub thumbnail: Option<std::sync::Arc<Vec<u8>>>,
    /// Bumps whenever any of the above changes.
    pub revision: u64,
}

/// A sound layer of the scene (the host plays it).
#[derive(Clone, Debug)]
pub struct SoundInfo {
    pub files: Vec<String>,
    pub volume: f32,
    pub looping: bool,
    pub random: bool,
    pub silent_start: bool,
}

impl SoundInfo {
    pub fn from_json(s: &Value, o: &Value) -> SoundInfo {
        let files = s.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let mode = o.get("playbackmode").and_then(|m| m.as_str()).unwrap_or("loop");
        SoundInfo {
            files,
            volume: o.get("volume").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            looping: mode != "single",
            random: mode == "random",
            silent_start: o.get("startsilent").and_then(|v| v.as_bool()).unwrap_or(false),
        }
    }
}

/// Fraction of the local day (0 = midnight, 0.5 = noon).
pub fn day_fraction() -> f32 {
    local_seconds() as f32 / 86400.0
}

/// Seconds since local midnight. The host can set the UTC offset once.
pub fn local_seconds() -> f64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let off = UTC_OFFSET.load(std::sync::atomic::Ordering::Relaxed) as f64;
    (now + off).rem_euclid(86400.0)
}

/// Local time zone offset in seconds (set by the host; JS Date uses the OS directly).
pub static UTC_OFFSET: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Runs the wallpaper's SceneScripts.
pub struct ScriptHost {
    pub(crate) inner: crate::js::Js,
}

impl ScriptHost {
    pub fn new(r: &mut SceneRenderer) -> Option<ScriptHost> {
        crate::js::Js::new(r).map(|inner| ScriptHost { inner })
    }

    pub fn update(&mut self, r: &mut SceneRenderer, gl: &Gl, inp: &crate::render::Inputs, dt: f32) {
        self.inner.update(r, gl, inp, dt);
    }
}
