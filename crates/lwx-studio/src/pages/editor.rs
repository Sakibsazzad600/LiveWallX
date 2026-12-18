//! Scene editor: build your own live wallpaper from layers (images, video,
//! text, clock, particles, audio visualizer) with effects (parallax, shake,
//! sway, spin, float, music pulse, water, blur, glow, hue, color).
//! Changes are saved automatically; a scene that is set as wallpaper updates
//! on the desktop within ~2 seconds (live preview).

use super::{card, section};
use crate::studio::Studio;
use crate::theme;
use eframe::egui::{self, Color32, RichText, Sense, Vec2, pos2};
use lwx_common::scene::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct EditorState {
    pub dir: Option<PathBuf>,
    pub scene: Scene,
    pub selected: Option<usize>,
    save_at: Option<Instant>,
    scenes: Option<(Instant, Vec<(PathBuf, String)>)>,
    new_title: String,
    drag_start: Option<(f32, f32)>,
}

impl EditorState {
    fn changed(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(400));
    }

    fn save(&mut self) {
        self.save_at = None;
        if let Some(d) = &self.dir {
            let _ = self.scene.save(d);
            make_preview(d, &self.scene);
        }
        self.scenes = None;
    }

    fn open(&mut self, dir: PathBuf) {
        if self.save_at.is_some() {
            self.save();
        }
        self.scene = Scene::load(&dir).unwrap_or_default();
        self.dir = Some(dir);
        self.selected = None;
    }

    fn scenes(&mut self) -> Vec<(PathBuf, String)> {
        if let Some((t, v)) = &self.scenes {
            if t.elapsed() < Duration::from_secs(3) {
                return v.clone();
            }
        }
        let v = list_scenes();
        self.scenes = Some((Instant::now(), v.clone()));
        v
    }
}

/// Use the first image layer as the library thumbnail.
fn make_preview(dir: &std::path::Path, scene: &Scene) {
    let Some(img) = scene.layers.iter().find(|l| l.kind == LayerType::Image && !l.src.is_empty()) else { return };
    let src = dir.join(&img.src);
    let out = dir.join("preview.jpg");
    let newer = match (std::fs::metadata(&src).and_then(|m| m.modified()), std::fs::metadata(&out).and_then(|m| m.modified())) {
        (Ok(a), Ok(b)) => a > b,
        _ => true,
    };
    if newer {
        if let Ok(i) = image::open(&src) {
            let _ = i.resize(640, 360, image::imageops::FilterType::Triangle).to_rgb8().save(&out);
        }
    }
}

pub fn show(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    if s.editor.save_at.is_some_and(|t| Instant::now() >= t) {
        s.editor.save();
    }
    top_bar(s, ui, ctx);
    if s.editor.dir.is_none() {
        start_screen(s, ui, ctx);
        return;
    }
    egui::Panel::right("layer_props")
        .resizable(true)
        .default_size(340.0)
        .size_range(300.0..=480.0)
        .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(10)))
        .show(ui, |ui| properties(s, ui));
    egui::Panel::left("layers")
        .resizable(false)
        .exact_size(220.0)
        .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(10)))
        .show(ui, |ui| layers_list(s, ui));
    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin::same(10))).show(ui, |ui| canvas(s, ui));
    ctx.request_repaint_after(Duration::from_millis(250));
}

fn top_bar(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Scene editor").size(20.0).strong());
        let scenes = s.editor.scenes();
        let cur = s.editor.dir.as_ref().map(|_| s.editor.scene.title.clone()).unwrap_or_else(|| "Open a scene…".into());
        egui::ComboBox::from_id_salt("scene_pick").selected_text(cur).width(220.0).show_ui(ui, |ui| {
            for (d, t) in scenes {
                if ui.selectable_label(s.editor.dir.as_ref() == Some(&d), &t).clicked() {
                    s.editor.open(d);
                }
            }
        });
        if ui.button("＋ New scene").clicked() {
            new_scene(s, ctx, "My scene");
        }
        if let Some(dir) = s.editor.dir.clone() {
            ui.separator();
            if ui.add(egui::Button::new("▶ Set as wallpaper").fill(theme::ACCENT)).clicked() {
                s.editor.save();
                ensure_library(s, ctx);
                s.apply_wallpaper(&dir.to_string_lossy(), None);
            }
            for m in s.engine.state.monitors.clone() {
                if ui.button(format!("Monitor {}", m.index)).clicked() {
                    s.editor.save();
                    ensure_library(s, ctx);
                    s.apply_wallpaper(&dir.to_string_lossy(), Some(m.id.clone()));
                }
            }
            if ui.button("📂").on_hover_text("Open scene folder").clicked() {
                crate::win::reveal(&dir);
            }
            if ui.button("🗑").on_hover_text("Delete scene").clicked() {
                let _ = std::fs::remove_dir_all(&dir);
                s.editor = EditorState::default();
                s.rescan(ctx);
            }
        }
    });
    ui.add_space(6.0);
}

fn ensure_library(s: &mut Studio, ctx: &egui::Context) {
    // Creations are always scanned; refresh so the scene shows in the Library.
    s.rescan(ctx);
}

fn new_scene(s: &mut Studio, ctx: &egui::Context, title: &str) {
    match create_scene(title) {
        Ok(d) => {
            s.editor.open(d);
            s.editor.scenes = None;
            s.rescan(ctx);
        }
        Err(e) => s.toast_err(format!("Couldn't create scene: {e}")),
    }
}

fn start_screen(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Make your own live wallpaper").size(22.0).strong());
        ui.label(RichText::new("Stack images, videos, text, a clock, particles and a music visualizer, then add effects.").color(theme::MUTED));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 360.0).max(0.0) / 2.0);
            ui.add(egui::TextEdit::singleline(&mut s.editor.new_title).hint_text("Scene name").desired_width(220.0));
            if ui.add(egui::Button::new("Create").fill(theme::ACCENT)).clicked() {
                let t = if s.editor.new_title.trim().is_empty() { "My scene".to_string() } else { s.editor.new_title.trim().to_string() };
                new_scene(s, ctx, &t);
                s.editor.new_title.clear();
            }
        });
        ui.add_space(16.0);
        ui.label(RichText::new("Quick start templates").strong());
        ui.horizontal_wrapped(|ui| {
            for (name, preset) in [("❄ Snowy night", "snow"), ("🌧 Rain", "rain"), ("✨ Fireflies", "fireflies"), ("🌸 Sakura", "sakura"), ("🔥 Embers", "embers"), ("🌌 Starfield", "stars")] {
                if ui.button(name).clicked() {
                    new_scene(s, ctx, name.split_once(' ').map(|x| x.1).unwrap_or(name));
                    let mut p = Layer::new(LayerType::Particles);
                    p.preset = preset.into();
                    p.name = format!("{} particles", preset);
                    p.count = if preset == "rain" { 500 } else { 180 };
                    let mut c = Layer::new(LayerType::Clock);
                    c.effects.parallax = Some(Parallax { amount: 0.01, invert: false });
                    s.editor.scene.layers = vec![p, c];
                    s.editor.changed();
                }
            }
        });
    });
}

fn layers_list(s: &mut Studio, ui: &mut egui::Ui) {
    let ed = &mut s.editor;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Layers").strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_button("＋ Add", |ui| {
                for k in [LayerType::Image, LayerType::Video, LayerType::Text, LayerType::Clock, LayerType::Particles, LayerType::AudioBars] {
                    if ui.button(format!("{} {}", k.icon(), k.label())).clicked() {
                        let mut l = Layer::new(k);
                        if matches!(k, LayerType::Image | LayerType::Video) {
                            if let Some(src) = pick_asset(ed, k) {
                                l.name = src.rsplit('/').next().unwrap_or("Media").to_string();
                                l.src = src;
                            }
                        }
                        ed.scene.layers.push(l);
                        ed.selected = Some(ed.scene.layers.len() - 1);
                        ed.changed();
                        ui.close();
                    }
                }
            });
        });
    });
    ui.label(RichText::new("Top of the list is drawn on top.").color(theme::MUTED).size(11.0));
    ui.add_space(4.0);
    let n = ed.scene.layers.len();
    let mut op: Option<(usize, &str)> = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for idx in (0..n).rev() {
            let l = &ed.scene.layers[idx];
            ui.horizontal(|ui| {
                let eye = if l.visible { "👁" } else { "—" };
                if ui.small_button(eye).clicked() {
                    op = Some((idx, "eye"));
                }
                let label = format!("{} {}", l.kind.icon(), l.name);
                if ui.add(egui::Button::selectable(ed.selected == Some(idx), label).min_size(Vec2::new(150.0, 24.0))).clicked() {
                    ed.selected = Some(idx);
                }
            });
        }
    });
    if let Some(sel) = ed.selected.filter(|&i| i < n) {
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("▲").on_hover_text("Move up").clicked() {
                op = Some((sel, "up"));
            }
            if ui.button("▼").on_hover_text("Move down").clicked() {
                op = Some((sel, "down"));
            }
            if ui.button("⧉").on_hover_text("Duplicate").clicked() {
                op = Some((sel, "dup"));
            }
            if ui.button("🗑").on_hover_text("Delete").clicked() {
                op = Some((sel, "del"));
            }
        });
    }
    if let Some((i, what)) = op {
        let layers = &mut ed.scene.layers;
        match what {
            "eye" => layers[i].visible = !layers[i].visible,
            "up" if i + 1 < layers.len() => {
                layers.swap(i, i + 1);
                ed.selected = Some(i + 1);
            }
            "down" if i > 0 => {
                layers.swap(i, i - 1);
                ed.selected = Some(i - 1);
            }
            "dup" => {
                let mut c = layers[i].clone();
                c.name = format!("{} copy", c.name);
                layers.insert(i + 1, c);
                ed.selected = Some(i + 1);
            }
            "del" => {
                layers.remove(i);
                ed.selected = None;
            }
            _ => {}
        }
        ed.changed();
    }
}

/// Copy a chosen file into the scene's assets folder; returns the relative path.
fn pick_asset(ed: &EditorState, kind: LayerType) -> Option<String> {
    let dir = ed.dir.clone()?;
    let filter = if kind == LayerType::Video {
        ("Videos", "*.mp4;*.webm;*.mov;*.m4v")
    } else {
        ("Images", "*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp")
    };
    let src = crate::win::pick_file("Choose a file", filter)?;
    let name = src.file_name()?.to_string_lossy().to_string();
    let assets = dir.join("assets");
    let _ = std::fs::create_dir_all(&assets);
    let dst = assets.join(&name);
    if !src.starts_with(&dir) {
        std::fs::copy(&src, &dst).ok()?;
        Some(format!("assets/{name}"))
    } else {
        Some(src.strip_prefix(&dir).ok()?.to_string_lossy().replace('\\', "/"))
    }
}

fn hex_to_color(s: &str) -> Color32 {
    let h = s.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    if h.len() >= 6 { Color32::from_rgb(p(0), p(2), p(4)) } else { Color32::WHITE }
}

fn color_to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn color_edit(ui: &mut egui::Ui, label: &str, hex: &mut String) -> bool {
    let mut c = hex_to_color(hex);
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui.color_edit_button_srgba(&mut c).changed() {
            *hex = color_to_hex(c);
            changed = true;
        }
        ui.label(label);
    });
    changed
}

/// Approximate preview of the scene; drag the selected layer to move it.
fn canvas(s: &mut Studio, ui: &mut egui::Ui) {
    let avail = ui.available_size();
    let mons = &s.engine.state.monitors;
    let aspect = mons.first().map(|m| m.width as f32 / m.height.max(1) as f32).unwrap_or(16.0 / 9.0);
    let w = avail.x.min((avail.y - 40.0) * aspect).max(200.0);
    let h = w / aspect;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
    let dir = s.editor.dir.clone().unwrap_or_default();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, hex_to_color(&s.editor.scene.background));
    let k = w / 1920.0; // preview pixels per screen pixel (assume 1080p logical)
    let now = chrono_like_time();
    for (i, l) in s.editor.scene.layers.iter().enumerate() {
        if !l.visible {
            continue;
        }
        let c = pos2(rect.min.x + l.x * w, rect.min.y + l.y * h);
        let alpha = (l.opacity.clamp(0.0, 1.0) * 255.0) as u8;
        let sel = s.editor.selected == Some(i);
        let bounds = match l.kind {
            LayerType::Image | LayerType::Video => {
                let tex = if l.kind == LayerType::Image && !l.src.is_empty() { s.thumbs.get(&dir.join(&l.src)) } else { None };
                let ts = tex.as_ref().map(|t| t.resolution_vec2()).unwrap_or(Vec2::new(16.0, 9.0));
                let mut sz = match l.fit.as_str() {
                    "contain" => {
                        let f = (w / ts.x).min(h / ts.y);
                        ts * f
                    }
                    "stretch" => Vec2::new(w, h),
                    "none" => ts * l.size * k * 3.0,
                    _ => {
                        let f = (w / ts.x).max(h / ts.y);
                        ts * f
                    }
                };
                sz *= l.scale;
                let r = egui::Rect::from_center_size(c, sz);
                if let Some(t) = tex {
                    egui::Image::new(&t).tint(Color32::from_white_alpha(alpha)).paint_at(ui, r.intersect(rect.expand(400.0)));
                } else {
                    ui.painter_at(rect).rect_filled(r, 4.0, Color32::from_rgba_unmultiplied(60, 60, 80, alpha / 2));
                    ui.painter_at(rect).text(r.center(), egui::Align2::CENTER_CENTER, if l.kind == LayerType::Video { "🎬 video" } else { "🖼" }, egui::FontId::proportional(18.0), Color32::from_white_alpha(alpha));
                }
                r
            }
            LayerType::Text | LayerType::Clock => {
                let text = if l.kind == LayerType::Clock { if l.date { format!("{now}\nDay, date") } else { now.clone() } } else { l.text.clone() };
                let fs = (l.size * k * l.scale).max(6.0);
                let col = hex_to_color(&l.color);
                let gal = painter.layout(text, egui::FontId::proportional(fs), Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha), w);
                let r = egui::Rect::from_center_size(c, gal.size());
                painter.galley(r.min, gal, Color32::WHITE);
                r
            }
            LayerType::Particles => {
                let col = hex_to_color(if l.color == "#ffffff" { "#ffffff" } else { &l.color });
                let n = (l.count as usize).min(300);
                for j in 0..n {
                    let fx = ((j as f32 * 0.6180339).fract() + l.x - 0.5).rem_euclid(1.0);
                    let fy = ((j as f32 * 0.4142135).fract() + l.y - 0.5).rem_euclid(1.0);
                    painter.circle_filled(pos2(rect.min.x + fx * w, rect.min.y + fy * h), (1.2 * l.size).max(0.8), Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha / 2));
                }
                rect.shrink(2.0)
            }
            LayerType::AudioBars => {
                let col = hex_to_color(&l.color);
                let bw = l.width * w / l.bars.max(1) as f32;
                let x0 = c.x - l.width * w / 2.0;
                for j in 0..l.bars {
                    let v = ((j as f32 * 0.37).sin().abs() * 0.8 + 0.2) * l.height * h;
                    let r = egui::Rect::from_min_max(pos2(x0 + j as f32 * bw + bw * 0.15, c.y - v), pos2(x0 + (j + 1) as f32 * bw - bw * 0.15, c.y));
                    painter.rect_filled(r, 1.0, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha));
                }
                egui::Rect::from_min_max(pos2(x0, c.y - l.height * h), pos2(x0 + l.width * w, c.y))
            }
        };
        if sel {
            painter.rect_stroke(bounds.intersect(rect), 2.0, egui::Stroke::new(2.0, theme::ACCENT_2), egui::StrokeKind::Outside);
        }
    }
    // Drag to move the selected layer; scroll to scale it.
    if let Some(i) = s.editor.selected.filter(|&i| i < s.editor.scene.layers.len()) {
        if resp.drag_started() {
            let l = &s.editor.scene.layers[i];
            s.editor.drag_start = Some((l.x, l.y));
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            let l = &mut s.editor.scene.layers[i];
            l.x = (l.x + d.x / w).clamp(-0.5, 1.5);
            l.y = (l.y + d.y / h).clamp(-0.5, 1.5);
            s.editor.changed();
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let l = &mut s.editor.scene.layers[i];
                l.scale = (l.scale * (1.0 + scroll * 0.002)).clamp(0.05, 10.0);
                s.editor.changed();
            }
        }
    }
    ui.label(RichText::new("Drag to move the selected layer · scroll to resize · this is a rough preview; set the scene as wallpaper to see it live (it updates as you edit).").color(theme::MUTED).size(12.0));
}

fn chrono_like_time() -> String {
    let (h, m) = crate::win::local_hm();
    format!("{h:02}:{m:02}")
}

fn properties(s: &mut Studio, ui: &mut egui::Ui) {
    let ed = &mut s.editor;
    let mut changed = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        section(ui, "Scene");
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name");
                changed |= ui.text_edit_singleline(&mut ed.scene.title).changed();
            });
            changed |= color_edit(ui, "Background", &mut ed.scene.background);
        });
        let Some(i) = ed.selected.filter(|&i| i < ed.scene.layers.len()) else {
            ui.label(RichText::new("Select a layer to edit it.").color(theme::MUTED));
            return;
        };
        let dir = ed.dir.clone();
        let l = &mut ed.scene.layers[i];
        section(ui, &format!("{} {}", l.kind.icon(), l.kind.label()));
        card(ui, |ui| {
            egui::Grid::new("lp").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Name");
                changed |= ui.text_edit_singleline(&mut l.name).changed();
                ui.end_row();
                ui.label("Position X");
                changed |= ui.add(egui::Slider::new(&mut l.x, -0.5..=1.5)).changed();
                ui.end_row();
                ui.label("Position Y");
                changed |= ui.add(egui::Slider::new(&mut l.y, -0.5..=1.5)).changed();
                ui.end_row();
                if l.kind != LayerType::Particles {
                    ui.label("Scale");
                    changed |= ui.add(egui::Slider::new(&mut l.scale, 0.05..=5.0).logarithmic(true)).changed();
                    ui.end_row();
                    ui.label("Rotation");
                    changed |= ui.add(egui::Slider::new(&mut l.rotation, -180.0..=180.0).suffix("°")).changed();
                    ui.end_row();
                }
                ui.label("Opacity");
                changed |= ui.add(egui::Slider::new(&mut l.opacity, 0.0..=1.0)).changed();
                ui.end_row();
                ui.label("Blend");
                egui::ComboBox::from_id_salt("blend").selected_text(l.blend.clone()).show_ui(ui, |ui| {
                    for b in ["normal", "screen", "lighter", "multiply", "overlay", "soft-light", "color-dodge", "difference"] {
                        changed |= ui.selectable_value(&mut l.blend, b.to_string(), b).changed();
                    }
                });
                ui.end_row();
            });
        });

        match l.kind {
            LayerType::Image | LayerType::Video => card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(if l.src.is_empty() { "No file".to_string() } else { l.src.clone() });
                    if ui.button("Choose…").clicked() {
                        let tmp = EditorState { dir: dir.clone(), ..Default::default() };
                        if let Some(src) = pick_asset(&tmp, l.kind) {
                            l.src = src;
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Fit");
                    egui::ComboBox::from_id_salt("fit").selected_text(l.fit.clone()).show_ui(ui, |ui| {
                        for f in ["cover", "contain", "stretch", "none"] {
                            changed |= ui.selectable_value(&mut l.fit, f.to_string(), f).changed();
                        }
                    });
                });
                if l.fit == "none" {
                    changed |= ui.add(egui::Slider::new(&mut l.size, 0.05..=4.0).text("Size")).changed();
                }
                changed |= ui.checkbox(&mut l.mirror, "Mirror").changed();
            }),
            LayerType::Text | LayerType::Clock => card(ui, |ui| {
                if l.kind == LayerType::Text {
                    changed |= ui.add(egui::TextEdit::multiline(&mut l.text).desired_rows(2)).changed();
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Format");
                        egui::ComboBox::from_id_salt("fmt").selected_text(l.format.clone()).show_ui(ui, |ui| {
                            for f in ["HH:mm", "HH:mm:ss", "hh:mm A", "h:mm A", "hh:mm:ss A"] {
                                changed |= ui.selectable_value(&mut l.format, f.to_string(), f).changed();
                            }
                        });
                    });
                    changed |= ui.checkbox(&mut l.date, "Show date").changed();
                }
                changed |= ui.add(egui::Slider::new(&mut l.size, 8.0..=400.0).text("Font size")).changed();
                ui.horizontal(|ui| {
                    ui.label("Font");
                    changed |= ui.add(egui::TextEdit::singleline(&mut l.font).hint_text("Segoe UI").desired_width(140.0)).changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Weight");
                    egui::ComboBox::from_id_salt("wt").selected_text(l.weight.clone()).show_ui(ui, |ui| {
                        for f in ["300", "400", "600", "800"] {
                            changed |= ui.selectable_value(&mut l.weight, f.to_string(), f).changed();
                        }
                    });
                });
                changed |= color_edit(ui, "Color", &mut l.color);
                changed |= ui.checkbox(&mut l.shadow, "Shadow").changed();
            }),
            LayerType::Particles => card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Type");
                    egui::ComboBox::from_id_salt("preset").selected_text(l.preset.clone()).show_ui(ui, |ui| {
                        for p in ["snow", "rain", "fireflies", "dust", "sparkle", "bubbles", "stars", "sakura", "embers", "confetti"] {
                            changed |= ui.selectable_value(&mut l.preset, p.to_string(), p).changed();
                        }
                    });
                });
                changed |= ui.add(egui::Slider::new(&mut l.count, 0..=2000).text("Count")).changed();
                changed |= ui.add(egui::Slider::new(&mut l.speed, 0.0..=5.0).text("Speed")).changed();
                changed |= ui.add(egui::Slider::new(&mut l.size, 0.2..=6.0).text("Size")).changed();
                let mut custom_dir = l.direction.is_some();
                if ui.checkbox(&mut custom_dir, "Custom direction").changed() {
                    l.direction = if custom_dir { Some(90.0) } else { None };
                    changed = true;
                }
                if let Some(d) = &mut l.direction {
                    changed |= ui.add(egui::Slider::new(d, 0.0..=360.0).text("Direction °")).changed();
                }
                let mut custom_col = l.color != "#ffffff";
                if ui.checkbox(&mut custom_col, "Custom color").changed() {
                    l.color = if custom_col { "#88ccff".into() } else { "#ffffff".into() };
                    changed = true;
                }
                if custom_col {
                    changed |= color_edit(ui, "Color", &mut l.color);
                }
                changed |= ui.checkbox(&mut l.mouse_repel, "Push away from mouse").changed();
                changed |= ui.add(egui::Slider::new(&mut l.audio, 0.0..=1.0).text("React to music")).changed();
                changed |= band_combo(ui, "pband", &mut l.audio_band);
            }),
            LayerType::AudioBars => card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Style");
                    egui::ComboBox::from_id_salt("bstyle").selected_text(l.style.clone()).show_ui(ui, |ui| {
                        for p in ["bars", "wave", "circle"] {
                            changed |= ui.selectable_value(&mut l.style, p.to_string(), p).changed();
                        }
                    });
                });
                changed |= ui.add(egui::Slider::new(&mut l.bars, 8..=64).text("Bars")).changed();
                changed |= ui.add(egui::Slider::new(&mut l.height, 0.02..=0.8).text("Height")).changed();
                changed |= ui.add(egui::Slider::new(&mut l.width, 0.1..=1.0).text("Width")).changed();
                if l.style == "circle" {
                    changed |= ui.add(egui::Slider::new(&mut l.radius, 0.02..=0.5).text("Radius")).changed();
                }
                changed |= ui.checkbox(&mut l.mirror, "Reflection").changed();
                changed |= color_edit(ui, "Color", &mut l.color);
            }),
        };

        section(ui, "Effects");
        card(ui, |ui| changed |= effects_ui(ui, &mut l.effects, l.kind));
    });
    if changed {
        ed.changed();
    }
}

fn band_combo(ui: &mut egui::Ui, id: &str, band: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Music band");
        egui::ComboBox::from_id_salt(id).selected_text(band.clone()).show_ui(ui, |ui| {
            for b in ["bass", "mid", "treble", "all"] {
                changed |= ui.selectable_value(band, b.to_string(), b).changed();
            }
        });
    });
    changed
}

/// Checkbox that turns an optional effect on/off, then its controls.
fn toggle<T: Default>(ui: &mut egui::Ui, label: &str, opt: &mut Option<T>, init: impl FnOnce() -> T, body: impl FnOnce(&mut egui::Ui, &mut T) -> bool) -> bool {
    let mut on = opt.is_some();
    let mut changed = false;
    if ui.checkbox(&mut on, RichText::new(label).strong()).changed() {
        *opt = if on { Some(init()) } else { None };
        changed = true;
    }
    if let Some(v) = opt {
        ui.indent(label, |ui| changed |= body(ui, v));
    }
    changed
}

fn effects_ui(ui: &mut egui::Ui, e: &mut Effects, kind: LayerType) -> bool {
    let mut c = false;
    c |= toggle(ui, "Parallax (follows mouse)", &mut e.parallax, || Parallax { amount: 0.02, invert: false }, |ui, p| {
        ui.add(egui::Slider::new(&mut p.amount, 0.0..=0.15).text("Depth")).changed() | ui.checkbox(&mut p.invert, "Invert").changed()
    });
    if kind == LayerType::Particles {
        return c;
    }
    c |= toggle(ui, "Shake", &mut e.shake, || Amount { amount: 0.5, speed: 2.0 }, amount_ui);
    c |= toggle(ui, "Sway (rotate back and forth)", &mut e.sway, || Amount { amount: 3.0, speed: 1.0 }, amount_ui);
    c |= toggle(ui, "Float (up and down)", &mut e.float, || Amount { amount: 1.0, speed: 0.8 }, amount_ui);
    c |= toggle(ui, "Breathe (zoom in and out)", &mut e.breathe, || Amount { amount: 0.5, speed: 0.6 }, amount_ui);
    c |= toggle(ui, "Spin", &mut e.spin, || Spin { speed: 20.0 }, |ui, s| ui.add(egui::Slider::new(&mut s.speed, -360.0..=360.0).text("°/sec")).changed());
    c |= toggle(ui, "Pulse to music", &mut e.pulse, || Pulse { amount: 0.15, band: "bass".into() }, |ui, p| {
        ui.add(egui::Slider::new(&mut p.amount, 0.0..=1.0).text("Strength")).changed() | band_combo(ui, "pulseband", &mut p.band)
    });
    c |= toggle(ui, "Fade with music", &mut e.audio_opacity, || Pulse { amount: 0.5, band: "all".into() }, |ui, p| {
        ui.add(egui::Slider::new(&mut p.amount, 0.0..=1.0).text("Strength")).changed() | band_combo(ui, "fadeband", &mut p.band)
    });
    if matches!(kind, LayerType::Image | LayerType::Video) {
        c |= toggle(ui, "Water / wave", &mut e.water, || Amount { amount: 1.0, speed: 1.0 }, amount_ui);
    }
    c |= toggle(ui, "Blur", &mut e.blur, || Amount { amount: 4.0, speed: 0.0 }, |ui, a| ui.add(egui::Slider::new(&mut a.amount, 0.0..=40.0).text("px")).changed());
    c |= toggle(ui, "Glow", &mut e.glow, || Glow { amount: 20.0, color: "#ffffff".into(), audio: false }, |ui, g| {
        ui.add(egui::Slider::new(&mut g.amount, 0.0..=80.0).text("Size")).changed() | color_edit(ui, "Color", &mut g.color) | ui.checkbox(&mut g.audio, "Glow with music").changed()
    });
    c |= toggle(ui, "Hue", &mut e.hue, || Hue { shift: 0.0, cycle: 0.0 }, |ui, h| {
        ui.add(egui::Slider::new(&mut h.shift, -180.0..=180.0).text("Shift °")).changed() | ui.add(egui::Slider::new(&mut h.cycle, 0.0..=120.0).text("Cycle °/s")).changed()
    });
    c |= toggle(ui, "Color adjust", &mut e.color, ColorAdjust::default, |ui, a| {
        ui.add(egui::Slider::new(&mut a.brightness, -100.0..=100.0).text("Brightness")).changed()
            | ui.add(egui::Slider::new(&mut a.contrast, -100.0..=100.0).text("Contrast")).changed()
            | ui.add(egui::Slider::new(&mut a.saturation, -100.0..=100.0).text("Saturation")).changed()
    });
    c
}

fn amount_ui(ui: &mut egui::Ui, a: &mut Amount) -> bool {
    ui.add(egui::Slider::new(&mut a.amount, 0.0..=10.0).text("Amount")).changed() | ui.add(egui::Slider::new(&mut a.speed, 0.0..=10.0).text("Speed")).changed()
}
