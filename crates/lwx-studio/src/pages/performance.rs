//! Performance: when to pause/stop wallpapers, and per-app rules.

use super::{action_combo, card, heading, section};
use crate::studio::Studio;
use crate::theme;
use eframe::egui::{self, RichText};
use lwx_common::config::{Action, AppRule, RuleCondition};

pub fn show(s: &mut Studio, ui: &mut egui::Ui) {
    let mut changed = false;
    let apps = s.running_apps();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        heading(ui, "Performance", "Wallpapers pause by themselves so games and apps get the full PC.");
        let p = &mut s.cfg.performance;
        card(ui, |ui| {
            egui::Grid::new("perf").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label("A game or app is fullscreen");
                changed |= action_combo(ui, "fs", &mut p.on_fullscreen);
                ui.end_row();
                ui.label("An app is maximized");
                changed |= action_combo(ui, "max", &mut p.on_maximized);
                ui.end_row();
                ui.label("Another app has focus");
                changed |= action_combo(ui, "focus", &mut p.on_other_focused);
                ui.end_row();
                ui.label("On battery");
                changed |= action_combo(ui, "bat", &mut p.on_battery);
                ui.end_row();
                ui.label("Battery saver is on");
                changed |= action_combo(ui, "saver", &mut p.on_battery_saver);
                ui.end_row();
                ui.label("PC locked / Remote Desktop");
                changed |= action_combo(ui, "lock", &mut p.on_locked_or_remote);
                ui.end_row();
            });
            ui.add_space(6.0);
            changed |= ui
                .checkbox(&mut p.per_monitor_pause, "Only pause the monitor the app is on (other monitors keep playing)")
                .changed();
            changed |= ui.checkbox(&mut p.mute_when_other_audio, "Mute wallpapers when another app plays sound").changed();
            ui.horizontal(|ui| {
                ui.label("Free memory after being paused for");
                changed |= ui.add(egui::Slider::new(&mut p.stop_after_paused_minutes, 0..=60).suffix(" min")).changed();
                ui.label(RichText::new("(0 = never)").color(theme::MUTED));
            });
        });

        section(ui, "App rules");
        ui.label(RichText::new("Do something special when a specific app runs, e.g. stop wallpapers while Valorant is open.").color(theme::MUTED));
        let rules = &mut s.cfg.app_rules;
        let mut remove = None;
        card(ui, |ui| {
            if rules.is_empty() {
                ui.label(RichText::new("No rules yet.").color(theme::MUTED));
            }
            egui::Grid::new("rules").num_columns(5).spacing([10.0, 8.0]).show(ui, |ui| {
                for (i, r) in rules.iter_mut().enumerate() {
                    changed |= ui.checkbox(&mut r.enabled, "").changed();
                    changed |= ui.add(egui::TextEdit::singleline(&mut r.process).hint_text("game.exe").desired_width(180.0)).changed();
                    egui::ComboBox::from_id_salt(format!("cond{i}"))
                        .selected_text(cond_label(r.condition))
                        .show_ui(ui, |ui| {
                            for c in [RuleCondition::Running, RuleCondition::Focused, RuleCondition::Fullscreen] {
                                changed |= ui.selectable_value(&mut r.condition, c, cond_label(c)).changed();
                            }
                        });
                    changed |= action_combo(ui, &format!("act{i}"), &mut r.action);
                    if ui.button("✕").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                if ui.button("＋ Add rule").clicked() {
                    rules.push(AppRule { process: String::new(), condition: RuleCondition::Running, action: Action::Stop, enabled: true });
                    changed = true;
                }
                egui::ComboBox::from_id_salt("pickapp").selected_text("＋ From open apps…").width(200.0).show_ui(ui, |ui| {
                    for a in &apps {
                        if ui.selectable_label(false, a).clicked() {
                            rules.push(AppRule { process: a.clone(), condition: RuleCondition::Running, action: Action::Stop, enabled: true });
                            changed = true;
                        }
                    }
                });
            });
        });
        if let Some(i) = remove {
            rules.remove(i);
            changed = true;
        }

        section(ui, "Tips for low RAM");
        card(ui, |ui| {
            ui.label("• Keep hardware decoding on (Settings) — the GPU decodes video, using far less CPU and RAM.");
            ui.label("• 4K/high-bitrate videos use more memory; turn on Low quality mode on weak PCs.");
            ui.label("• Web wallpapers run a small browser (WebView2); video wallpapers are lighter.");
            ui.label("• \"Stop (free memory)\" unloads the wallpaper completely and shows a still frame.");
        });
    });
    if changed {
        s.changed();
    }
}

fn cond_label(c: RuleCondition) -> &'static str {
    match c {
        RuleCondition::Running => "is running",
        RuleCondition::Focused => "is focused",
        RuleCondition::Fullscreen => "is fullscreen",
    }
}
