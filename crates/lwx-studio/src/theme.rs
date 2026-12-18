//! Look & feel, and fonts (adds system fonts for Bangla / CJK titles when needed).

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(110, 92, 255);
pub const ACCENT_2: Color32 = Color32::from_rgb(0, 190, 255);
pub const BG: Color32 = Color32::from_rgb(17, 18, 24);
pub const PANEL: Color32 = Color32::from_rgb(24, 26, 34);
pub const CARD: Color32 = Color32::from_rgb(32, 35, 46);
pub const MUTED: Color32 = Color32::from_rgb(150, 155, 175);
pub const OK: Color32 = Color32::from_rgb(70, 200, 120);
pub const WARN: Color32 = Color32::from_rgb(240, 180, 60);
pub const BAD: Color32 = Color32::from_rgb(240, 90, 90);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = CARD;
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT_2;
    let r = CornerRadius::same(8);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(45, 48, 64);
    v.widgets.active.weak_bg_fill = ACCENT;
    v.window_corner_radius = CornerRadius::same(12);
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    ctx.set_global_style(style);
}

/// Scripts that need extra fonts.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Scripts {
    pub cjk: bool,
    pub bengali: bool,
    pub other_indic: bool,
}

impl Scripts {
    pub fn detect(text: &str) -> Scripts {
        let mut s = Scripts::default();
        for c in text.chars() {
            match c as u32 {
                0x0980..=0x09FF => s.bengali = true,
                0x0900..=0x097F | 0x0A00..=0x0DFF => s.other_indic = true,
                0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xFF00..=0xFFEF => s.cjk = true,
                _ => {}
            }
        }
        s
    }
    pub fn merge(&mut self, o: Scripts) {
        self.cjk |= o.cjk;
        self.bengali |= o.bengali;
        self.other_indic |= o.other_indic;
    }
}

/// Install fallback fonts from Windows only for scripts actually used
/// (a CJK font alone is ~15 MB of RAM, so we don't load it unless needed).
pub fn install_fonts(ctx: &egui::Context, scripts: Scripts) {
    let dir = crate::win::fonts_dir();
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, files: &[&str]| {
        for f in files {
            if let Ok(bytes) = std::fs::read(dir.join(f)) {
                defs.font_data.insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
                for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                    defs.families.entry(fam).or_default().push(name.to_string());
                }
                return;
            }
        }
    };
    if scripts.bengali || scripts.other_indic {
        add("indic", &["Nirmala.ttc", "Nirmala.ttf", "NirmalaUI.ttf", "vrinda.ttf"]);
    }
    if scripts.cjk {
        add("cjk", &["YuGothM.ttc", "msyh.ttc", "malgun.ttf", "simsun.ttc"]);
    }
    ctx.set_fonts(defs);
}
