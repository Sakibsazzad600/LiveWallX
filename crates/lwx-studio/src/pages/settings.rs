//! Settings and the first-run welcome window.

use super::{card, heading, section};
use crate::engine;
use crate::studio::Studio;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(s: &mut Studio, ui: &mut egui::Ui, ctx: &egui::Context) {
    let mut changed = false;
    let mut rescan = false;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        heading(ui, "Settings", "");

        section(ui, "Library folders");
        card(ui, |ui| {
            let mut remove = None;
            for (i, f) in s.cfg.library_folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(f.display().to_string());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        if ui.small_button("Open").clicked() {
                            crate::win::reveal(f);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                s.cfg.library_folders.remove(i);
                changed = true;
                rescan = true;
            }
            ui.horizontal(|ui| {
                if ui.button("＋ Add folder").clicked() {
                    if let Some(p) = crate::win::pick_folder("Add a wallpaper folder") {
                        if !s.cfg.library_folders.contains(&p) {
                            s.cfg.library_folders.push(p);
                            changed = true;
                            rescan = true;
                        }
                    }
                }
                if let Some(ws) = find_workshop_folder() {
                    if !s.cfg.library_folders.contains(&ws) && ui.button("＋ Add Wallpaper Engine workshop folder").on_hover_text(ws.display().to_string()).clicked() {
                        s.cfg.library_folders.push(ws);
                        changed = true;
                        rescan = true;
                    }
                }
            });
            ui.label(RichText::new("Sub-folders are scanned too. Workshop folders (with project.json) and plain video/image files both work.").color(theme::MUTED).size(12.0));
        });

        let g = &mut s.cfg.general;
        section(ui, "General");
        card(ui, |ui| {
            changed |= ui.checkbox(&mut g.start_with_windows, "Start with Windows (wallpaper starts as soon as you log in)").changed();
            changed |= ui.checkbox(&mut g.tray_icon, "Show tray icon").changed();
            changed |= ui.checkbox(&mut g.hide_desktop_icons, "Hide desktop icons").changed();
            ui.horizontal(|ui| {
                ui.label("Volume");
                changed |= ui.add(egui::Slider::new(&mut g.volume, 0..=100).suffix("%")).changed();
                changed |= ui.checkbox(&mut g.muted, "Muted").changed();
            });
        });

        section(ui, "Quality & memory");
        card(ui, |ui| {
            changed |= ui.checkbox(&mut g.hardware_decoding, "Hardware video decoding (recommended: lowest CPU & RAM)").changed();
            changed |= ui.checkbox(&mut g.low_quality, "Low quality mode (faster scaling for weak GPUs / laptops)").changed();
            ui.horizontal(|ui| {
                ui.label("FPS limit for web & scene wallpapers");
                changed |= ui.add(egui::Slider::new(&mut g.fps_limit, 10..=144)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Scene texture quality");
                let cur = g.texture_quality.clone();
                let label = |m: &str| match m {
                    "full" => "Full (original size, more VRAM)",
                    "low" => "Low (half size, weak GPUs)",
                    _ => "Screen (recommended)",
                };
                egui::ComboBox::from_id_salt("tq").selected_text(label(&cur)).show_ui(ui, |ui| {
                    for m in ["screen", "full", "low"] {
                        if ui.selectable_label(cur == m, label(m)).clicked() {
                            g.texture_quality = m.into();
                            changed = true;
                        }
                    }
                });
            });
            changed |= ui.checkbox(&mut g.compress_textures, "Compress scene textures on the GPU (≈4–8× less VRAM)").changed();
            changed |= ui.checkbox(&mut g.mouse_input, "Mouse interaction with web/scene wallpapers").changed();
            changed |= ui.checkbox(&mut g.audio_capture, "Audio-reactive wallpapers (listen to system sound)").changed();
        });

        section(ui, "Hotkeys");
        card(ui, |ui| {
            let h = &mut s.cfg.hotkeys;
            changed |= ui.checkbox(&mut h.enabled, "Enable global hotkeys").changed();
            egui::Grid::new("hk").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for (label, v) in [
                    ("Next wallpaper", &mut h.next),
                    ("Previous wallpaper", &mut h.previous),
                    ("Pause / resume", &mut h.pause),
                    ("Mute / unmute", &mut h.mute),
                    ("Hide / show icons", &mut h.toggle_icons),
                    ("Open LiveWallX", &mut h.open_studio),
                ] {
                    ui.label(label);
                    changed |= ui.add(egui::TextEdit::singleline(v).desired_width(180.0)).changed();
                    ui.end_row();
                }
            });
            ui.label(RichText::new("Format: Ctrl+Alt+Right, Ctrl+Shift+F5, Win+Alt+P …").color(theme::MUTED).size(12.0));
        });

        section(ui, "Video engine");
        card(ui, |ui| {
            let dll = lwx_common::paths::exe_dir().join("libmpv-2.dll");
            if dll.is_file() {
                ui.label(RichText::new("✔ mpv video engine installed").color(theme::OK));
            } else {
                ui.label(RichText::new("✖ libmpv-2.dll is missing — video wallpapers can't play.").color(theme::BAD));
                if ui.button("Download video engine").clicked() {
                    let script = lwx_common::paths::exe_dir().join("tools").join("get-mpv.ps1");
                    let ok = std::process::Command::new("powershell.exe")
                        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                        .arg(&script)
                        .arg("-Restart")
                        .spawn()
                        .is_ok();
                    if !ok {
                        s_toast_later(ui);
                    }
                }
            }
        });

        section(ui, "Advanced");
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Desktop attach mode");
                let cur = g.desktop_mode.clone();
                egui::ComboBox::from_id_salt("dm").selected_text(dm_label(&cur)).show_ui(ui, |ui| {
                    for m in ["auto", "workerw_24h2", "raised", "raised_layered", "legacy"] {
                        if ui.selectable_label(cur == m, dm_label(m)).clicked() {
                            g.desktop_mode = m.into();
                            changed = true;
                        }
                    }
                });
            });
            ui.label(RichText::new(format!(
                "Only change this if the wallpaper doesn't show. Engine is using: {}",
                if s.engine.state.desktop_mode.is_empty() { "—" } else { &s.engine.state.desktop_mode }
            )).color(theme::MUTED).size(12.0));
            ui.horizontal(|ui| {
                if ui.button("Restart engine").clicked() {
                    engine::restart();
                    s.engine.force_poll();
                }
                if ui.button("Stop engine").clicked() {
                    engine::stop();
                    s.engine.force_poll();
                }
                if ui.button("Open data folder").clicked() {
                    crate::win::reveal(&lwx_common::paths::app_dir());
                }
                if ui.button("Open log").clicked() {
                    crate::win::reveal(&lwx_common::paths::log_path());
                }
            });
        });
    });
    if changed {
        s.changed();
    }
    if rescan {
        s.save_now();
        s.rescan(ctx);
    }
}

fn s_toast_later(ui: &mut egui::Ui) {
    ui.label(RichText::new("Couldn't start PowerShell").color(theme::BAD));
}

fn dm_label(m: &str) -> &'static str {
    match m {
        "legacy" => "Classic (Windows 10 / 11 before 24H2)",
        "workerw_24h2" => "Windows 11 24H2+ (WorkerW)",
        "raised" => "Windows 11 24H2+ (Progman)",
        "raised_layered" => "Windows 11 24H2+ (compatibility)",
        _ => "Automatic",
    }
}

/// Look for Steam's Wallpaper Engine workshop folder on common drives.
pub fn find_workshop_folder() -> Option<std::path::PathBuf> {
    let mut roots = vec![
        std::path::PathBuf::from(r"C:\Program Files (x86)\Steam"),
        std::path::PathBuf::from(r"C:\Program Files\Steam"),
    ];
    for d in ['C', 'D', 'E', 'F', 'G'] {
        roots.push(format!(r"{d}:\SteamLibrary").into());
        roots.push(format!(r"{d}:\Steam").into());
        roots.push(format!(r"{d}:\Games\Steam").into());
        roots.push(format!(r"{d}:\Games\SteamLibrary").into());
    }
    roots
        .into_iter()
        .map(|r| r.join(r"steamapps\workshop\content\431960"))
        .find(|p| p.is_dir())
}

/// First-run window.
pub fn welcome(s: &mut Studio, ctx: &egui::Context) {
    let mut open = true;
    egui::Window::new("Welcome to LiveWallX")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label("Live wallpapers behind your desktop icons, with very low RAM use.");
            ui.add_space(8.0);
            ui.label(RichText::new("1. Add the folder with your wallpapers").strong());
            ui.horizontal(|ui| {
                if ui.button("Choose folder…").clicked() {
                    if let Some(p) = crate::win::pick_folder("Choose your wallpaper folder") {
                        s.cfg.library_folders.push(p);
                        s.save_now();
                        s.rescan(ctx);
                    }
                }
                if let Some(ws) = find_workshop_folder() {
                    if !s.cfg.library_folders.contains(&ws) && ui.button("Use Wallpaper Engine workshop folder").clicked() {
                        s.cfg.library_folders.push(ws);
                        s.save_now();
                        s.rescan(ctx);
                    }
                }
            });
            for f in &s.cfg.library_folders {
                ui.label(RichText::new(format!("✔ {}", f.display())).color(theme::OK));
            }
            ui.add_space(6.0);
            ui.label(RichText::new("2. Double-click a wallpaper in the Library to set it").strong());
            ui.label(RichText::new("Right-click for more: set on one monitor, add to a playlist…").color(theme::MUTED));
            ui.add_space(6.0);
            ui.label(RichText::new("3. That's it").strong());
            ui.label(RichText::new("LiveWallX starts with Windows and pauses itself during games. Close this window any time — wallpapers keep playing.").color(theme::MUTED));
            ui.add_space(10.0);
            if ui.add(egui::Button::new("Get started").fill(theme::ACCENT)).clicked() {
                s.welcome = false;
            }
        });
    if !open {
        s.welcome = false;
    }
}
