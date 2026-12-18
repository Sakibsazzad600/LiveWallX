//! Library: wallpaper grid, filters, details panel with apply buttons,
//! per-wallpaper settings and Wallpaper Engine user properties.

use super::{card, human_size, section};
use crate::engine;
use crate::studio::{Sort, Studio};
use crate::theme;
use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use lwx_common::config::{Fit, WallpaperSettings};
use lwx_common::ipc::Command;
use lwx_common::library::{Kind, Wallpaper};
use serde_json::Value;
use std::time::{Duration, Instant};

const CARD_W: f32 = 200.0;
const CARD_H: f32 = 112.5;
const TITLE_H: f32 = 22.0;

pub fn show(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    if s.selected.is_some() {
        egui::Panel::right("details")
            .resizable(true)
            .default_size(360.0)
            .size_range(300.0..=520.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ui, |ui| details(s, ui));
    }
    toolbar(s, ui, ctx);
    ui.add_space(6.0);
    grid(s, ui);
}

fn toolbar(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut s.search)
                .hint_text("🔍 Search title, tag…")
                .desired_width(240.0),
        );
        egui::ComboBox::from_id_salt("kind")
            .selected_text(s.kind_filter.map(|k| k.label()).unwrap_or("All types"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.kind_filter, None, "All types");
                for k in [Kind::Video, Kind::Web, Kind::WeScene, Kind::Image, Kind::Scene] {
                    ui.selectable_value(&mut s.kind_filter, Some(k), k.label());
                }
            });
        let mut tags: Vec<String> = s.scan.wallpapers.iter().flat_map(|w| w.tags.clone()).collect();
        tags.sort();
        tags.dedup();
        if !tags.is_empty() {
            egui::ComboBox::from_id_salt("tag")
                .selected_text(s.tag_filter.clone().unwrap_or_else(|| "All tags".into()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.tag_filter, None, "All tags");
                    for t in tags {
                        ui.selectable_value(&mut s.tag_filter, Some(t.clone()), t);
                    }
                });
        }
        egui::ComboBox::from_id_salt("sort")
            .selected_text(match s.sort {
                Sort::Name => "Name",
                Sort::Newest => "Newest",
                Sort::Largest => "Largest",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.sort, Sort::Name, "Name");
                ui.selectable_value(&mut s.sort, Sort::Newest, "Newest");
                ui.selectable_value(&mut s.sort, Sort::Largest, "Largest");
            });
        ui.toggle_value(&mut s.only_favorites, "★ Favorites");
        if ui.button("⟳ Refresh").on_hover_text("Scan library folders again").clicked() {
            s.rescan(ctx);
        }
        if ui.button("＋ Add folder").clicked() {
            if let Some(p) = crate::win::pick_folder("Add a wallpaper folder") {
                if !s.cfg.library_folders.contains(&p) {
                    s.cfg.library_folders.push(p);
                    s.save_now();
                    s.rescan(ctx);
                }
            }
        }
        if ui
            .button("📂 Wallpapers folder")
            .on_hover_text("Paste downloaded wallpapers (folders or .zip) here — they show up automatically.\nYou can also drag them onto this window.")
            .clicked()
        {
            let d = lwx_common::paths::wallpapers_dir();
            let _ = std::fs::create_dir_all(&d);
            crate::win::reveal(&d);
        }
        if !s.scan.unsupported.is_empty() {
            let label = format!("⚠ {} not supported", s.scan.unsupported.len());
            ui.toggle_value(&mut s.show_unsupported, RichText::new(label).color(theme::WARN));
        }
    });
    if s.show_unsupported {
        let mut open = true;
        let list = s.scan.unsupported.clone();
        egui::Window::new("Not supported").open(&mut open).collapsible(false).default_width(520.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for (p, why) in &list {
                    ui.horizontal(|ui| {
                        if ui.small_button("📂").clicked() {
                            crate::win::reveal(p);
                        }
                        ui.label(p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                        ui.label(RichText::new(why).color(theme::MUTED));
                    });
                }
            });
        });
        s.show_unsupported = open;
    }
}

fn grid(s: &mut Studio, ui: &mut egui::Ui) {
    let list = s.visible_wallpapers();
    if list.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            if s.cfg.library_folders.is_empty() {
                ui.label(RichText::new("Your library is empty").size(20.0));
                ui.label(RichText::new("Add the folder that holds your wallpapers (for example your Wallpaper Engine workshop folder: …\\steamapps\\workshop\\content\\431960).").color(theme::MUTED));
            } else if s.is_scanning() {
                ui.spinner();
            } else {
                ui.label(RichText::new("No wallpapers match").size(18.0).color(theme::MUTED));
            }
        });
        return;
    }
    let spacing = 12.0;
    let avail = ui.available_width();
    let cols = ((avail + spacing) / (CARD_W + spacing)).floor().max(1.0) as usize;
    let rows = list.len().div_ceil(cols);
    let row_h = CARD_H + TITLE_H + spacing;
    let playing: Vec<String> = s.engine.state.monitors.iter().filter_map(|m| m.wallpaper.clone()).collect();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows, |ui, range| {
        for r in range {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for c in 0..cols {
                    let Some(w) = list.get(r * cols + c) else { break };
                    let resp = wallpaper_card(s, ui, w, playing.contains(&w.id));
                    if resp.clicked() {
                        s.selected = Some(w.id.clone());
                    }
                    if resp.double_clicked() {
                        s.apply_wallpaper(&w.id.clone(), None);
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Set on all monitors").clicked() {
                            s.apply_wallpaper(&w.id.clone(), None);
                            ui.close();
                        }
                        for m in s.engine.state.monitors.clone() {
                            if ui.button(format!("Set on monitor {}", m.index)).clicked() {
                                s.apply_wallpaper(&w.id.clone(), Some(m.id.clone()));
                                ui.close();
                            }
                        }
                        ui.separator();
                        playlist_menu(s, ui, &w.id);
                        ui.separator();
                        if ui.button("Open folder").clicked() {
                            crate::win::reveal(&w.file);
                            ui.close();
                        }
                    });
                }
            });
            ui.add_space(spacing - 8.0);
        }
    });
}

fn wallpaper_card(s: &mut Studio, ui: &mut egui::Ui, w: &Wallpaper, playing: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(CARD_W, CARD_H + TITLE_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let img_rect = egui::Rect::from_min_size(rect.min, Vec2::new(CARD_W, CARD_H));
    let p = ui.painter_at(rect);
    p.rect_filled(img_rect, 8.0, theme::CARD);
    let tex = w.preview.as_ref().and_then(|pv| s.thumbs.get(pv));
    if let Some(t) = tex {
        // Cover-crop the thumbnail into the card.
        let ts = t.resolution_vec2();
        let k = (CARD_W / ts.x).max(CARD_H / ts.y);
        let shown = Vec2::new(CARD_W / (ts.x * k), CARD_H / (ts.y * k));
        let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), shown);
        egui::Image::new(&t).uv(uv).corner_radius(8).paint_at(ui, img_rect);
    } else {
        let icon = match w.kind {
            Kind::Video => "🎬",
            Kind::Web => "🌐",
            Kind::Image => "🖼",
            Kind::Scene => "✨",
            Kind::WeScene => "🎨",
        };
        p.text(img_rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(30.0), theme::MUTED);
    }
    // Badges.
    let badge = |p: &egui::Painter, pos: egui::Pos2, text: &str, col: Color32| {
        let galley = p.layout_no_wrap(text.to_string(), egui::FontId::proportional(11.0), Color32::WHITE);
        let r = egui::Rect::from_min_size(pos, galley.size() + Vec2::new(10.0, 4.0));
        p.rect_filled(r, 6.0, col);
        p.galley(r.min + Vec2::new(5.0, 2.0), galley, Color32::WHITE);
    };
    badge(&p, img_rect.min + Vec2::new(6.0, 6.0), w.kind.label(), Color32::from_black_alpha(170));
    if playing {
        badge(&p, img_rect.right_top() + Vec2::new(-62.0, 6.0), "▶ Playing", theme::ACCENT);
    }
    if let Some(c) = s.compat.get(&w.id) {
        if c.level != lwx_scene::analyze::Level::Full {
            badge(&p, img_rect.left_bottom() + Vec2::new(6.0, -22.0), "Partial", Color32::from_rgb(160, 110, 20));
        }
    }
    if s.cfg.wallpapers.get(&w.id).is_some_and(|x| x.favorite) {
        p.text(img_rect.left_bottom() + Vec2::new(8.0, -8.0), egui::Align2::LEFT_BOTTOM, "★", egui::FontId::proportional(16.0), theme::WARN);
    }
    let selected = s.selected.as_deref() == Some(&w.id);
    if selected || resp.hovered() {
        let col = if selected { theme::ACCENT } else { Color32::from_white_alpha(60) };
        p.rect_stroke(img_rect, 8.0, egui::Stroke::new(2.0, col), egui::StrokeKind::Inside);
    }
    let title_pos = egui::pos2(rect.min.x + 2.0, img_rect.max.y + 4.0);
    let galley = p.layout(w.title.clone(), egui::FontId::proportional(13.0), Color32::from_gray(225), CARD_W - 4.0);
    p.with_clip_rect(egui::Rect::from_min_size(title_pos, Vec2::new(CARD_W - 4.0, TITLE_H - 4.0)))
        .galley(title_pos, galley, Color32::WHITE);
    resp.on_hover_text(&w.title)
}

fn playlist_menu(s: &mut Studio, ui: &mut egui::Ui, id: &str) {
    ui.menu_button("Add to playlist", |ui| {
        let names: Vec<String> = s.cfg.playlists.iter().map(|p| p.name.clone()).collect();
        for n in names {
            if ui.button(&n).clicked() {
                if let Some(p) = s.cfg.playlists.iter_mut().find(|p| p.name == n) {
                    if !p.items.iter().any(|x| x == id) {
                        p.items.push(id.to_string());
                    }
                }
                s.changed();
                s.toast(format!("Added to {n}"));
                ui.close();
            }
        }
        if ui.button("＋ New playlist").clicked() {
            let name = unique_name(&s.cfg.playlists.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), "Playlist");
            s.cfg.playlists.push(lwx_common::config::Playlist { name: name.clone(), items: vec![id.to_string()], ..Default::default() });
            s.changed();
            s.toast(format!("Created {name}"));
            ui.close();
        }
    });
}

pub fn unique_name(existing: &[String], base: &str) -> String {
    let mut i = 1;
    loop {
        let n = if i == 1 { base.to_string() } else { format!("{base} {i}") };
        if !existing.contains(&n) {
            return n;
        }
        i += 1;
    }
}

fn details(s: &mut Studio, ui: &mut egui::Ui) {
    let Some(id) = s.selected.clone() else { return };
    let Some(w) = s.wallpaper(&id).cloned() else {
        s.selected = None;
        return;
    };
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&w.title).size(18.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("✕").clicked() {
                    s.selected = None;
                }
            });
        });
        // Preview.
        if let Some(t) = w.preview.as_ref().and_then(|p| s.thumbs.get(p)) {
            let wdt = ui.available_width();
            let h = wdt * t.resolution_vec2().y / t.resolution_vec2().x.max(1.0);
            ui.add(egui::Image::new(&t).fit_to_exact_size(Vec2::new(wdt, h.min(wdt * 0.75))).corner_radius(8));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(w.kind.label()).color(theme::ACCENT_2));
            if w.size > 0 {
                ui.label(RichText::new(human_size(w.size)).color(theme::MUTED));
            }
            if !w.content_rating.is_empty() {
                ui.label(RichText::new(&w.content_rating).color(theme::MUTED));
            }
            for t in &w.tags {
                ui.label(RichText::new(format!("#{t}")).color(theme::MUTED));
            }
        });
        if !w.description.is_empty() {
            ui.label(RichText::new(strip(&w.description)).color(theme::MUTED).size(12.0));
        }
        if w.kind == Kind::WeScene {
            match s.compat.get(&w.id) {
                Some(c) if c.level == lwx_scene::analyze::Level::Full => {
                    ui.label(RichText::new("✔ Fully supported").color(theme::OK));
                }
                Some(c) => {
                    ui.label(RichText::new(if c.level == lwx_scene::analyze::Level::Partial { "◐ Partly supported" } else { "✖ Can't be played" }).color(theme::WARN));
                    for n in &c.notes {
                        ui.label(RichText::new(format!("• {n}")).color(theme::MUTED).size(12.0));
                    }
                }
                None => {
                    ui.label(RichText::new("Checking compatibility…").color(theme::MUTED));
                }
            }
        }

        section(ui, "Apply");
        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new(RichText::new("Set on all monitors").strong()).fill(theme::ACCENT)).clicked() {
                s.apply_wallpaper(&id, None);
            }
            for m in s.engine.state.monitors.clone() {
                if ui.button(format!("Monitor {}", m.index)).on_hover_text(format!("{} ({}x{})", m.id, m.width, m.height)).clicked() {
                    s.apply_wallpaper(&id, Some(m.id.clone()));
                }
            }
        });
        ui.horizontal(|ui| {
            playlist_menu(s, ui, &id);
            let mut fav = s.cfg.wallpapers.get(&id).is_some_and(|x| x.favorite);
            if ui.toggle_value(&mut fav, "★ Favorite").changed() {
                s.cfg.wallpapers.entry(id.clone()).or_default().favorite = fav;
                s.changed();
            }
            if ui.button("📂 Folder").clicked() {
                crate::win::reveal(&w.file);
            }
        });

        let mut st = s.cfg.wallpaper_settings(&id);
        let before = serde_json::to_string(&st).unwrap_or_default();

        if !w.properties.is_empty() {
            section(ui, "Wallpaper properties");
            card(ui, |ui| properties_ui(ui, &w, &mut st));
        }

        section(ui, "Display");
        card(ui, |ui| display_ui(ui, &w, &mut st));

        let after = serde_json::to_string(&st).unwrap_or_default();
        if before != after {
            s.cfg.wallpapers.insert(id.clone(), st.clone());
            // Live preview right away, saved a moment later.
            if s.preview_at.is_none_or(|t| t.elapsed() > Duration::from_millis(60)) {
                engine::send(&Command::PreviewSettings { wallpaper: id.clone(), settings: st });
                s.preview_at = Some(Instant::now());
            }
            s.changed();
        }
        ui.add_space(6.0);
        if ui.button("↺ Reset to defaults").clicked() {
            let fav = s.cfg.wallpapers.get(&id).is_some_and(|x| x.favorite);
            s.cfg.wallpapers.insert(id.clone(), WallpaperSettings { favorite: fav, ..Default::default() });
            s.save_now();
        }
        ui.add_space(8.0);
        ui.label(RichText::new(w.file.display().to_string()).size(11.0).color(theme::MUTED));
        if let Some(ws) = &w.workshop_id {
            ui.label(RichText::new(format!("Workshop ID {ws}")).size(11.0).color(theme::MUTED));
        }
    });
}

fn strip(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.chars().take(400).collect()
}

fn display_ui(ui: &mut egui::Ui, w: &Wallpaper, st: &mut WallpaperSettings) {
    egui::Grid::new("disp").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Fit");
        egui::ComboBox::from_id_salt("fit")
            .selected_text(match st.fit {
                Fit::Fill => "Fill (crop)",
                Fit::Fit => "Fit (letterbox)",
                Fit::Stretch => "Stretch",
                Fit::Center => "Center",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut st.fit, Fit::Fill, "Fill (crop)");
                ui.selectable_value(&mut st.fit, Fit::Fit, "Fit (letterbox)");
                ui.selectable_value(&mut st.fit, Fit::Stretch, "Stretch");
                ui.selectable_value(&mut st.fit, Fit::Center, "Center");
            });
        ui.end_row();
        ui.label("Position X");
        ui.add(egui::Slider::new(&mut st.align_x, -1.0..=1.0).show_value(false));
        ui.end_row();
        ui.label("Position Y");
        ui.add(egui::Slider::new(&mut st.align_y, -1.0..=1.0).show_value(false));
        ui.end_row();
        if w.kind != Kind::Image {
            ui.label("Volume");
            ui.add(egui::Slider::new(&mut st.volume, 0..=100).suffix("%"));
            ui.end_row();
        }
        if w.kind == Kind::Video {
            ui.label("Speed");
            ui.add(egui::Slider::new(&mut st.speed, 0.25..=2.0).step_by(0.05).suffix("×"));
            ui.end_row();
        }
        if matches!(w.kind, Kind::Video | Kind::Image) {
            ui.label("Brightness");
            ui.add(egui::Slider::new(&mut st.brightness, -100..=100));
            ui.end_row();
            ui.label("Contrast");
            ui.add(egui::Slider::new(&mut st.contrast, -100..=100));
            ui.end_row();
            ui.label("Saturation");
            ui.add(egui::Slider::new(&mut st.saturation, -100..=100));
            ui.end_row();
            ui.label("Gamma");
            ui.add(egui::Slider::new(&mut st.gamma, -100..=100));
            ui.end_row();
            ui.label("Mirror");
            ui.checkbox(&mut st.mirror, "Flip horizontally");
            ui.end_row();
        }
    });
}

/// Editors for Wallpaper Engine `general.properties`.
fn properties_ui(ui: &mut egui::Ui, w: &Wallpaper, st: &mut WallpaperSettings) {
    for p in &w.properties {
        let cur = st.properties.get(&p.key).cloned().unwrap_or_else(|| p.value.clone());
        match p.kind.as_str() {
            "group" => {
                ui.add_space(4.0);
                ui.label(RichText::new(&p.label).strong());
            }
            "text" => {
                ui.label(RichText::new(&p.label).color(theme::MUTED).size(12.0));
            }
            "bool" => {
                let mut b = as_bool(&cur);
                if ui.checkbox(&mut b, &p.label).changed() {
                    st.properties.insert(p.key.clone(), Value::Bool(b));
                }
            }
            "slider" => {
                ui.label(&p.label);
                let (min, max) = (p.min.unwrap_or(0.0), p.max.unwrap_or(100.0));
                let mut v = cur.as_f64().or_else(|| cur.as_str().and_then(|s| s.parse().ok())).unwrap_or(min);
                let mut sl = egui::Slider::new(&mut v, min..=max);
                if let Some(step) = p.step.filter(|s| *s > 0.0) {
                    sl = sl.step_by(step);
                }
                if let Some(pr) = p.precision {
                    sl = sl.fixed_decimals(pr as usize);
                }
                if ui.add(sl).changed() {
                    st.properties.insert(p.key.clone(), serde_json::json!(v));
                }
            }
            "color" => {
                ui.horizontal(|ui| {
                    let mut rgb = parse_color(&cur);
                    if ui.color_edit_button_rgb(&mut rgb).changed() {
                        let s = format!("{:.5} {:.5} {:.5}", rgb[0], rgb[1], rgb[2]);
                        st.properties.insert(p.key.clone(), Value::String(s));
                    }
                    ui.label(&p.label);
                });
            }
            "combo" => {
                ui.horizontal(|ui| {
                    ui.label(&p.label);
                    let sel = p.options.iter().find(|(_, v)| loose_eq(v, &cur)).map(|(l, _)| l.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt(&p.key).selected_text(sel).show_ui(ui, |ui| {
                        for (label, val) in &p.options {
                            if ui.selectable_label(loose_eq(val, &cur), label).clicked() {
                                st.properties.insert(p.key.clone(), val.clone());
                            }
                        }
                    });
                });
            }
            "textinput" | "file" | "directory" => {
                ui.label(&p.label);
                let mut t = cur.as_str().unwrap_or("").to_string();
                if ui.text_edit_singleline(&mut t).changed() {
                    st.properties.insert(p.key.clone(), Value::String(t));
                }
            }
            _ => {}
        }
    }
    if !st.properties.is_empty() && ui.small_button("Reset properties").clicked() {
        st.properties.clear();
    }
}

fn as_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => s == "true" || s == "1",
        _ => false,
    }
}

fn loose_eq(a: &Value, b: &Value) -> bool {
    a == b || a.to_string().trim_matches('"') == b.to_string().trim_matches('"')
}

/// Wallpaper Engine colors are "r g b" with 0..1 floats.
fn parse_color(v: &Value) -> [f32; 3] {
    let s = v.as_str().unwrap_or("1 1 1");
    let p: Vec<f32> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let g = |i: usize| p.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
    [g(0), g(1), g(2)]
}
