//! Displays: monitor layout, what plays on each monitor, profiles.

use super::{card, heading, section};
use crate::studio::{Page, Studio};
use crate::theme;
use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use lwx_common::config::{Layout, Profile, Source};

pub fn show(s: &mut Studio, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        heading(ui, "Displays", "Choose how wallpapers use your monitors.");

        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Layout").strong());
                let mut l = s.cfg.layout;
                ui.radio_value(&mut l, Layout::PerMonitor, "Different wallpaper per monitor");
                ui.radio_value(&mut l, Layout::Clone, "Same on all");
                ui.radio_value(&mut l, Layout::Span, "Span across all");
                if l != s.cfg.layout {
                    s.cfg.layout = l;
                    s.save_now();
                }
            });
        });

        let mons = s.engine.state.monitors.clone();
        if mons.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new("Monitor list appears when the engine is running.").color(theme::MUTED));
            return;
        }

        // Monitor map.
        section(ui, "Monitors");
        let (minx, miny) = (mons.iter().map(|m| m.x).min().unwrap_or(0), mons.iter().map(|m| m.y).min().unwrap_or(0));
        let (maxx, maxy) = (
            mons.iter().map(|m| m.x + m.width).max().unwrap_or(1),
            mons.iter().map(|m| m.y + m.height).max().unwrap_or(1),
        );
        let total = Vec2::new((maxx - minx) as f32, (maxy - miny) as f32);
        let avail = ui.available_width().min(760.0);
        let k = (avail / total.x).min(220.0 / total.y);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total.x * k, total.y * k + 8.0), Sense::hover());
        for m in &mons {
            let r = egui::Rect::from_min_size(
                rect.min + Vec2::new((m.x - minx) as f32 * k, (m.y - miny) as f32 * k),
                Vec2::new(m.width as f32 * k, m.height as f32 * k),
            )
            .shrink(4.0);
            let id = ui.scope_id().with(&m.id);
            let resp = ui.interact(r, id, Sense::click());
            let sel = s.monitor_sel.as_deref() == Some(&m.id);
            let fill = if sel { theme::ACCENT } else if resp.hovered() { Color32::from_rgb(50, 54, 72) } else { theme::CARD };
            let p = ui.painter();
            p.rect_filled(r, 8.0, fill);
            if let Some(tex) = m.wallpaper.as_ref().and_then(|id| s.wallpaper(id)).and_then(|w| w.preview.clone()).and_then(|pv| s.thumbs.get(&pv)) {
                egui::Image::new(&tex).corner_radius(8).tint(Color32::from_white_alpha(if sel { 140 } else { 200 })).paint_at(ui, r.shrink(3.0));
            }
            let p = ui.painter();
            p.text(r.center(), egui::Align2::CENTER_CENTER, format!("{}", m.index), egui::FontId::proportional(34.0), Color32::WHITE);
            p.text(
                r.center_bottom() + Vec2::new(0.0, -10.0),
                egui::Align2::CENTER_BOTTOM,
                format!("{}×{}{}", m.width, m.height, if m.primary { " · primary" } else { "" }),
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
            if resp.clicked() {
                s.monitor_sel = Some(m.id.clone());
            }
        }

        // Assignment list.
        section(ui, "What's playing");
        for m in &mons {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Monitor {}", m.index)).strong());
                    ui.label(RichText::new(&m.status).color(theme::MUTED));
                });
                let key = match s.cfg.layout {
                    Layout::PerMonitor => m.id.clone(),
                    _ => "*".to_string(),
                };
                let src = s.cfg.source_for(&key).cloned();
                ui.horizontal(|ui| {
                    match &src {
                        Some(Source::Wallpaper(id)) => {
                            ui.label(format!("🖼 {}", s.title_of(id)));
                        }
                        Some(Source::Playlist(n)) => {
                            ui.label(format!("🔁 Playlist: {n}"));
                            if let Some(t) = &m.title {
                                ui.label(RichText::new(format!("(now: {t})")).color(theme::MUTED));
                            }
                        }
                        None => {
                            ui.label(RichText::new("Nothing — pick one in the Library").color(theme::MUTED));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Choose wallpaper…").clicked() {
                        s.monitor_sel = Some(m.id.clone());
                        s.page = Page::Library;
                    }
                    let names: Vec<String> = s.cfg.playlists.iter().map(|p| p.name.clone()).collect();
                    if !names.is_empty() {
                        egui::ComboBox::from_id_salt(format!("pl{}", m.id)).selected_text("Play a playlist…").show_ui(ui, |ui| {
                            for n in names {
                                if ui.selectable_label(false, &n).clicked() {
                                    let mon = if s.cfg.layout == Layout::PerMonitor { Some(m.id.clone()) } else { None };
                                    s.apply_playlist(&n, mon);
                                }
                            }
                        });
                    }
                    if src.is_some() && ui.button("Clear").clicked() {
                        s.cfg.monitors.remove(&key);
                        s.save_now();
                    }
                    if ui.button("⏭ Next").clicked() {
                        crate::engine::send(&lwx_common::ipc::Command::Next { monitor: Some(m.id.clone()) });
                    }
                });
            });
            if s.cfg.layout != Layout::PerMonitor {
                break; // one entry is enough when all monitors share it
            }
        }

        // Profiles.
        section(ui, "Profiles");
        ui.label(RichText::new("Save the current setup and switch back with one click (also from the tray menu).").color(theme::MUTED));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.new_profile_name).hint_text("Profile name").desired_width(200.0));
            if ui.button("Save current as profile").clicked() && !s.new_profile_name.trim().is_empty() {
                let name = s.new_profile_name.trim().to_string();
                s.cfg.profiles.retain(|p| p.name != name);
                s.cfg.profiles.push(Profile { name: name.clone(), layout: s.cfg.layout, monitors: s.cfg.monitors.clone() });
                s.new_profile_name.clear();
                s.changed();
                s.toast(format!("Saved profile {name}"));
            }
        });
        let mut apply = None;
        let mut delete = None;
        for (i, p) in s.cfg.profiles.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&p.name).strong());
                if ui.button("Apply").clicked() {
                    apply = Some(i);
                }
                if ui.button("Delete").clicked() {
                    delete = Some(i);
                }
            });
        }
        if let Some(i) = apply {
            let p = s.cfg.profiles[i].clone();
            s.cfg.layout = p.layout;
            s.cfg.monitors = p.monitors;
            s.save_now();
            s.toast(format!("Profile {} applied", p.name));
        }
        if let Some(i) = delete {
            s.cfg.profiles.remove(i);
            s.changed();
        }
    });
}
