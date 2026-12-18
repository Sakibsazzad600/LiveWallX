//! Text layers: rasterized with the font from the wallpaper (or a system font)
//! into a texture, then drawn like an image (effects work on text too).

use crate::gpu::{self, Gl, TexRef};
use crate::render::SceneRenderer;
use crate::util::{self, UserProps};
use fontdue::layout::{CoordinateSystem, Layout, LayoutSettings, TextStyle};
use serde_json::Value;
use std::rc::Rc;

/// Wallpaper Engine renders text at 4 scene units per point.
const UNITS_PER_POINT: f32 = 4.0;

pub struct TextLayer {
    font: Option<fontdue::Font>,
    pub text: String,
    point: f32,
    padding: f32,
    align: String,
    background: Option<[u8; 4]>,
    /// Raster pixels per scene unit (smaller than 1 when the scene is shown smaller).
    ratio: f32,
    tex: Option<TexRef>,
    dirty: bool,
    size: [f32; 2],
    max_width: Option<f32>,
}

fn load_font(r: &SceneRenderer, name: &str) -> Option<fontdue::Font> {
    let settings = fontdue::FontSettings::default();
    if let Some(b) = r.assets.read(name) {
        if let Ok(f) = fontdue::Font::from_bytes(b, settings) {
            return Some(f);
        }
    }
    // System fonts: "systemfont_arial" etc., or a sensible default.
    let dir = r.opts.fonts_dir.clone()?;
    let lower = name.to_ascii_lowercase();
    let mut candidates: Vec<String> = vec![];
    if let Some(s) = lower.strip_prefix("systemfont_") {
        candidates.push(format!("{s}.ttf"));
        candidates.push(format!("{s}.otf"));
    }
    candidates.extend(["segoeui.ttf", "arial.ttf", "DejaVuSans.ttf", "dejavu/DejaVuSans.ttf", "truetype/dejavu/DejaVuSans.ttf"].map(String::from));
    for c in candidates {
        if let Ok(b) = std::fs::read(dir.join(&c)) {
            if let Ok(f) = fontdue::Font::from_bytes(b, settings) {
                return Some(f);
            }
        }
    }
    None
}

impl TextLayer {
    pub fn new(r: &mut SceneRenderer, _gl: &Gl, o: &Value) -> Result<TextLayer, String> {
        let user: UserProps = r.opts.user.clone();
        let font_name = o.get("font").and_then(|f| f.as_str()).unwrap_or("");
        let font = load_font(r, font_name);
        if font.is_none() {
            r.warn(format!("font not found: {font_name}"));
        }
        let text = util::string(o.get("text"), &user).unwrap_or_default();
        let scale = util::vecn::<3>(o.get("scale"), &user, [1.0; 3]);
        let ratio = (r.px_per_unit * scale[0].abs().max(scale[1].abs())).clamp(0.05, 1.0);
        let background = if util::boolean(o.get("opaquebackground"), &user, false) {
            let c = util::vecn::<3>(o.get("backgroundcolor"), &user, [0.0; 3]);
            Some([(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255])
        } else {
            None
        };
        let max_width = if util::boolean(o.get("limitwidth"), &user, false) { Some(util::num(o.get("maxwidth"), &user, 500.0)) } else { None };
        let mut t = TextLayer {
            font,
            text,
            point: util::num(o.get("pointsize"), &user, 32.0),
            padding: util::num(o.get("padding"), &user, 32.0),
            align: o.get("horizontalalign").and_then(|a| a.as_str()).unwrap_or("center").to_string(),
            background,
            ratio,
            tex: None,
            dirty: true,
            size: [1.0, 1.0],
            max_width,
        };
        t.measure();
        Ok(t)
    }

    pub fn set_text(&mut self, s: &str) {
        if s != self.text {
            self.text = s.to_string();
            self.dirty = true;
        }
    }

    pub fn size(&self) -> [f32; 2] {
        self.size
    }

    pub fn texture(&self) -> Option<TexRef> {
        self.tex.clone()
    }

    fn layout(&self) -> Option<(Layout, f32, f32)> {
        let font = self.font.as_ref()?;
        let px = self.point * UNITS_PER_POINT * self.ratio;
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            max_width: self.max_width.map(|w| w * self.ratio),
            horizontal_align: match self.align.as_str() {
                "left" => fontdue::layout::HorizontalAlign::Left,
                "right" => fontdue::layout::HorizontalAlign::Right,
                _ => fontdue::layout::HorizontalAlign::Center,
            },
            ..Default::default()
        });
        layout.append(&[font], &TextStyle::new(&self.text, px, 0));
        let mut w: f32 = 1.0;
        for g in layout.glyphs() {
            w = w.max(g.x + g.width as f32);
        }
        let h = layout.height().max(px);
        Some((layout, w, h))
    }

    fn measure(&mut self) {
        let pad = self.padding * self.ratio;
        if let Some((_, w, h)) = self.layout() {
            self.size = [(w + pad * 2.0) / self.ratio, (h + pad * 2.0) / self.ratio];
        }
    }

    /// Re-rasterize when the text changed.
    pub fn refresh(&mut self, gl: &Gl) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Some((layout, lw, lh)) = self.layout() else { return };
        let font = self.font.as_ref().unwrap();
        let pad = (self.padding * self.ratio).round();
        let w = (lw + pad * 2.0).ceil().max(1.0) as usize;
        let h = (lh + pad * 2.0).ceil().max(1.0) as usize;
        let mut px = vec![0u8; w * h * 4];
        if let Some(bg) = self.background {
            for p in px.chunks_exact_mut(4) {
                p.copy_from_slice(&bg);
            }
        } else {
            for p in px.chunks_exact_mut(4) {
                p.copy_from_slice(&[255, 255, 255, 0]);
            }
        }
        // Center the laid out block (layout width may be smaller than lw for centered text).
        for g in layout.glyphs() {
            if g.width == 0 || g.height == 0 {
                continue;
            }
            let (m, bmp) = font.rasterize_config(g.key);
            let ox = (g.x + pad) as i32;
            let oy = (g.y + pad) as i32;
            for y in 0..m.height {
                for x in 0..m.width {
                    let (tx, ty) = (ox + x as i32, oy + y as i32);
                    if tx < 0 || ty < 0 || tx as usize >= w || ty as usize >= h {
                        continue;
                    }
                    let a = bmp[y * m.width + x];
                    let o = (ty as usize * w + tx as usize) * 4;
                    if self.background.is_some() {
                        let k = a as u32;
                        for c in 0..3 {
                            px[o + c] = ((px[o + c] as u32 * (255 - k) + 255 * k) / 255) as u8;
                        }
                    } else {
                        px[o + 3] = px[o + 3].max(a);
                    }
                }
            }
        }
        self.size = [w as f32 / self.ratio, h as f32 / self.ratio];
        self.tex = Some(Rc::new(gpu::upload_rgba(gl, w as u32, h as u32, &px, crate::tex::FLAG_CLAMP_UVS, false)));
    }
}
