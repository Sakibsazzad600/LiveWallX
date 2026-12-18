pub mod about;
pub mod displays;
pub mod editor;
pub mod library;
pub mod performance;
pub mod playlists;
pub mod settings;

use crate::theme;
use eframe::egui::{self, RichText};
use lwx_common::config::Action;

pub fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(24.0).strong());
    if !sub.is_empty() {
        ui.label(RichText::new(sub).color(theme::MUTED));
    }
    ui.add_space(8.0);
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).size(16.0).strong());
    ui.add_space(2.0);
}

pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::CARD)
        .corner_radius(10)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn action_label(a: Action) -> &'static str {
    match a {
        Action::Keep => "Keep playing",
        Action::Mute => "Mute",
        Action::Pause => "Pause",
        Action::Stop => "Stop (free memory)",
    }
}

/// Combo box for an Action. Returns true if changed.
pub fn action_combo(ui: &mut egui::Ui, id: &str, a: &mut Action) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(action_label(*a))
        .width(170.0)
        .show_ui(ui, |ui| {
            for v in [Action::Keep, Action::Mute, Action::Pause, Action::Stop] {
                changed |= ui.selectable_value(a, v, action_label(v)).changed();
            }
        });
    changed
}

pub fn human_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.1} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1} MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.0} KB", f / 1e3)
    } else {
        format!("{b} B")
    }
}
