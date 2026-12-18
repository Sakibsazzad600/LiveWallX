//! Thumbnails: decoded on a background thread, cached on disk as small JPEGs,
//! uploaded as GPU textures only while visible. Keeps Studio's RAM low even
//! with thousands of wallpapers.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

pub const THUMB_W: u32 = 320;
pub const THUMB_H: u32 = 180;
const MAX_TEXTURES: usize = 160;

struct Loaded {
    key: String,
    image: Option<ColorImage>,
}

pub struct Thumbs {
    tx: Sender<(String, PathBuf)>,
    rx: Receiver<Loaded>,
    textures: HashMap<String, (TextureHandle, u64)>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    frame: u64,
}

impl Thumbs {
    pub fn new(ctx: &egui::Context) -> Thumbs {
        let (tx, job_rx) = channel::<(String, PathBuf)>();
        let (done_tx, rx) = channel::<Loaded>();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("thumbs".into())
            .spawn(move || {
                while let Ok((key, path)) = job_rx.recv() {
                    let image = load(&path);
                    if done_tx.send(Loaded { key, image }).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Thumbs { tx, rx, textures: HashMap::new(), pending: HashSet::new(), failed: HashSet::new(), frame: 0 }
    }

    /// Call once per frame.
    pub fn update(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        while let Ok(l) = self.rx.try_recv() {
            self.pending.remove(&l.key);
            match l.image {
                Some(img) => {
                    let tex = ctx.load_texture(&l.key, img, TextureOptions::LINEAR);
                    self.textures.insert(l.key, (tex, self.frame));
                }
                None => {
                    self.failed.insert(l.key);
                }
            }
        }
        // Forget textures that haven't been on screen for a while.
        if self.textures.len() > MAX_TEXTURES {
            let mut ages: Vec<(u64, String)> = self.textures.iter().map(|(k, (_, f))| (*f, k.clone())).collect();
            ages.sort();
            let drop_n = self.textures.len() - MAX_TEXTURES;
            for (_, k) in ages.into_iter().take(drop_n) {
                self.textures.remove(&k);
            }
        }
    }

    /// Texture for an image file, requesting it if needed.
    pub fn get(&mut self, path: &Path) -> Option<TextureHandle> {
        let key = path.to_string_lossy().to_string();
        if let Some((t, f)) = self.textures.get_mut(&key) {
            *f = self.frame;
            return Some(t.clone());
        }
        if !self.pending.contains(&key) && !self.failed.contains(&key) {
            self.pending.insert(key.clone());
            let _ = self.tx.send((key, path.to_path_buf()));
        }
        None
    }
}

fn cache_path(path: &Path) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    if let Ok(m) = std::fs::metadata(path) {
        m.len().hash(&mut h);
        if let Ok(t) = m.modified() {
            t.hash(&mut h);
        }
    }
    lwx_common::paths::app_dir().join("thumbs").join(format!("{:016x}.jpg", h.finish()))
}

fn load(path: &Path) -> Option<ColorImage> {
    let cached = cache_path(path);
    if let Ok(img) = image::open(&cached) {
        return Some(to_color(img));
    }
    let img = image::open(path).ok()?;
    let thumb = img.resize(THUMB_W, THUMB_H * 2, image::imageops::FilterType::Triangle);
    if let Some(dir) = cached.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = thumb.to_rgb8().save(&cached);
    Some(to_color(thumb))
}

fn to_color(img: image::DynamicImage) -> ColorImage {
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
}
