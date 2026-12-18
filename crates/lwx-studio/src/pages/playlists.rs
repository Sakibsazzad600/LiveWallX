//! Playlists: rotate wallpapers on a timer, at startup, by time of day or manually.

use super::library::unique_name;
use super::{card, heading, section};
use crate::studio::Studio;
use crate::theme;
use eframe::egui::{self, RichText, Vec2};
use lwx_common::config::{Playlist, PlaylistMode, TimeSlot};

pub fn show(s: &mut Studio, ui: &mut egui::Ui) {
    heading(ui, "Playlists", "Right-click a wallpaper in the Library → Add to playlist.");
    ui.horizontal_top(|ui| {
        // List.
        ui.vertical(|ui| {
            ui.set_width(220.0);
            if ui.add(egui::Button::new("＋ New playlist").min_size(Vec2::new(220.0, 32.0))).clicked() {
                let names: Vec<String> = s.cfg.playlists.iter().map(|p| p.name.clone()).collect();
                s.cfg.playlists.push(Playlist { name: unique_name(&names, "Playlist"), ..Default::default() });
                s.playlist_sel = Some(s.cfg.playlists.len() - 1);
                s.changed();
            }
            ui.add_space(6.0);
            for (i, p) in s.cfg.playlists.iter().enumerate() {
                let label = format!("{}  ({})", p.name, p.items.len());
                if ui.add(egui::Button::selectable(s.playlist_sel == Some(i), label).min_size(Vec2::new(220.0, 30.0))).clicked() {
                    s.playlist_sel = Some(i);
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| editor(s, ui));
    });
}

fn mode_label(m: PlaylistMode) -> &'static str {
    match m {
        PlaylistMode::Timer => "Change every N minutes",
        PlaylistMode::OnStartup => "Change at every startup",
        PlaylistMode::TimeOfDay => "By time of day",
        PlaylistMode::Manual => "Only with Next button / hotkey",
    }
}

fn editor(s: &mut Studio, ui: &mut egui::Ui) {
    let Some(i) = s.playlist_sel.filter(|&i| i < s.cfg.playlists.len()) else {
        ui.label(RichText::new("Select or create a playlist.").color(theme::MUTED));
        return;
    };
    let mut changed = false;
    let mut delete = false;
    let mut play_on: Option<Option<String>> = None;
    let monitors = s.engine.state.monitors.clone();
    let titles: Vec<String> = s.cfg.playlists[i].items.iter().map(|id| s.title_of(id)).collect();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let old_name = s.cfg.playlists[i].name.clone();
        let p = &mut s.cfg.playlists[i];
        card(ui, |ui| {
            egui::Grid::new("pl").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Name");
                changed |= ui.text_edit_singleline(&mut p.name).changed();
                ui.end_row();
                ui.label("Mode");
                egui::ComboBox::from_id_salt("mode").selected_text(mode_label(p.mode)).show_ui(ui, |ui| {
                    for m in [PlaylistMode::Timer, PlaylistMode::OnStartup, PlaylistMode::TimeOfDay, PlaylistMode::Manual] {
                        changed |= ui.selectable_value(&mut p.mode, m, mode_label(m)).changed();
                    }
                });
                ui.end_row();
                if p.mode == PlaylistMode::Timer {
                    ui.label("Every");
                    changed |= ui.add(egui::Slider::new(&mut p.interval_minutes, 1..=720).suffix(" min").logarithmic(true)).changed();
                    ui.end_row();
                }
                if p.mode != PlaylistMode::TimeOfDay {
                    ui.label("Order");
                    changed |= ui.checkbox(&mut p.shuffle, "Shuffle").changed();
                    ui.end_row();
                }
            });
        });

        ui.horizontal_wrapped(|ui| {
            if ui.add(egui::Button::new(RichText::new("▶ Play on all monitors").strong()).fill(theme::ACCENT)).clicked() {
                play_on = Some(None);
            }
            for m in &monitors {
                if ui.button(format!("Monitor {}", m.index)).clicked() {
                    play_on = Some(Some(m.id.clone()));
                }
            }
            if ui.button("🗑 Delete playlist").clicked() {
                delete = true;
            }
        });

        if p.mode == PlaylistMode::TimeOfDay {
            section(ui, "Time slots");
            ui.label(RichText::new("Each wallpaper plays from its start time until the next slot.").color(theme::MUTED));
            let mut remove = None;
            for (k, slot) in p.time_slots.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let mut h = slot.start_minute / 60;
                    let mut m = slot.start_minute % 60;
                    changed |= ui.add(egui::DragValue::new(&mut h).range(0..=23).suffix(" h")).changed();
                    changed |= ui.add(egui::DragValue::new(&mut m).range(0..=59).suffix(" m")).changed();
                    slot.start_minute = h * 60 + m;
                    let cur = p.items.iter().position(|x| *x == slot.wallpaper).and_then(|j| titles.get(j).cloned()).unwrap_or("Choose…".into());
                    egui::ComboBox::from_id_salt(format!("slot{k}")).selected_text(cur).width(260.0).show_ui(ui, |ui| {
                        for (j, id) in p.items.iter().enumerate() {
                            if ui.selectable_label(slot.wallpaper == *id, &titles[j]).clicked() {
                                slot.wallpaper = id.clone();
                                changed = true;
                            }
                        }
                    });
                    if ui.button("✕").clicked() {
                        remove = Some(k);
                    }
                });
            }
            if let Some(k) = remove {
                p.time_slots.remove(k);
                changed = true;
            }
            if ui.button("＋ Add time slot").clicked() {
                let start = p.time_slots.last().map(|s| (s.start_minute + 360) % 1440).unwrap_or(6 * 60);
                p.time_slots.push(TimeSlot { start_minute: start, wallpaper: p.items.first().cloned().unwrap_or_default() });
                changed = true;
            }
        }

        section(ui, &format!("Wallpapers ({})", p.items.len()));
        if p.items.is_empty() {
            ui.label(RichText::new("Empty. In the Library, right-click a wallpaper → Add to playlist.").color(theme::MUTED));
        }
        let mut action: Option<(usize, i32)> = None;
        for (k, _id) in p.items.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}.", k + 1)).color(theme::MUTED));
                ui.label(titles.get(k).cloned().unwrap_or_default());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").clicked() {
                        action = Some((k, 0));
                    }
                    if ui.small_button("▼").clicked() {
                        action = Some((k, 1));
                    }
                    if ui.small_button("▲").clicked() {
                        action = Some((k, -1));
                    }
                });
            });
        }
        if let Some((k, d)) = action {
            match d {
                0 => {
                    p.items.remove(k);
                }
                -1 if k > 0 => p.items.swap(k, k - 1),
                1 if k + 1 < p.items.len() => p.items.swap(k, k + 1),
                _ => {}
            }
            changed = true;
        }
        // Keep monitor assignments pointing at a renamed playlist.
        if p.name != old_name {
            let new_name = p.name.clone();
            for src in s.cfg.monitors.values_mut() {
                if *src == lwx_common::config::Source::Playlist(old_name.clone()) {
                    *src = lwx_common::config::Source::Playlist(new_name.clone());
                }
            }
        }
    });

    if changed {
        s.changed();
    }
    if let Some(mon) = play_on {
        let name = s.cfg.playlists[i].name.clone();
        s.apply_playlist(&name, mon);
    }
    if delete {
        let name = s.cfg.playlists[i].name.clone();
        s.cfg.playlists.remove(i);
        s.cfg.monitors.retain(|_, v| *v != lwx_common::config::Source::Playlist(name.clone()));
        s.playlist_sel = None;
        s.save_now();
    }
}
