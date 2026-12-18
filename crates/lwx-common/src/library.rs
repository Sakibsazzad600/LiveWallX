//! Wallpaper library: scans the user's folders and understands
//! Wallpaper Engine workshop folders (`project.json`) as well as loose files.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Video,
    Image,
    Web,
    /// Made with the LiveWallX editor (`scene.lwx.json`).
    Scene,
    /// Wallpaper Engine scene (`scene.pkg` / `scene.json`).
    WeScene,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Image => "Image",
            Kind::Web => "Web",
            Kind::Scene => "Creation",
            Kind::WeScene => "Scene",
        }
    }
}

/// One wallpaper in the library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wallpaper {
    /// Stable id: the wallpaper folder (workshop items) or file path.
    pub id: String,
    pub title: String,
    pub kind: Kind,
    /// The file that is played: video/image file, index.html, or scene json.
    pub file: PathBuf,
    pub preview: Option<PathBuf>,
    pub tags: Vec<String>,
    pub description: String,
    pub content_rating: String,
    pub workshop_id: Option<String>,
    /// Raw `general.properties` from project.json (Wallpaper Engine user properties).
    pub properties: Vec<Property>,
    /// File size of the main file in bytes (0 for web).
    pub size: u64,
    /// Modified time (unix seconds) used for "newest" sorting.
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Property {
    pub key: String,
    /// color, slider, bool, combo, textinput, file, directory, text, group
    pub kind: String,
    pub label: String,
    pub order: i64,
    pub value: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub precision: Option<u32>,
    /// combo options: (label, value)
    pub options: Vec<(String, Value)>,
    /// Wallpaper Engine "condition" expression (shown only when true). Kept for reference.
    pub condition: Option<String>,
}

/// Result of a scan, including what was skipped and why.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanResult {
    pub wallpapers: Vec<Wallpaper>,
    /// Workshop items we can't play (scene .pkg / application .exe).
    pub unsupported: Vec<(PathBuf, String)>,
}

pub const VIDEO_EXT: &[&str] = &[
    "mp4", "webm", "mkv", "avi", "mov", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "ogv",
];
pub const IMAGE_EXT: &[&str] = &["gif", "jpg", "jpeg", "png", "bmp", "webp", "jfif", "avif"];
const PREVIEW_NAMES: &[&str] = &[
    "preview.gif", "preview.jpg", "preview.jpeg", "preview.png", "preview.webp", "thumbnail.jpg",
    "thumbnail.png",
];

const MAX_DEPTH: usize = 4;

pub fn ext_of(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn kind_of_file(p: &Path) -> Option<Kind> {
    let e = ext_of(p);
    if VIDEO_EXT.contains(&e.as_str()) {
        Some(Kind::Video)
    } else if e == "gif" {
        // Animated GIFs are played by the video engine.
        Some(Kind::Video)
    } else if IMAGE_EXT.contains(&e.as_str()) {
        Some(Kind::Image)
    } else if e == "html" || e == "htm" {
        Some(Kind::Web)
    } else {
        None
    }
}

fn mtime_and_size(p: &Path) -> (u64, u64) {
    match std::fs::metadata(p) {
        Ok(m) => {
            let t = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (t, if m.is_file() { m.len() } else { 0 })
        }
        Err(_) => (0, 0),
    }
}

/// Scan all library folders.
pub fn scan(folders: &[PathBuf]) -> ScanResult {
    let mut out = ScanResult::default();
    for f in folders {
        scan_dir(f, 0, &mut out);
    }
    // Always include the default Wallpapers folder and the editor creations.
    for extra in [crate::paths::wallpapers_dir(), crate::paths::creations_dir()] {
        if extra.is_dir() && !folders.iter().any(|f| f == &extra) {
            scan_dir(&extra, 0, &mut out);
        }
    }
    out.wallpapers
        .sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    out.wallpapers.dedup_by(|a, b| a.id == b.id);
    out
}

fn scan_dir(dir: &Path, depth: usize, out: &mut ScanResult) {
    if depth > MAX_DEPTH {
        return;
    }
    // A wallpaper folder: project.json (Wallpaper Engine) or scene.lwx.json (our editor).
    let project = dir.join("project.json");
    if project.is_file() {
        match parse_project(dir, &project) {
            Ok(Some(w)) => out.wallpapers.push(w),
            Ok(None) => {}
            Err(reason) => out.unsupported.push((dir.to_path_buf(), reason)),
        }
        return;
    }
    let scene = dir.join(crate::library::SCENE_FILE);
    if scene.is_file() {
        if let Some(w) = scene_wallpaper(dir, &scene) {
            out.wallpapers.push(w);
        }
        return;
    }
    // A plain web wallpaper folder (index.html without project.json).
    let index = dir.join("index.html");
    if depth > 0 && index.is_file() {
        let (modified, _) = mtime_and_size(&index);
        out.wallpapers.push(Wallpaper {
            id: path_id(dir),
            title: folder_title(dir),
            kind: Kind::Web,
            file: index,
            preview: find_preview(dir, None),
            tags: vec![],
            description: String::new(),
            content_rating: String::new(),
            workshop_id: None,
            properties: vec![],
            size: 0,
            modified,
        });
        return;
    }

    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with('.') {
                continue;
            }
            scan_dir(&p, depth + 1, out);
        } else if let Some(kind) = kind_of_file(&p) {
            if kind == Kind::Web {
                continue; // loose html files are not wallpapers by themselves
            }
            // Skip preview images that belong to a folder.
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if PREVIEW_NAMES.contains(&fname.as_str()) {
                continue;
            }
            let (modified, size) = mtime_and_size(&p);
            out.wallpapers.push(Wallpaper {
                id: path_id(&p),
                title: p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Wallpaper")
                    .to_string(),
                kind,
                preview: if kind == Kind::Image { Some(p.clone()) } else { None },
                file: p,
                tags: vec![],
                description: String::new(),
                content_rating: String::new(),
                workshop_id: None,
                properties: vec![],
                size,
                modified,
            });
        }
    }
}

pub const SCENE_FILE: &str = "scene.lwx.json";

fn scene_wallpaper(dir: &Path, scene: &Path) -> Option<Wallpaper> {
    let text = std::fs::read_to_string(scene).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let (modified, _) = mtime_and_size(scene);
    Some(Wallpaper {
        id: path_id(dir),
        title: v
            .get("title")
            .and_then(|t| t.as_str())
            .map(String::from)
            .unwrap_or_else(|| folder_title(dir)),
        kind: Kind::Scene,
        file: scene.to_path_buf(),
        preview: find_preview(dir, None),
        tags: vec!["LiveWallX".into()],
        description: String::new(),
        content_rating: String::new(),
        workshop_id: None,
        properties: vec![],
        size: 0,
        modified,
    })
}

fn folder_title(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Wallpaper")
        .to_string()
}

pub fn path_id(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn find_preview(dir: &Path, named: Option<&str>) -> Option<PathBuf> {
    if let Some(n) = named {
        let p = dir.join(n);
        if p.is_file() {
            return Some(p);
        }
    }
    PREVIEW_NAMES.iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// Parse a Wallpaper Engine project.json.
/// Ok(None) = nothing to show, Err(reason) = unsupported type.
pub fn parse_project(dir: &Path, project: &Path) -> Result<Option<Wallpaper>, String> {
    let text = std::fs::read_to_string(project).map_err(|e| e.to_string())?;
    // Some project.json files have a UTF-8 BOM.
    let text = text.trim_start_matches('\u{feff}');
    let v: Value = serde_json::from_str(text).map_err(|e| format!("bad project.json: {e}"))?;

    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file_name = v.get("file").and_then(|f| f.as_str()).unwrap_or("");
    let file = dir.join(file_name);

    let kind = match ty.as_str() {
        "video" => Kind::Video,
        "web" => Kind::Web,
        "scene" => {
            let pkg = dir.join("scene.pkg");
            let json = dir.join("scene.json");
            if !pkg.is_file() && !json.is_file() {
                return Err("scene.pkg is missing".into());
            }
            Kind::WeScene
        }
        "application" => return Err("Application (.exe) wallpapers are not supported".into()),
        _ => match kind_of_file(&file) {
            Some(k) => k,
            None => return Err(format!("unknown wallpaper type '{ty}'")),
        },
    };
    let file = if kind == Kind::WeScene {
        if dir.join("scene.pkg").is_file() { dir.join("scene.pkg") } else { dir.join("scene.json") }
    } else if file_name.is_empty() || !file.is_file() {
        // Try to recover: first playable file in the folder.
        let want: &[&str] = match kind {
            Kind::Web => &["html", "htm"],
            _ => VIDEO_EXT,
        };
        let found = std::fs::read_dir(dir).ok().and_then(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .find(|p| want.contains(&ext_of(p).as_str()))
        });
        match found {
            Some(f) => f,
            None => return Err("main file is missing".into()),
        }
    } else {
        file
    };

    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let tags = v
        .get("tags")
        .and_then(|t| t.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let workshop_id = v.get("workshopid").and_then(|w| match w {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    });
    let preview_name = v.get("preview").and_then(|p| p.as_str());
    let (modified, size) = mtime_and_size(&file);
    let mut title = s("title");
    if title.is_empty() {
        title = folder_title(dir);
    }

    Ok(Some(Wallpaper {
        id: path_id(dir),
        title,
        kind,
        file,
        preview: find_preview(dir, preview_name),
        tags,
        description: s("description"),
        content_rating: s("contentrating"),
        workshop_id,
        properties: parse_properties(&v),
        size,
        modified,
    }))
}

fn parse_properties(v: &Value) -> Vec<Property> {
    let Some(props) = v
        .get("general")
        .and_then(|g| g.get("properties"))
        .and_then(|p| p.as_object())
    else {
        return vec![];
    };
    let mut out: Vec<Property> = props
        .iter()
        .map(|(key, p)| {
            let f = |k: &str| p.get(k).and_then(|x| x.as_f64());
            let options = p
                .get("options")
                .and_then(|o| o.as_array())
                .map(|a| {
                    a.iter()
                        .map(|o| {
                            (
                                o.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string(),
                                o.get("value").cloned().unwrap_or(Value::Null),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let raw_label = p.get("text").and_then(|t| t.as_str()).unwrap_or(key);
            Property {
                key: key.clone(),
                kind: p
                    .get("type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("text")
                    .to_ascii_lowercase(),
                label: pretty_label(raw_label, key),
                order: p.get("order").and_then(|o| o.as_i64()).unwrap_or(0),
                value: p.get("value").cloned().unwrap_or(Value::Null),
                min: f("min"),
                max: f("max"),
                step: f("step"),
                precision: p.get("precision").and_then(|x| x.as_u64()).map(|x| x as u32),
                options,
                condition: p.get("condition").and_then(|c| c.as_str()).map(String::from),
            }
        })
        .collect();
    out.sort_by_key(|p| p.order);
    out
}

/// Wallpaper Engine uses translation keys like `ui_browse_properties_scheme_color`
/// and sometimes HTML in labels. Make them readable.
fn pretty_label(raw: &str, key: &str) -> String {
    if raw == "ui_browse_properties_scheme_color" {
        return "Scheme color".into();
    }
    if let Some(rest) = raw.strip_prefix("ui_browse_properties_") {
        return capitalize(&rest.replace('_', " "));
    }
    let stripped = strip_html(raw);
    if stripped.trim().is_empty() {
        capitalize(&key.replace('_', " "))
    } else {
        stripped
    }
}

fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").trim().to_string()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Build the object Wallpaper Engine passes to `applyUserProperties`:
/// `{ key: { value: ... }, ... }` with user overrides applied on top of defaults.
pub fn effective_properties(
    w: &Wallpaper,
    overrides: &serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    for p in &w.properties {
        if p.kind == "group" || p.kind == "text" {
            continue;
        }
        let val = overrides.get(&p.key).cloned().unwrap_or_else(|| p.value.clone());
        let mut o = serde_json::Map::new();
        o.insert("value".into(), val);
        o.insert("type".into(), Value::String(p.kind.clone()));
        m.insert(p.key.clone(), Value::Object(o));
    }
    m
}

/// Find a wallpaper by id in a list.
pub fn find<'a>(list: &'a [Wallpaper], id: &str) -> Option<&'a Wallpaper> {
    list.iter().find(|w| w.id == id)
}

/// Load a single wallpaper by id (path) without scanning everything.
pub fn load_one(id: &str) -> Option<Wallpaper> {
    let p = PathBuf::from(id);
    if p.is_dir() {
        let mut r = ScanResult::default();
        scan_dir(&p, 0, &mut r);
        // scan_dir at depth 0 on a plain web folder doesn't create an item; handle it.
        if r.wallpapers.is_empty() && p.join("index.html").is_file() {
            scan_dir(&p, 1, &mut r);
        }
        r.wallpapers.into_iter().find(|w| w.id == id)
    } else if p.is_file() {
        let kind = kind_of_file(&p)?;
        let (modified, size) = mtime_and_size(&p);
        Some(Wallpaper {
            id: id.to_string(),
            title: p.file_stem()?.to_string_lossy().to_string(),
            kind,
            preview: if kind == Kind::Image { Some(p.clone()) } else { None },
            file: p,
            tags: vec![],
            description: String::new(),
            content_rating: String::new(),
            workshop_id: None,
            properties: vec![],
            size,
            modified,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_workshop_and_loose_files() {
        let root = std::env::temp_dir().join(format!("lwx-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = root.join("431960").join("123456");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("clip.mp4"), b"x").unwrap();
        std::fs::write(ws.join("preview.gif"), b"x").unwrap();
        std::fs::write(
            ws.join("project.json"),
            "\u{feff}{\"title\":\"Rain City\",\"type\":\"Video\",\"file\":\"clip.mp4\",\"preview\":\"preview.gif\",\"workshopid\":123456,\
             \"general\":{\"properties\":{\"schemecolor\":{\"order\":0,\"text\":\"ui_browse_properties_scheme_color\",\"type\":\"color\",\"value\":\"0 0 0\"},\
             \"speed\":{\"order\":1,\"text\":\"<b>Speed</b>\",\"type\":\"slider\",\"min\":0,\"max\":10,\"value\":5}}}}",
        )
        .unwrap();
        let scene = root.join("431960").join("999");
        std::fs::create_dir_all(&scene).unwrap();
        std::fs::write(scene.join("project.json"), r#"{"title":"S","type":"scene","file":"scene.json"}"#).unwrap();
        std::fs::write(scene.join("scene.pkg"), b"PKG").unwrap();
        let app = root.join("431960").join("1000");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("project.json"), r#"{"title":"A","type":"application","file":"a.exe"}"#).unwrap();
        let web = root.join("web1");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("index.html"), "<html></html>").unwrap();
        std::fs::write(root.join("loop.webm"), b"x").unwrap();

        let r = scan(&[root.clone()]);
        let titles: Vec<_> = r.wallpapers.iter().map(|w| (w.title.as_str(), w.kind)).collect();
        assert!(titles.contains(&("Rain City", Kind::Video)), "{titles:?}");
        assert!(titles.contains(&("web1", Kind::Web)));
        assert!(titles.contains(&("loop", Kind::Video)));
        assert!(titles.contains(&("S", Kind::WeScene)));
        assert_eq!(r.unsupported.len(), 1);
        let rain = r.wallpapers.iter().find(|w| w.title == "Rain City").unwrap();
        assert_eq!(rain.workshop_id.as_deref(), Some("123456"));
        assert_eq!(rain.properties[0].label, "Scheme color");
        assert_eq!(rain.properties[1].label, "Speed");
        assert!(load_one(&rain.id).is_some());
        assert!(load_one(&web.to_string_lossy()).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }
}
