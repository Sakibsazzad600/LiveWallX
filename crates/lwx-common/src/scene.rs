//! LiveWallX scene format (`scene.lwx.json`), made in the Studio editor and
//! played by the scene runtime (runtime/scene/scene.js) in the engine.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub version: u32,
    pub title: String,
    pub background: String,
    pub layers: Vec<Layer>,
}

impl Default for Scene {
    fn default() -> Self {
        Scene { version: 1, title: "New scene".into(), background: "#0b0d17".into(), layers: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerType {
    Image,
    Video,
    Text,
    Clock,
    Particles,
    AudioBars,
}

impl LayerType {
    pub fn label(self) -> &'static str {
        match self {
            LayerType::Image => "Image",
            LayerType::Video => "Video",
            LayerType::Text => "Text",
            LayerType::Clock => "Clock",
            LayerType::Particles => "Particles",
            LayerType::AudioBars => "Audio visualizer",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            LayerType::Image => "🖼",
            LayerType::Video => "🎬",
            LayerType::Text => "🔤",
            LayerType::Clock => "🕒",
            LayerType::Particles => "✨",
            LayerType::AudioBars => "🎵",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: LayerType,
    pub visible: bool,
    /// Center position, 0..1 of the screen.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// Degrees.
    pub rotation: f32,
    pub opacity: f32,
    /// normal, screen, multiply, lighter, overlay, soft-light, …
    pub blend: String,
    pub mirror: bool,

    // Image / video
    pub src: String,
    /// cover, contain, stretch, none
    pub fit: String,

    // Text / clock (size = font px) and media with fit "none" (size = factor)
    pub size: f32,
    pub text: String,
    pub font: String,
    pub weight: String,
    pub color: String,
    pub align: String,
    pub shadow: bool,
    pub format: String,
    pub date: bool,

    // Particles
    pub preset: String,
    pub count: u32,
    pub speed: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spread: Option<f32>,
    pub mouse_repel: bool,
    /// How strongly particles react to music (0..1).
    pub audio: f32,
    pub audio_band: String,

    // Audio bars
    pub bars: u32,
    pub height: f32,
    pub width: f32,
    pub style: String,
    pub radius: f32,

    pub effects: Effects,
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            name: "Layer".into(),
            kind: LayerType::Image,
            visible: true,
            x: 0.5,
            y: 0.5,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            blend: "normal".into(),
            mirror: false,
            src: String::new(),
            fit: "cover".into(),
            size: 1.0,
            text: String::new(),
            font: String::new(),
            weight: "600".into(),
            color: "#ffffff".into(),
            align: "center".into(),
            shadow: true,
            format: "HH:mm".into(),
            date: true,
            preset: "snow".into(),
            count: 150,
            speed: 1.0,
            direction: None,
            spread: None,
            mouse_repel: false,
            audio: 0.0,
            audio_band: "bass".into(),
            bars: 64,
            height: 0.25,
            width: 0.8,
            style: "bars".into(),
            radius: 0.12,
            effects: Effects::default(),
        }
    }
}

impl Layer {
    pub fn new(kind: LayerType) -> Layer {
        let mut l = Layer { kind, name: kind.label().into(), ..Default::default() };
        match kind {
            LayerType::Text => {
                l.text = "Hello".into();
                l.size = 72.0;
            }
            LayerType::Clock => {
                l.size = 96.0;
                l.y = 0.35;
            }
            LayerType::Particles => {}
            LayerType::AudioBars => {
                l.y = 0.92;
                l.color = "#7c5cff".into();
            }
            _ => {}
        }
        l
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Amount {
    pub amount: f32,
    pub speed: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Parallax {
    pub amount: f32,
    pub invert: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pulse {
    pub amount: f32,
    /// bass, mid, treble, all
    pub band: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Glow {
    pub amount: f32,
    pub color: String,
    pub audio: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hue {
    pub shift: f32,
    /// Degrees per second.
    pub cycle: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorAdjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spin {
    pub speed: f32,
}

/// Every effect is optional; a missing effect is off.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parallax: Option<Parallax>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shake: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sway: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub float: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breathe: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spin: Option<Spin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pulse: Option<Pulse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_opacity: Option<Pulse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur: Option<Amount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<Hue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorAdjust>,
}

impl Scene {
    pub fn load(dir: &Path) -> Option<Scene> {
        let b = std::fs::read(dir.join(crate::library::SCENE_FILE)).ok()?;
        serde_json::from_slice(&b).ok()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let d = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::write_atomic(&dir.join(crate::library::SCENE_FILE), &d)
    }
}

/// All scenes in the creations folder.
pub fn list_scenes() -> Vec<(PathBuf, String)> {
    let dir = crate::paths::creations_dir();
    let mut v: Vec<(PathBuf, String)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.join(crate::library::SCENE_FILE).is_file())
                .map(|p| {
                    let t = Scene::load(&p).map(|s| s.title).unwrap_or_default();
                    (p, t)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    v
}

/// Create a new scene folder with a unique name.
pub fn create_scene(title: &str) -> std::io::Result<PathBuf> {
    let base = crate::paths::creations_dir();
    std::fs::create_dir_all(&base)?;
    let slug: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_lowercase();
    let slug = if slug.is_empty() { "scene".to_string() } else { slug };
    let mut dir = base.join(&slug);
    let mut i = 2;
    while dir.exists() {
        dir = base.join(format!("{slug}-{i}"));
        i += 1;
    }
    std::fs::create_dir_all(dir.join("assets"))?;
    let scene = Scene { title: title.to_string(), ..Default::default() };
    scene.save(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scene_roundtrip() {
        let mut s = Scene::default();
        let mut l = Layer::new(LayerType::Particles);
        l.effects.parallax = Some(Parallax { amount: 0.02, invert: false });
        s.layers.push(l);
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains("\"type\":\"particles\""));
        assert!(!j.contains("\"shake\""));
        let back: Scene = serde_json::from_str(&j).unwrap();
        assert_eq!(back.layers[0].kind, LayerType::Particles);
    }
}
