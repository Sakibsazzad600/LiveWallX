use super::{card, heading};
use crate::studio::Studio;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(s: &mut Studio, ui: &mut egui::Ui) {
    heading(ui, "About LiveWallX", &format!("Version {}", lwx_common::VERSION));
    card(ui, |ui| {
        ui.label("LiveWallX plays live wallpapers (video, web, image and LiveWallX scenes) behind your desktop icons.");
        ui.label("Made in Rust for very low memory use. Video playback by mpv, web wallpapers by Microsoft WebView2.");
        ui.add_space(6.0);
        ui.hyperlink_to("GitHub: Sakibsazzad600/LiveWallX", "https://github.com/Sakibsazzad600/LiveWallX");
    });
    ui.add_space(8.0);
    card(ui, |ui| {
        ui.label(RichText::new("Engine").strong());
        let st = &s.engine.state;
        ui.label(format!("Running: {}", if s.engine.running { "yes" } else { "no" }));
        if s.engine.running {
            ui.label(format!("Version: {}  ·  PID {}", st.version, st.pid));
            ui.label(format!("Desktop mode: {}", st.desktop_mode));
        }
        ui.label(RichText::new(format!("Data folder: {}", lwx_common::paths::app_dir().display())).color(theme::MUTED));
    });
}
