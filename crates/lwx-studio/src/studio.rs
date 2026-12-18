//! Studio app state, navigation and the status bar.

use crate::engine::{self, Link};
use crate::theme::{self, Scripts};
use crate::thumbs::Thumbs;
use eframe::egui::{self, Color32, RichText};
use lwx_common::config::*;
use lwx_common::ipc::Command;
use lwx_common::library::{self, Kind, ScanResult, Wallpaper};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

pub const WINDOW_TITLE: &str = "LiveWallX";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Library,
    Displays,
    Playlists,
    Performance,
    Editor,
    Settings,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Newest,
    Largest,
}

pub struct Studio {
    pub cfg: Config,
    save_at: Option<Instant>,
    pub scan: ScanResult,
    scanning: Option<Receiver<ScanResult>>,
    pub thumbs: Thumbs,
    pub page: Page,
    pub selected: Option<String>,
    pub search: String,
    pub kind_filter: Option<Kind>,
    pub sort: Sort,
    pub only_favorites: bool,
    pub tag_filter: Option<String>,
    pub engine: Link,
    toast: Option<(String, Instant, Color32)>,
    pub preview_at: Option<Instant>,
    pub playlist_sel: Option<usize>,
    pub monitor_sel: Option<String>,
    pub new_profile_name: String,
    pub apps_cache: Option<(Instant, Vec<String>)>,
    scripts: Scripts,
    pub welcome: bool,
    pub editor: crate::pages::editor::EditorState,
    pub watcher: crate::importer::Watcher,
    /// Compatibility of Wallpaper Engine scenes, by wallpaper id.
    pub compat: std::collections::HashMap<String, lwx_scene::analyze::Compat>,
    compat_rx: Option<Receiver<(String, lwx_scene::analyze::Compat)>>,
    pub show_unsupported: bool,
}

impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>, welcome: bool) -> Studio {
        theme::apply(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx, Scripts::default());
        let cfg = Config::load();
        let mut s = Studio {
            welcome: welcome || cfg.library_folders.is_empty(),
            cfg,
            save_at: None,
            scan: ScanResult::default(),
            scanning: None,
            thumbs: Thumbs::new(&cc.egui_ctx),
            page: Page::Library,
            selected: None,
            search: String::new(),
            kind_filter: None,
            sort: Sort::Name,
            only_favorites: false,
            tag_filter: None,
            engine: Link::default(),
            toast: None,
            preview_at: None,
            playlist_sel: None,
            monitor_sel: None,
            new_profile_name: String::new(),
            apps_cache: None,
            scripts: Scripts::default(),
            editor: Default::default(),
            watcher: crate::importer::Watcher::new(),
            compat: Default::default(),
            compat_rx: None,
            show_unsupported: false,
        };
        s.rescan(&cc.egui_ctx);
        s
    }

    // ------------------------------------------------------------ config

    /// Mark config as changed: saved shortly after and the engine reloads it.
    pub fn changed(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(350));
    }

    pub fn save_now(&mut self) {
        self.save_at = None;
        match self.cfg.save() {
            Ok(()) => {
                engine::send(&Command::Reload);
            }
            Err(e) => self.toast_err(format!("Couldn't save settings: {e}")),
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now(), theme::OK));
    }

    pub fn toast_err(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now(), theme::BAD));
    }

    // ------------------------------------------------------------ library

    pub fn rescan(&mut self, ctx: &egui::Context) {
        let folders = self.cfg.library_folders.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = library::scan(&folders);
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.scanning = Some(rx);
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.is_some()
    }

    pub fn wallpaper(&self, id: &str) -> Option<&Wallpaper> {
        library::find(&self.scan.wallpapers, id)
    }

    pub fn title_of(&self, id: &str) -> String {
        self.wallpaper(id).map(|w| w.title.clone()).unwrap_or_else(|| {
            std::path::Path::new(id)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| id.to_string())
        })
    }

    /// Filtered + sorted list for the library grid.
    pub fn visible_wallpapers(&self) -> Vec<Wallpaper> {
        let q = self.search.to_lowercase();
        let mut v: Vec<Wallpaper> = self
            .scan
            .wallpapers
            .iter()
            .filter(|w| self.kind_filter.is_none_or(|k| w.kind == k))
            .filter(|w| !self.only_favorites || self.cfg.wallpapers.get(&w.id).is_some_and(|s| s.favorite))
            .filter(|w| self.tag_filter.as_ref().is_none_or(|t| w.tags.iter().any(|x| x == t)))
            .filter(|w| {
                q.is_empty()
                    || w.title.to_lowercase().contains(&q)
                    || w.tags.iter().any(|t| t.to_lowercase().contains(&q))
                    || w.description.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        match self.sort {
            Sort::Name => {}
            Sort::Newest => v.sort_by(|a, b| b.modified.cmp(&a.modified)),
            Sort::Largest => v.sort_by(|a, b| b.size.cmp(&a.size)),
        }
        v
    }

    /// Set a wallpaper on one monitor (Some(id)) or all monitors (None).
    pub fn apply_wallpaper(&mut self, id: &str, monitor: Option<String>) {
        let src = Source::Wallpaper(id.to_string());
        match monitor {
            None => {
                if self.cfg.layout == Layout::PerMonitor {
                    // All monitors: clear per-monitor entries, use the fallback.
                    self.cfg.monitors.clear();
                }
                self.cfg.monitors.insert("*".into(), src);
            }
            Some(m) => {
                if self.cfg.layout != Layout::PerMonitor {
                    self.cfg.layout = Layout::PerMonitor;
                }
                self.cfg.monitors.insert(m, src);
            }
        }
        self.save_now();
        let t = self.title_of(id);
        self.toast(format!("Wallpaper set: {t}"));
    }

    pub fn apply_playlist(&mut self, name: &str, monitor: Option<String>) {
        let src = Source::Playlist(name.to_string());
        match monitor {
            None => {
                if self.cfg.layout == Layout::PerMonitor {
                    self.cfg.monitors.clear();
                }
                self.cfg.monitors.insert("*".into(), src);
            }
            Some(m) => {
                self.cfg.layout = Layout::PerMonitor;
                self.cfg.monitors.insert(m, src);
            }
        }
        self.save_now();
        self.toast(format!("Playlist '{name}' is playing"));
    }

    pub fn running_apps(&mut self) -> Vec<String> {
        if let Some((t, v)) = &self.apps_cache {
            if t.elapsed() < Duration::from_secs(5) {
                return v.clone();
            }
        }
        let v = crate::win::windowed_apps();
        self.apps_cache = Some((Instant::now(), v.clone()));
        v
    }

    // ------------------------------------------------------------ ui

    fn nav(&mut self, ui: &mut egui::Ui) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("LiveWallX").size(22.0).strong().color(Color32::WHITE));
        });
        ui.add_space(12.0);
        let items = [
            (Page::Library, "🖼  Library"),
            (Page::Displays, "🖥  Displays"),
            (Page::Playlists, "🔁  Playlists"),
            (Page::Performance, "⚡  Performance"),
            (Page::Editor, "✏  Editor"),
            (Page::Settings, "⚙  Settings"),
            (Page::About, "ℹ  About"),
        ];
        for (p, label) in items {
            let sel = self.page == p;
            let text = RichText::new(label).size(15.0);
            let b = egui::Button::selectable(sel, text).min_size(egui::vec2(ui.available_width(), 36.0));
            if ui.add(b).clicked() {
                self.page = p;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.add_space(10.0);
            self.engine_controls(ui);
        });
    }

    fn engine_controls(&mut self, ui: &mut egui::Ui) {
        let st = &self.engine.state;
        let paused = st.paused_by_user;
        ui.horizontal(|ui| {
            let (txt, col) = if !self.engine.running {
                ("Engine stopped", theme::BAD)
            } else if paused {
                ("Paused", theme::WARN)
            } else if let Some(r) = &st.auto_pause_reason {
                (r.as_str(), theme::WARN)
            } else {
                ("Running", theme::OK)
            };
            ui.label(RichText::new("●").color(col));
            ui.label(RichText::new(txt).color(theme::MUTED));
        });
        ui.horizontal(|ui| {
            if self.engine.running {
                if ui.button(if paused { "▶ Resume" } else { "⏸ Pause" }).clicked() {
                    engine::send(&Command::TogglePause);
                    self.engine.force_poll();
                }
                if ui.button("⏭").on_hover_text("Next wallpaper").clicked() {
                    engine::send(&Command::Next { monitor: None });
                }
                let muted = self.cfg.general.muted;
                if ui.button(if muted { "🔇" } else { "🔊" }).on_hover_text("Mute / unmute").clicked() {
                    self.cfg.general.muted = !muted;
                    self.save_now();
                }
            } else if ui.button("▶ Start engine").clicked() {
                if engine::start() {
                    self.toast("Engine started");
                } else {
                    self.toast_err("Couldn't start LiveWallX.exe");
                }
                self.engine.force_poll();
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let n = self.scan.wallpapers.len();
            ui.label(RichText::new(format!("{n} wallpapers")).color(theme::MUTED));
            if !self.scan.unsupported.is_empty() {
                ui.label(RichText::new(format!("· {} skipped (scene/app)", self.scan.unsupported.len())).color(theme::MUTED))
                    .on_hover_text("Wallpaper Engine scene (.pkg) and application wallpapers are not supported.");
            }
            if self.is_scanning() {
                ui.spinner();
                ui.label(RichText::new("Scanning…").color(theme::MUTED));
            }
            let mons = self.engine.state.monitors.len();
            if mons > 0 {
                ui.label(RichText::new(format!("· {mons} monitor(s)")).color(theme::MUTED));
            }
            if self.engine.state.mpv_missing {
                ui.label(RichText::new("· Video engine missing (see Settings)").color(theme::WARN));
            }
            if let Some(e) = self.engine.state.last_error.clone() {
                ui.label(RichText::new(format!("· {e}")).color(theme::WARN));
            }
            if let Some((msg, t, col)) = &self.toast {
                if t.elapsed() < Duration::from_secs(4) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(msg).color(*col));
                    });
                }
            }
        });
    }
}

impl eframe::App for Studio {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.thumbs.update(ctx);
        self.engine.poll();
        if let Some(rx) = &self.scanning {
            if let Ok(r) = rx.try_recv() {
                // Add fonts for the scripts used in titles (Bangla, Japanese, …).
                let mut sc = Scripts::default();
                for w in &r.wallpapers {
                    sc.merge(Scripts::detect(&w.title));
                }
                if sc != self.scripts {
                    self.scripts = sc;
                    theme::install_fonts(ctx, sc);
                }
                // Check Wallpaper Engine scenes in the background (badges).
                let scenes: Vec<(String, std::path::PathBuf)> = r
                    .wallpapers
                    .iter()
                    .filter(|w| w.kind == Kind::WeScene && !self.compat.contains_key(&w.id))
                    .map(|w| (w.id.clone(), w.file.clone()))
                    .collect();
                if !scenes.is_empty() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let c = ctx.clone();
                    std::thread::spawn(move || {
                        for (id, f) in scenes {
                            if tx.send((id, lwx_scene::analyze::analyze(&f))).is_err() {
                                break;
                            }
                        }
                        c.request_repaint();
                    });
                    self.compat_rx = Some(rx);
                }
                self.scan = r;
                self.scanning = None;
            }
        }
        if let Some(rx) = &self.compat_rx {
            while let Ok((id, c)) = rx.try_recv() {
                self.compat.insert(id, c);
            }
        }
        // New wallpapers pasted into library folders / zips to extract.
        let folders = self.cfg.library_folders.clone();
        self.watcher.poll(&folders, ctx);
        let mut rescan = false;
        while let Ok(ev) = self.watcher.rx.try_recv() {
            match ev {
                crate::importer::Event::Changed => rescan = true,
                crate::importer::Event::Info(m) => self.toast(m),
                crate::importer::Event::Error(m) => self.toast_err(m),
            }
        }
        // Drag & drop onto the window.
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.toast(format!("Adding {} item(s)…", dropped.len()));
            self.watcher.import(dropped, ctx);
        }
        if rescan && !self.is_scanning() {
            self.rescan(ctx);
        }
        if self.save_at.is_some_and(|t| Instant::now() >= t) {
            self.save_now();
        }
        // Keep polling the engine state while open (cheap, once a second).
        ctx.request_repaint_after(Duration::from_millis(1000));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(190.0)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ui, |ui| self.nav(ui));
        egui::Panel::bottom("status")
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(12, 6)))
            .show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| match self.page {
                Page::Library => crate::pages::library::show(self, ui, &ctx),
                Page::Displays => crate::pages::displays::show(self, ui),
                Page::Playlists => crate::pages::playlists::show(self, ui),
                Page::Performance => crate::pages::performance::show(self, ui),
                Page::Editor => crate::pages::editor::show(self, ui, &ctx),
                Page::Settings => crate::pages::settings::show(self, ui, &ctx),
                Page::About => crate::pages::about::show(self, ui),
            });
        if self.welcome {
            crate::pages::settings::welcome(self, &ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.save_at.is_some() {
            self.save_now();
        }
    }
}
