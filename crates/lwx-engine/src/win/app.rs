//! The engine's brain: which wallpaper plays where, playlists, pause rules,
//! commands from Studio / tray / hotkeys.

use super::audio::{Capture, Sessions};
use super::desktop::{self, Desktop};
use super::host::Host;
use super::monitors::{self, Monitor};
use super::mouse;
use super::mpv::{self, Mpv};
use super::system;
use super::tray::{self, MenuState, Tray};
use super::util::*;
use super::web::{WebInbox, WebPlayer, WebSpec};
use super::*;
use lwx_common::config::*;
use lwx_common::ipc::Command;
use lwx_common::library::{self, Kind, Wallpaper};
use lwx_common::state::{EngineState, MonitorState};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

enum Player {
    Empty,
    Video(Mpv),
    Image,
    Web(WebPlayer),
    /// Wallpaper Engine scene + its sound layers.
    Scene(Box<super::scene::ScenePlayer>, Vec<Mpv>),
    /// Stopped: a still frame is painted on the host.
    Frozen,
}

impl Player {
    fn is_live(&self) -> bool {
        matches!(self, Player::Video(_) | Player::Web(_) | Player::Scene(..))
    }
}

struct Old {
    player: Player,
    _host: Host,
    since: Instant,
}

/// One wallpaper surface: a monitor, or all monitors in Span layout.
/// Field order matters: players are dropped before their host windows.
struct Slot {
    player: Player,
    old: Option<Old>,
    host: Host,
    key: String,
    monitors: Vec<usize>,
    rect: RECT,
    wall: Option<Wallpaper>,
    action: Action,
    muted: Option<bool>,
    paused_since: Option<Instant>,
    web_id: u64,
    error: Option<String>,
    /// Settings the current scene was loaded with (reload when they change).
    scene_key: String,
}

struct Cursor {
    playlist: String,
    items: Vec<String>,
    order: Vec<usize>,
    pos: usize,
    changed: Instant,
}

impl Cursor {
    fn current(&self) -> Option<&String> {
        self.order.get(self.pos).and_then(|&i| self.items.get(i))
    }
}

pub struct App {
    hwnd: HWND,
    cfg: Config,
    desktop: Option<Desktop>,
    monitors: Vec<Monitor>,
    slots: Vec<Slot>,
    cursors: HashMap<String, Cursor>,
    user_paused: bool,
    icons_hidden: bool,
    locked: bool,
    tray: Tray,
    capture: Option<Capture>,
    sessions: Option<Sessions>,
    procs: HashMap<u32, (u32, String)>,
    procs_at: Option<Instant>,
    hook: Option<mouse::Hook>,
    inbox: WebInbox,
    next_id: u64,
    pub quit: bool,
    mpv_warned: bool,
    other_audio: bool,
    reason: Option<String>,
    last_error: Option<String>,
    previews: HashMap<String, WallpaperSettings>,
    last_state: String,
    library_cache: Option<(Instant, Vec<Wallpaper>)>,
    mouse_timer: bool,
    audio_timer: bool,
    shared: super::scene::Shared,
    media_watch: Option<super::media::MediaWatcher>,
    maxed_by: Option<String>,
    mouse_down: bool,
}

const FRAMES_DIR: &str = "frames";

impl App {
    pub fn new(hwnd: HWND, autostarted: bool) -> App {
        let first_run = !lwx_common::paths::config_path().exists();
        let cfg = Config::load();
        if first_run {
            let _ = cfg.save();
        }
        let mut app = App {
            hwnd,
            icons_hidden: cfg.general.hide_desktop_icons,
            cfg,
            desktop: None,
            monitors: Vec::new(),
            slots: Vec::new(),
            cursors: HashMap::new(),
            user_paused: false,
            locked: false,
            tray: Tray::new(hwnd),
            capture: None,
            sessions: None,
            procs: HashMap::new(),
            procs_at: None,
            hook: None,
            inbox: WebInbox::default(),
            next_id: 1,
            quit: false,
            mpv_warned: false,
            other_audio: false,
            reason: None,
            last_error: None,
            previews: HashMap::new(),
            last_state: String::new(),
            library_cache: None,
            mouse_timer: false,
            audio_timer: false,
            shared: Default::default(),
            media_watch: None,
            maxed_by: None,
            mouse_down: false,
        };
        app.apply_system_settings();
        if first_run || app.cfg.library_folders.is_empty() && app.cfg.monitors.is_empty() && !autostarted {
            system::open_studio(&["--welcome"]);
        }
        app
    }

    pub fn handle(&mut self, ev: Event) {
        match ev {
            Event::Tick => self.tick(),
            Event::Rebuild => self.rebuild(),
            Event::DisplayChanged | Event::TaskbarCreated => {
                if matches!(ev, Event::TaskbarCreated) {
                    let tip = self.tooltip();
                    if self.cfg.general.tray_icon {
                        self.tray.readd(&tip);
                    }
                    // Explorer restarted: our windows are gone with the old desktop.
                    self.desktop = None;
                }
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_REBUILD, 1500, None);
                }
            }
            Event::Mpv => self.mpv_events(),
            Event::Web => self.web_messages(),
            Event::MouseMove => self.mouse_move(),
            Event::MouseClicks => self.mouse_clicks(),
            Event::AudioFrame => self.audio_frame(),
            Event::Tray(m) => self.tray_event(m),
            Event::Hotkey(id) => self.hotkey(id),
            Event::Command(c) => self.command(c),
            Event::Session(code) => {
                match code {
                    7 => self.locked = true,  // WTS_SESSION_LOCK
                    8 => self.locked = false, // WTS_SESSION_UNLOCK
                    _ => {}
                }
                self.evaluate();
            }
            Event::Power => self.evaluate(),
            Event::EndSession => {
                self.quit = true;
            }
            Event::Drain => {}
        }
    }

    // ---------------------------------------------------------------- setup

    fn apply_system_settings(&mut self) {
        system::set_autostart(self.cfg.general.start_with_windows);
        system::register_hotkeys(self.hwnd, &self.cfg.hotkeys);
        if self.cfg.general.tray_icon {
            let tip = self.tooltip();
            self.tray.show(&tip);
        } else {
            self.tray.hide();
        }
    }

    fn tooltip(&self) -> String {
        let mut t = String::from("LiveWallX");
        if self.user_paused {
            t.push_str(" (paused)");
        } else if let Some(r) = &self.reason {
            t.push_str(&format!(" ({r})"));
        }
        t
    }

    /// (Re)create every wallpaper surface: on start, layout change, monitor change,
    /// Explorer restart.
    fn rebuild(&mut self) {
        let mons = monitors::list();
        let desktop_ok = self.desktop.as_ref().is_some_and(|d| d.is_valid());
        let same = desktop_ok && mons == self.monitors && !self.slots.is_empty();
        if same {
            return;
        }
        log!("rebuild: {} monitor(s)", mons.len());
        // Players first, then hosts.
        self.slots.clear();
        self.monitors = mons;
        self.desktop = desktop::find(&self.cfg.general.desktop_mode);
        let Some(d) = self.desktop else {
            self.last_error = Some("Desktop window not found (is Explorer running?)".into());
            log!("desktop not found; will retry");
            return;
        };
        log!("desktop mode: {}", d.mode.name());
        desktop::set_icons_visible(&d, !self.icons_hidden);

        let layout = self.cfg.layout;
        let mut surfaces: Vec<(String, Vec<usize>, RECT)> = Vec::new();
        match layout {
            Layout::Span => surfaces.push(("span".into(), (0..self.monitors.len()).collect(), monitors::virtual_screen())),
            _ => {
                for (i, m) in self.monitors.iter().enumerate() {
                    surfaces.push((m.id.clone(), vec![i], m.rect));
                }
            }
        }
        for (key, mons, rect) in surfaces {
            let Some(host) = Host::new(&d, &rect) else {
                log!("failed to create host for {key}");
                continue;
            };
            self.slots.push(Slot {
                player: Player::Empty,
                old: None,
                host,
                key,
                monitors: mons,
                rect,
                wall: None,
                action: Action::Keep,
                muted: None,
                paused_since: None,
                web_id: 0,
                error: None,
                scene_key: String::new(),
            });
        }
        for i in 0..self.slots.len() {
            self.refresh_slot(i, true);
        }
        self.evaluate();
        self.update_input_hooks();
    }

    /// Re-read config.json and apply what changed.
    fn reload(&mut self) {
        let new = Config::load();
        let full = new.layout != self.cfg.layout || new.general.desktop_mode != self.cfg.general.desktop_mode;
        let icons_changed = new.general.hide_desktop_icons != self.cfg.general.hide_desktop_icons;
        self.cfg = new;
        self.previews.clear();
        self.library_cache = None;
        if icons_changed {
            self.icons_hidden = self.cfg.general.hide_desktop_icons;
            if let Some(d) = &self.desktop {
                desktop::set_icons_visible(d, !self.icons_hidden);
            }
        }
        self.apply_system_settings();
        if full {
            self.desktop = None;
            self.rebuild();
            return;
        }
        for i in 0..self.slots.len() {
            self.refresh_slot(i, false);
        }
        self.evaluate();
        self.update_input_hooks();
    }

    fn cursor_key(&self, slot_key: &str) -> String {
        match self.cfg.layout {
            Layout::PerMonitor => slot_key.to_string(),
            _ => "*".into(),
        }
    }

    fn source_of(&self, slot_key: &str) -> Option<Source> {
        let k = if self.cfg.layout == Layout::Span { "*" } else { slot_key };
        self.cfg.source_for(k).cloned()
    }

    /// Wallpaper id that a slot should show now.
    fn desired(&mut self, slot_key: &str) -> Option<String> {
        match self.source_of(slot_key)? {
            Source::Wallpaper(id) => Some(id),
            Source::Playlist(name) => {
                let pl = self.cfg.playlist(&name)?.clone();
                if pl.items.is_empty() {
                    return None;
                }
                if pl.mode == PlaylistMode::TimeOfDay && !pl.time_slots.is_empty() {
                    let now = local_minute_of_day();
                    let mut slots = pl.time_slots.clone();
                    slots.sort_by_key(|s| s.start_minute);
                    let pick = slots
                        .iter()
                        .rev()
                        .find(|s| s.start_minute <= now)
                        .or(slots.last())
                        .map(|s| s.wallpaper.clone());
                    return pick;
                }
                let ck = self.cursor_key(slot_key);
                let fresh = match self.cursors.get(&ck) {
                    Some(c) => c.playlist != pl.name || c.items != pl.items,
                    None => true,
                };
                if fresh {
                    let mut order: Vec<usize> = (0..pl.items.len()).collect();
                    if pl.shuffle {
                        shuffle(&mut order);
                    }
                    // Keep showing the same item if it is still in the playlist.
                    let keep = self.cursors.get(&ck).and_then(|c| c.current().cloned());
                    let mut pos = keep
                        .and_then(|cur| order.iter().position(|&i| pl.items[i] == cur))
                        .unwrap_or(0);
                    if pl.mode == PlaylistMode::OnStartup && !self.cursors.contains_key(&ck) {
                        pos = load_startup_index(&ck, pl.items.len());
                    }
                    self.cursors.insert(
                        ck.clone(),
                        Cursor { playlist: pl.name.clone(), items: pl.items.clone(), order, pos, changed: Instant::now() },
                    );
                }
                self.cursors.get(&ck).and_then(|c| c.current().cloned())
            }
        }
    }

    /// Make slot `i` show what it should. `force` reloads even if unchanged.
    fn refresh_slot(&mut self, i: usize, force: bool) {
        let key = self.slots[i].key.clone();
        let want = self.desired(&key);
        let current = self.slots[i].wall.as_ref().map(|w| w.id.clone());
        if !force && want == current {
            // Same wallpaper: only settings may have changed.
            self.apply_settings(i);
            return;
        }
        match want {
            Some(id) => match library::load_one(&id) {
                Some(w) => self.start(i, w),
                None => {
                    self.slots[i].error = Some(format!("Wallpaper not found: {id}"));
                    log!("wallpaper not found: {id}");
                    self.stop_slot(i, false);
                }
            },
            None => {
                self.stop_slot(i, false);
                self.slots[i].wall = None;
            }
        }
    }

    fn settings_for(&self, id: &str) -> WallpaperSettings {
        self.previews.get(id).cloned().unwrap_or_else(|| self.cfg.wallpaper_settings(id))
    }

    fn volume_of(&self, id: &str) -> f32 {
        let s = self.settings_for(id);
        self.cfg.general.volume as f32 / 100.0 * s.volume as f32 / 100.0
    }

    // ---------------------------------------------------------------- players

    /// Start wallpaper `w` on slot `i`. The old player keeps showing until the
    /// new one has its first frame (no black flash between wallpapers).
    fn start(&mut self, i: usize, w: Wallpaper) {
        let Some(d) = self.desktop else { return };
        let rect = self.slots[i].rect;
        let Some(new_host) = Host::new(&d, &rect) else { return };
        new_host.bring_above(&d);
        let s = self.settings_for(&w.id);
        let action = self.slots[i].action;
        self.slots[i].error = None;

        let player = self.create_player(&new_host, &w, &s, action, i);
        let had_live = self.slots[i].player.is_live() || self.slots[i].host.has_picture();
        let old_host = std::mem::replace(&mut self.slots[i].host, new_host);
        let old_player = std::mem::replace(&mut self.slots[i].player, player);
        let waits = matches!(self.slots[i].player, Player::Video(_) | Player::Web(_));
        self.slots[i].old = None; // drop any older pending switch
        if had_live && waits {
            self.slots[i].old = Some(Old { player: old_player, _host: old_host, since: Instant::now() });
        } else {
            drop(old_player);
            drop(old_host);
        }
        log!("slot {}: {} ({:?})", self.slots[i].key, w.title, w.kind);
        self.slots[i].wall = Some(w);
        self.slots[i].muted = None;
        self.slots[i].paused_since = None;
        if action == Action::Stop {
            // Rules say stopped: keep only a still image.
            self.slots[i].action = Action::Keep;
            self.apply_action(i, Action::Stop);
        }
        self.update_input_hooks();
    }

    fn create_player(&mut self, host: &Host, w: &Wallpaper, s: &WallpaperSettings, action: Action, i: usize) -> Player {
        match w.kind {
            Kind::Video => {
                if !mpv::available() {
                    self.mpv_missing();
                    self.show_preview(host, w, s);
                    return Player::Empty;
                }
                let paused = action >= Action::Pause;
                let muted = self.cfg.general.muted || action >= Action::Mute;
                let opts = self.mpv_options(s, paused, muted, self.volume_of(&w.id));
                match Mpv::new(host.hwnd.0 as isize, self.hwnd.0 as isize, &opts) {
                    Ok(m) => {
                        m.load(&w.file);
                        Player::Video(m)
                    }
                    Err(e) => {
                        log!("mpv: {e}");
                        self.slots[i].error = Some(e);
                        self.show_preview(host, w, s);
                        Player::Empty
                    }
                }
            }
            Kind::Image => {
                match super::image::load(&w.file, host.width, host.height, s) {
                    Ok(p) => host.set_picture(Some(p)),
                    Err(e) => {
                        log!("image: {e}");
                        self.slots[i].error = Some(e);
                    }
                }
                Player::Image
            }
            Kind::WeScene => {
                let g = &self.cfg.general;
                let quality = match g.texture_quality.as_str() {
                    "full" => lwx_scene::Quality::Full,
                    "low" => lwx_scene::Quality::Low,
                    _ => lwx_scene::Quality::Screen,
                };
                let spec = super::scene::SceneSpec {
                    path: w.file.clone(),
                    width: host.width,
                    height: host.height,
                    fps: g.fps_limit,
                    quality,
                    compress: g.compress_textures,
                    user: library::effective_properties(w, &s.properties),
                    paused: action >= Action::Pause,
                };
                self.slots[i].scene_key = scene_key(&self.cfg, s);
                // Keep the preview visible until the first frame replaces it.
                self.show_preview(host, w, s);
                Player::Scene(Box::new(super::scene::ScenePlayer::new(host.hwnd, spec, self.shared.clone())), vec![])
            }
            Kind::Web | Kind::Scene => {
                let id = self.next_id;
                self.next_id += 1;
                self.slots[i].web_id = id;
                let (root, start, content) = if w.kind == Kind::Scene {
                    let rt = lwx_common::paths::exe_dir().join("runtime").join("scene");
                    let folder = w.file.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                    (rt, "index.html".to_string(), Some(folder))
                } else {
                    let root = w.file.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                    let start = w.file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or("index.html".into());
                    (root, start, None)
                };
                let spec = WebSpec {
                    root,
                    start,
                    content,
                    properties: serde_json::Value::Object(library::effective_properties(w, &s.properties)),
                    fps: self.cfg.general.fps_limit,
                    volume: self.volume_of(&w.id),
                    muted: self.cfg.general.muted || action >= Action::Mute,
                    inbox: &self.inbox,
                    id,
                    notify: self.hwnd.0 as isize,
                };
                match WebPlayer::new(host.hwnd, host.width, host.height, spec) {
                    Ok(mut p) => {
                        if action >= Action::Pause {
                            p.set_paused(true);
                        }
                        Player::Web(p)
                    }
                    Err(e) => {
                        log!("web: {e}");
                        self.slots[i].error = Some(e);
                        self.show_preview(host, w, s);
                        Player::Empty
                    }
                }
            }
        }
    }

    fn show_preview(&self, host: &Host, w: &Wallpaper, s: &WallpaperSettings) {
        if let Some(p) = &w.preview {
            if let Ok(pic) = super::image::load(p, host.width, host.height, s) {
                host.set_picture(Some(pic));
            }
        }
    }

    fn mpv_options(&self, s: &WallpaperSettings, paused: bool, muted: bool, volume: f32) -> Vec<(&'static str, String)> {
        let g = &self.cfg.general;
        let yn = |b: bool| if b { "yes".to_string() } else { "no".to_string() };
        let mut o: Vec<(&'static str, String)> = vec![
            ("vo", "gpu".into()),
            ("hwdec", if g.hardware_decoding { "auto-safe".into() } else { "no".into() }),
            ("loop-file", "inf".into()),
            ("keep-open", "yes".into()),
            ("idle", "yes".into()),
            ("force-window", "yes".into()),
            ("input-default-bindings", "no".into()),
            ("input-vo-keyboard", "no".into()),
            ("input-cursor", "no".into()),
            ("input-media-keys", "no".into()),
            ("cursor-autohide", "no".into()),
            ("osc", "no".into()),
            ("osd-level", "0".into()),
            ("load-scripts", "no".into()),
            ("ytdl", "no".into()),
            ("config", "no".into()),
            ("terminal", "no".into()),
            ("sub-auto", "no".into()),
            ("audio-file-auto", "no".into()),
            ("audio-display", "no".into()),
            ("audio-client-name", "LiveWallX".into()),
            ("image-display-duration", "inf".into()),
            ("cache", "no".into()),
            ("demuxer-max-bytes", "16MiB".into()),
            ("demuxer-max-back-bytes", "1MiB".into()),
            ("vd-lavc-threads", "4".into()),
            ("hr-seek", "no".into()),
            // Never keep the PC awake or show in the taskbar.
            ("stop-screensaver", "no".into()),
            ("taskbar-progress", "no".into()),
            ("background-color", "#000000".into()),
            ("pause", yn(paused)),
            ("mute", yn(muted)),
            ("volume", format!("{}", (volume * 100.0).round())),
        ];
        if g.low_quality {
            o.push(("profile", "fast".into()));
            o.push(("scale", "bilinear".into()));
            o.push(("dscale", "bilinear".into()));
        }
        for (k, v) in video_props(s) {
            o.push((k, v));
        }
        o
    }

    fn apply_settings(&mut self, i: usize) {
        let Some(w) = self.slots[i].wall.clone() else { return };
        let s = self.settings_for(&w.id);
        let vol = self.volume_of(&w.id);
        let fps = self.cfg.general.fps_limit;
        let slot = &mut self.slots[i];
        match &mut slot.player {
            Player::Video(m) => {
                for (k, v) in video_props(&s) {
                    m.set(k, &v);
                }
                m.set("volume", &format!("{}", (vol * 100.0).round()));
                m.set("hwdec", if self.cfg.general.hardware_decoding { "auto-safe" } else { "no" });
            }
            Player::Image => {
                if let Ok(p) = super::image::load(&w.file, slot.host.width, slot.host.height, &s) {
                    slot.host.set_picture(Some(p));
                }
            }
            Player::Web(p) => {
                p.set_properties(&serde_json::Value::Object(library::effective_properties(&w, &s.properties)));
                p.set_fps(fps);
            }
            Player::Scene(p, sounds) => {
                p.send(super::scene::Msg::Fps(fps));
                for m in sounds.iter() {
                    m.set("volume", &format!("{}", (vol * 100.0).round()));
                }
                // Property / quality changes need a reload of the scene.
                if slot.scene_key != scene_key(&self.cfg, &s) {
                    slot.muted = None;
                    self.start(i, w);
                    return;
                }
            }
            _ => {}
        }
        slot.muted = None; // re-apply audio on next evaluate
    }

    fn stop_slot(&mut self, i: usize, keep_frame: bool) {
        let slot = &mut self.slots[i];
        slot.old = None;
        if keep_frame {
            if let Player::Video(m) = &slot.player {
                let dir = lwx_common::paths::app_dir().join(FRAMES_DIR);
                let _ = std::fs::create_dir_all(&dir);
                let file = dir.join(format!("{}.png", sanitize(&slot.key)));
                if m.screenshot(&file) {
                    let s = WallpaperSettings { fit: Fit::Stretch, ..Default::default() };
                    if let Ok(p) = super::image::load(&file, slot.host.width, slot.host.height, &s) {
                        slot.host.set_picture(Some(p));
                    }
                }
            } else if let (Player::Web(_), Some(w)) = (&slot.player, &slot.wall) {
                if let Some(pv) = &w.preview {
                    let s = self.cfg.wallpaper_settings(&w.id);
                    if let Ok(p) = super::image::load(pv, slot.host.width, slot.host.height, &s) {
                        slot.host.set_picture(Some(p));
                    }
                }
            }
            if slot.player.is_live() {
                slot.player = Player::Frozen;
            }
        } else {
            slot.player = Player::Empty;
            slot.host.set_picture(None);
        }
    }

    // ---------------------------------------------------------------- rules

    /// Decide for every slot whether it plays, mutes, pauses or stops.
    fn evaluate(&mut self) {
        let perf = self.cfg.performance.clone();
        let fg = unsafe { GetForegroundWindow() };
        let me = std::process::id();
        let fg_pid = window_pid(fg);
        let fg_exe = process_name(fg_pid).unwrap_or_default();
        let fg_ours = fg_pid == me || fg_exe == "livewallxstudio.exe";
        let fg_shell = desktop::is_shell_window(fg) || fg_ours;
        let fg_mon = monitors::monitor_of_window(&self.monitors, fg);
        let fg_full = !fg_shell && self.is_fullscreen(fg, fg_mon) || exclusive_fullscreen();
        let maxed = if perf.on_maximized != Action::Keep { self.maximized_monitors() } else { HashSet::new() };
        let power = system::power();
        let remote = system::is_remote_session();

        let rules: Vec<AppRule> = self.cfg.app_rules.iter().filter(|r| r.enabled).cloned().collect();
        let need_procs = rules.iter().any(|r| r.condition == RuleCondition::Running) || perf.mute_when_other_audio;
        if need_procs && self.procs_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.procs = system::processes();
            self.procs_at = Some(Instant::now());
        }
        let running: HashSet<String> = self.procs.values().map(|(_, n)| n.clone()).collect();

        if perf.mute_when_other_audio {
            let ours = system::own_process_tree(&self.procs);
            let s = self.sessions.get_or_insert_with(Sessions::new);
            self.other_audio = s.other_playing(&ours);
        } else {
            self.other_audio = false;
        }

        let mut reason: Option<String> = None;
        let now = Instant::now();
        for i in 0..self.slots.len() {
            let mons = self.slots[i].monitors.clone();
            let mine = |m: Option<usize>| !perf.per_monitor_pause || m.is_none_or(|m| mons.contains(&m));
            let mut a = Action::Keep;
            let mut why = |a: &mut Action, b: Action, r: &str| {
                if b > *a {
                    *a = b;
                    reason = Some(r.to_string());
                }
            };
            if self.user_paused {
                why(&mut a, Action::Pause, "paused");
            }
            if self.locked || remote {
                why(&mut a, perf.on_locked_or_remote, "locked");
            }
            if fg_full && mine(fg_mon) {
                why(&mut a, perf.on_fullscreen, "fullscreen app");
            }
            let maxed_here = if perf.per_monitor_pause { mons.iter().any(|m| maxed.contains(m)) } else { !maxed.is_empty() };
            if maxed_here {
                why(&mut a, perf.on_maximized, "maximized app");
            }
            if !fg_shell && mine(fg_mon) {
                why(&mut a, perf.on_other_focused, "other app focused");
            }
            if power.on_battery {
                why(&mut a, perf.on_battery, "on battery");
            }
            if power.saver {
                why(&mut a, perf.on_battery_saver, "battery saver");
            }
            for r in &rules {
                let hit = match r.condition {
                    RuleCondition::Running => running.contains(&r.process.to_ascii_lowercase()),
                    RuleCondition::Focused => fg_exe == r.process.to_ascii_lowercase() && mine(fg_mon),
                    RuleCondition::Fullscreen => fg_full && fg_exe == r.process.to_ascii_lowercase() && mine(fg_mon),
                };
                if hit {
                    why(&mut a, r.action, &format!("app rule: {}", r.process));
                }
            }
            // Long pauses turn into a full stop to give memory back.
            if a >= Action::Pause {
                let since = *self.slots[i].paused_since.get_or_insert(now);
                let mins = perf.stop_after_paused_minutes;
                if a == Action::Pause && mins > 0 && now.duration_since(since) > Duration::from_secs(mins as u64 * 60) {
                    a = Action::Stop;
                }
            } else {
                self.slots[i].paused_since = None;
            }
            self.apply_action(i, a);
        }
        if self.reason != reason {
            self.reason = reason;
            if self.cfg.general.tray_icon {
                let tip = self.tooltip();
                self.tray.show(&tip);
            }
        }
        self.update_input_hooks();
    }

    fn apply_action(&mut self, i: usize, a: Action) {
        let prev = self.slots[i].action;
        if prev == Action::Stop && a != Action::Stop {
            // Bring it back to life.
            self.slots[i].action = a;
            if let Some(w) = self.slots[i].wall.clone() {
                self.start(i, w);
            }
        } else if a == Action::Stop && prev != Action::Stop {
            self.stop_slot(i, true);
            self.slots[i].action = a;
            return;
        }
        self.slots[i].action = a;
        let paused = a >= Action::Pause;
        let id = self.slots[i].wall.as_ref().map(|w| w.id.clone()).unwrap_or_default();
        let vol = self.volume_of(&id);
        let muted = self.cfg.general.muted || a >= Action::Mute || (self.other_audio && self.cfg.performance.mute_when_other_audio);
        let slot = &mut self.slots[i];
        match &mut slot.player {
            Player::Video(m) => {
                if prev != a || slot.muted.is_none() {
                    m.set("pause", if paused { "yes" } else { "no" });
                }
                if slot.muted != Some(muted) {
                    m.set("mute", if muted { "yes" } else { "no" });
                    m.set("volume", &format!("{}", (vol * 100.0).round()));
                }
            }
            Player::Web(p) => {
                p.set_paused(paused);
                if slot.muted != Some(muted) {
                    p.set_audio(vol, muted);
                }
            }
            Player::Scene(p, sounds) => {
                p.set_paused(paused);
                for m in sounds.iter() {
                    if prev != a || slot.muted.is_none() {
                        m.set("pause", if paused { "yes" } else { "no" });
                    }
                    if slot.muted != Some(muted) {
                        m.set("mute", if muted { "yes" } else { "no" });
                        m.set("volume", &format!("{}", (vol * 100.0).round()));
                    }
                }
            }
            _ => {}
        }
        slot.muted = Some(muted);
    }

    fn is_fullscreen(&self, hwnd: HWND, mon: Option<usize>) -> bool {
        let Some(m) = mon.and_then(|m| self.monitors.get(m)) else { return false };
        if is_cloaked(hwnd) || unsafe { !IsWindowVisible(hwnd).as_bool() } {
            return false;
        }
        let r = window_rect(hwnd);
        r.left <= m.rect.left && r.top <= m.rect.top && r.right >= m.rect.right && r.bottom >= m.rect.bottom
    }

    /// Monitors covered by a real maximized or borderless-fullscreen window.
    /// Our own windows (engine and Studio), tool windows, click-through overlays
    /// (GPU/recording overlays, Game Bar…) and untitled helper windows don't count.
    fn maximized_monitors(&mut self) -> HashSet<usize> {
        struct Ctx<'a> {
            mons: &'a [Monitor],
            out: HashSet<usize>,
            me: u32,
            fg: HWND,
            who: Option<String>,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let ctx = unsafe { &mut *(lp.0 as *mut Ctx) };
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    return true.into();
                }
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0
                    || is_cloaked(hwnd)
                    || desktop::is_shell_window(hwnd)
                {
                    return true.into();
                }
                let pid = window_pid(hwnd);
                if pid == ctx.me || process_name(pid).is_some_and(|n| n == "livewallxstudio.exe") {
                    return true.into();
                }
                let mut title = [0u16; 256];
                let n = GetWindowTextW(hwnd, &mut title);
                if n <= 0 {
                    return true.into();
                }
                let zoomed = IsZoomed(hwnd).as_bool();
                if let Some(m) = monitors::monitor_of_window(ctx.mons, hwnd) {
                    let r = window_rect(hwnd);
                    let mr = ctx.mons[m].rect;
                    let covers = r.left <= mr.left && r.top <= mr.top && r.right >= mr.right && r.bottom >= mr.bottom;
                    // A window that merely covers the screen counts only while it's
                    // in front (borderless games/players); maximized windows always.
                    if zoomed || (covers && hwnd == ctx.fg) {
                        if ctx.who.is_none() {
                            let t = String::from_utf16_lossy(&title[..n as usize]);
                            ctx.who = Some(format!("{} \"{}\"", process_name(pid).unwrap_or_default(), t));
                        }
                        ctx.out.insert(m);
                    }
                }
            }
            true.into()
        }
        let fg = unsafe { GetForegroundWindow() };
        let mut ctx = Ctx { mons: &self.monitors, out: HashSet::new(), me: std::process::id(), fg, who: None };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut _ as isize));
        }
        if ctx.who != self.maxed_by {
            if let Some(w) = &ctx.who {
                crate::log!("maximized window: {w}");
            }
            self.maxed_by = ctx.who.clone();
        }
        ctx.out
    }

    // ---------------------------------------------------------------- timers & events

    fn tick(&mut self) {
        // Desktop gone (Explorer crashed) -> rebuild.
        if self.desktop.as_ref().is_none_or(|d| !d.is_valid()) {
            self.desktop = None;
            self.rebuild();
        }
        self.evaluate();
        self.playlists_tick();
        // Finish smooth switches that never reported "ready".
        for s in &mut self.slots {
            if s.old.as_ref().is_some_and(|o| o.since.elapsed() > Duration::from_secs(3)) {
                s.old = None;
            }
        }
        self.poll_scenes();
        // Errors from players.
        if let Some(e) = self.slots.iter().find_map(|s| s.error.clone()) {
            self.last_error = Some(e);
        }
    }

    /// Finish loading scenes: start their sound layers, report errors.
    fn poll_scenes(&mut self) {
        let mpv_ok = mpv::available();
        let notify = self.hwnd.0 as isize;
        let mut changed = false;
        for s in &mut self.slots {
            let Player::Scene(p, sounds) = &mut s.player else { continue };
            let was_loaded = p.loaded.is_some();
            p.poll();
            if let Some(e) = p.error.take() {
                log!("scene failed: {e}");
                s.error = Some(format!("Scene can't be shown: {e}"));
                s.old = None;
                continue;
            }
            if !was_loaded {
                if let Some(l) = &p.loaded {
                    changed = true;
                    s.old = None;
                    s.host.set_picture(None);
                    if mpv_ok {
                        for (bytes, ext, vol, looping) in &l.sounds {
                            let file = cache_sound(bytes, ext);
                            let opts: Vec<(&str, String)> = vec![
                                ("loop-file", if *looping { "inf".into() } else { "no".into() }),
                                ("volume", format!("{}", (vol * 100.0).round())),
                                ("mute", "yes".into()),
                                ("pause", "yes".into()),
                                ("config", "no".into()),
                                ("terminal", "no".into()),
                                ("audio-client-name", "LiveWallX".into()),
                            ];
                            if let (Some(f), Ok(m)) = (file, Mpv::new_audio(notify, &opts)) {
                                m.load(&f);
                                sounds.push(m);
                            }
                        }
                    }
                    s.muted = None; // apply mute/pause to the new sounds
                    if !l.warnings.is_empty() {
                        s.error = Some(format!("Partly supported: {}", l.warnings.first().cloned().unwrap_or_default()));
                    }
                }
            }
        }
        if changed {
            self.evaluate();
            self.update_input_hooks();
        }
    }

    fn playlists_tick(&mut self) {
        let mut advance: Vec<String> = Vec::new();
        for (ck, c) in &self.cursors {
            let Some(pl) = self.cfg.playlist(&c.playlist) else { continue };
            if pl.mode == PlaylistMode::Timer && pl.interval_minutes > 0 {
                if c.changed.elapsed() >= Duration::from_secs(pl.interval_minutes as u64 * 60) {
                    advance.push(ck.clone());
                }
            }
        }
        for ck in advance {
            // Don't change wallpapers nobody can see.
            let visible = self.slots.iter().any(|s| self.cursor_key(&s.key) == ck && s.action < Action::Pause);
            if visible {
                self.step_cursor(&ck, 1);
            } else if let Some(c) = self.cursors.get_mut(&ck) {
                c.changed = Instant::now();
            }
        }
        // Time-of-day playlists: refresh_slot picks the right slot by itself.
        let tod: Vec<usize> = (0..self.slots.len())
            .filter(|&i| {
                matches!(self.source_of(&self.slots[i].key), Some(Source::Playlist(ref n))
                    if self.cfg.playlist(n).is_some_and(|p| p.mode == PlaylistMode::TimeOfDay))
            })
            .collect();
        for i in tod {
            self.refresh_slot(i, false);
        }
    }

    fn step_cursor(&mut self, ck: &str, dir: i32) {
        let Some(c) = self.cursors.get_mut(ck) else { return };
        let n = c.order.len();
        if n == 0 {
            return;
        }
        c.pos = ((c.pos as i64 + dir as i64).rem_euclid(n as i64)) as usize;
        if c.pos == 0 && dir > 0 {
            if let Some(pl) = self.cfg.playlist(&c.playlist) {
                if pl.shuffle {
                    shuffle(&mut c.order);
                }
            }
        }
        c.changed = Instant::now();
        save_startup_index(ck, c.pos);
        let targets: Vec<usize> = (0..self.slots.len()).filter(|&i| self.cursor_key(&self.slots[i].key) == ck).collect();
        for i in targets {
            self.refresh_slot(i, false);
        }
    }

    /// Next/previous: playlist item, or the next wallpaper of the library.
    fn next(&mut self, monitor: Option<String>, dir: i32) {
        let keys: Vec<String> = self
            .slots
            .iter()
            .filter(|s| monitor.as_ref().is_none_or(|m| &s.key == m || s.key == "span"))
            .map(|s| s.key.clone())
            .collect();
        let mut done = HashSet::new();
        let mut changed_cfg = false;
        for key in keys {
            let ck = self.cursor_key(&key);
            if !done.insert(ck.clone()) {
                continue;
            }
            match self.source_of(&key) {
                Some(Source::Playlist(_)) => self.step_cursor(&ck, dir),
                Some(Source::Wallpaper(id)) => {
                    let lib = self.library();
                    if lib.is_empty() {
                        continue;
                    }
                    let pos = lib.iter().position(|w| w.id == id).unwrap_or(0) as i64;
                    let next = &lib[((pos + dir as i64).rem_euclid(lib.len() as i64)) as usize];
                    let cfg_key = if self.cfg.layout == Layout::PerMonitor { key.clone() } else { "*".into() };
                    self.cfg.monitors.insert(cfg_key, Source::Wallpaper(next.id.clone()));
                    changed_cfg = true;
                }
                None => {}
            }
        }
        if changed_cfg {
            let _ = self.cfg.save();
            for i in 0..self.slots.len() {
                self.refresh_slot(i, false);
            }
        }
    }

    fn library(&mut self) -> Vec<Wallpaper> {
        if let Some((t, l)) = &self.library_cache {
            if t.elapsed() < Duration::from_secs(60) {
                return l.clone();
            }
        }
        let l = library::scan(&self.cfg.library_folders).wallpapers;
        self.library_cache = Some((Instant::now(), l.clone()));
        l
    }

    fn mpv_events(&mut self) {
        for s in &mut self.slots {
            if let Player::Video(m) = &s.player {
                for ev in m.drain() {
                    match ev {
                        mpv::Event::Ready => {
                            s.old = None;
                            s.host.set_picture(None);
                        }
                        mpv::Event::Error(code) => {
                            let title = s.wall.as_ref().map(|w| w.title.clone()).unwrap_or_default();
                            s.error = Some(format!("Can't play '{title}' (mpv error {code})"));
                            s.old = None;
                        }
                        mpv::Event::FileLoaded => {}
                    }
                }
            }
            if let Some(o) = &s.old {
                if let Player::Video(m) = &o.player {
                    let _ = m.drain();
                }
            }
        }
    }

    fn web_messages(&mut self) {
        let msgs: Vec<(u64, String)> = self.inbox.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for (id, msg) in msgs {
            let Some(slot) = self.slots.iter_mut().find(|s| s.web_id == id) else { continue };
            match msg.as_str() {
                "loaded" => slot.old = None,
                "audio:on" => {
                    if let Player::Web(p) = &mut slot.player {
                        p.wants_audio = true;
                    }
                }
                "media:on" => {
                    if let Player::Web(p) = &mut slot.player {
                        p.wants_media = true;
                    }
                }
                _ => {}
            }
        }
        self.update_input_hooks();
    }

    /// Start/stop the mouse hook and audio capture depending on what is showing.
    fn update_input_hooks(&mut self) {
        let active_web = |s: &Slot| matches!(s.player, Player::Web(_) | Player::Scene(..)) && s.action < Action::Pause;
        let want_mouse = self.cfg.general.mouse_input && self.slots.iter().any(active_web);
        if want_mouse && self.hook.is_none() {
            self.hook = mouse::Hook::install(self.hwnd);
        } else if !want_mouse {
            self.hook = None;
        }
        if want_mouse != self.mouse_timer {
            unsafe {
                if want_mouse {
                    SetTimer(Some(self.hwnd), TIMER_MOUSE, 16, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), TIMER_MOUSE);
                }
            }
            self.mouse_timer = want_mouse;
        }

        let want_audio = self.cfg.general.audio_capture
            && self.slots.iter().any(|s| {
                s.action < Action::Pause
                    && match &s.player {
                        Player::Web(p) => p.wants_audio,
                        Player::Scene(p, _) => p.loaded.as_ref().is_some_and(|l| l.wants_audio),
                        _ => false,
                    }
            });
        let want_media = self.slots.iter().any(|s| {
            s.action < Action::Pause
                && match &s.player {
                    Player::Web(p) => p.wants_media,
                    Player::Scene(p, _) => p.loaded.as_ref().is_some_and(|l| l.wants_media),
                    _ => false,
                }
        });
        if want_media && self.media_watch.is_none() {
            self.media_watch = Some(super::media::MediaWatcher::start(self.shared.media.clone()));
        } else if !want_media && self.media_watch.is_some() {
            self.media_watch = None;
        }
        if want_audio && self.capture.is_none() {
            self.capture = Some(Capture::start());
        } else if !want_audio && self.capture.is_some() {
            self.capture = None;
        }
        if want_audio != self.audio_timer {
            unsafe {
                if want_audio {
                    SetTimer(Some(self.hwnd), TIMER_AUDIO, 33, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), TIMER_AUDIO);
                }
            }
            self.audio_timer = want_audio;
        }
    }

    fn audio_frame(&mut self) {
        let Some(c) = &self.capture else { return };
        let bands = c.snapshot();
        if let Ok(mut a) = self.shared.audio.lock() {
            *a = bands;
        }
        let mut js = String::with_capacity(1200);
        js.push_str("window.__lwx&&__lwx.audio([");
        for (i, v) in bands.iter().enumerate() {
            if i > 0 {
                js.push(',');
            }
            js.push_str(&format!("{:.3}", v));
        }
        js.push_str("])");
        for s in &self.slots {
            if s.action >= Action::Pause {
                continue;
            }
            if let Player::Web(p) = &s.player {
                if p.wants_audio {
                    p.eval(&js);
                }
            }
        }
    }

    /// Which slot is under a screen point, if the desktop is visible there.
    fn desktop_slot_at(&self, x: i32, y: i32) -> Option<usize> {
        let under = unsafe { WindowFromPoint(POINT { x, y }) };
        let cls = class_name(under);
        if !matches!(cls.as_str(), "SysListView32" | "SHELLDLL_DefView" | "WorkerW" | "Progman" | "LiveWallX.Host") {
            return None;
        }
        self.slots.iter().position(|s| contains(&s.rect, x, y))
    }

    fn mouse_move(&mut self) {
        if !mouse::MOVED.swap(false, Ordering::Relaxed) {
            return;
        }
        let (x, y) = (mouse::X.load(Ordering::Relaxed), mouse::Y.load(Ordering::Relaxed));
        if let Some(i) = self.desktop_slot_at(x, y) {
            let s = &self.slots[i];
            if let Player::Web(p) = &s.player {
                p.eval(&format!("window.__lwx&&__lwx.mouse('move',{},{})", x - s.rect.left, y - s.rect.top));
            }
            if let Player::Scene(p, _) = &s.player {
                p.send(super::scene::Msg::Mouse(norm(&s.rect, x, y), self.mouse_down));
            }
        }
    }

    fn mouse_clicks(&mut self) {
        let clicks: Vec<mouse::Click> = mouse::CLICKS.with(|c| std::mem::take(&mut *c.borrow_mut()));
        for c in clicks {
            let (kind, x, y, b) = match c {
                mouse::Click::Down(x, y, b) => ("down", x, y, b),
                mouse::Click::Up(x, y, b) => ("up", x, y, b),
            };
            if b == 0 {
                self.mouse_down = kind == "down";
            }
            if let Some(i) = self.desktop_slot_at(x, y) {
                let s = &self.slots[i];
                if let Player::Web(p) = &s.player {
                    p.eval(&format!("window.__lwx&&__lwx.mouse('{kind}',{},{},{b})", x - s.rect.left, y - s.rect.top));
                }
                if let Player::Scene(p, _) = &s.player {
                    let pos = norm(&s.rect, x, y);
                    p.send(super::scene::Msg::Mouse(pos, self.mouse_down));
                    if kind == "up" && b == 0 {
                        p.send(super::scene::Msg::Click(pos));
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- commands

    pub fn command(&mut self, c: Command) {
        match c {
            Command::Reload => self.reload(),
            Command::Next { monitor } => self.next(monitor, 1),
            Command::Previous { monitor } => self.next(monitor, -1),
            Command::TogglePause => {
                self.user_paused = !self.user_paused;
                self.evaluate();
            }
            Command::SetPaused { paused } => {
                self.user_paused = paused;
                self.evaluate();
            }
            Command::ToggleMute => {
                self.cfg.general.muted = !self.cfg.general.muted;
                let _ = self.cfg.save();
                for s in &mut self.slots {
                    s.muted = None;
                }
                self.evaluate();
            }
            Command::ToggleIcons => {
                self.icons_hidden = !self.icons_hidden;
                self.cfg.general.hide_desktop_icons = self.icons_hidden;
                let _ = self.cfg.save();
                if let Some(d) = &self.desktop {
                    desktop::set_icons_visible(d, !self.icons_hidden);
                }
            }
            Command::PreviewSettings { wallpaper, settings } => {
                self.previews.insert(wallpaper.clone(), settings);
                for i in 0..self.slots.len() {
                    if self.slots[i].wall.as_ref().is_some_and(|w| w.id == wallpaper) {
                        self.apply_settings(i);
                    }
                }
                self.evaluate();
            }
            Command::RefreshState => self.last_state.clear(),
            Command::Quit => self.quit = true,
        }
    }

    fn tray_event(&mut self, m: u32) {
        match m {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => system::open_studio(&[]),
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let names: Vec<String> = self.cfg.profiles.iter().map(|p| p.name.clone()).collect();
                let st = MenuState {
                    paused: self.user_paused,
                    muted: self.cfg.general.muted,
                    icons_hidden: self.icons_hidden,
                    profiles: names.iter().map(|s| s.as_str()).collect(),
                };
                let cmd = self.tray.menu(&st);
                match cmd {
                    tray::ID_OPEN => system::open_studio(&[]),
                    tray::ID_PAUSE => self.command(Command::TogglePause),
                    tray::ID_MUTE => self.command(Command::ToggleMute),
                    tray::ID_NEXT => self.command(Command::Next { monitor: None }),
                    tray::ID_PREV => self.command(Command::Previous { monitor: None }),
                    tray::ID_ICONS => self.command(Command::ToggleIcons),
                    tray::ID_EXIT => self.quit = true,
                    n if n >= tray::ID_PROFILE_BASE => self.apply_profile((n - tray::ID_PROFILE_BASE) as usize),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn apply_profile(&mut self, idx: usize) {
        let Some(p) = self.cfg.profiles.get(idx).cloned() else { return };
        self.cfg.layout = p.layout;
        self.cfg.monitors = p.monitors;
        let _ = self.cfg.save();
        self.reload();
    }

    fn hotkey(&mut self, id: i32) {
        match id {
            system::HK_NEXT => self.command(Command::Next { monitor: None }),
            system::HK_PREV => self.command(Command::Previous { monitor: None }),
            system::HK_PAUSE => self.command(Command::TogglePause),
            system::HK_MUTE => self.command(Command::ToggleMute),
            system::HK_ICONS => self.command(Command::ToggleIcons),
            system::HK_STUDIO => system::open_studio(&[]),
            _ => {}
        }
    }

    fn mpv_missing(&mut self) {
        if self.mpv_warned {
            return;
        }
        self.mpv_warned = true;
        let err = mpv::load_error().unwrap_or_default();
        log!("libmpv missing: {err}");
        self.last_error = Some("Video engine (libmpv-2.dll) is missing".into());
        self.flush_state();
        let script = lwx_common::paths::exe_dir().join("tools").join("get-mpv.ps1");
        let r = message_box(
            "Video wallpapers need the mpv video engine (libmpv-2.dll), which is not installed yet.\n\n\
             Download it now? (about 30 MB, from the official mpv Windows builds on GitHub)\n\n\
             LiveWallX will restart when it is done.",
            "LiveWallX",
            MB_YESNO | MB_ICONQUESTION,
        );
        if r == IDYES && script.is_file() {
            let ok = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script)
                .arg("-Restart")
                .spawn()
                .is_ok();
            if ok {
                self.quit = true;
            }
        }
    }

    // ---------------------------------------------------------------- state

    pub fn flush_state(&mut self) {
        let st = EngineState {
            running: true,
            pid: std::process::id(),
            version: lwx_common::VERSION.into(),
            monitors: self
                .monitors
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let slot = self.slots.iter().find(|s| s.monitors.contains(&i));
                    MonitorState {
                        id: m.id.clone(),
                        index: i + 1,
                        primary: m.primary,
                        x: m.rect.left,
                        y: m.rect.top,
                        width: rect_w(&m.rect),
                        height: rect_h(&m.rect),
                        wallpaper: slot.and_then(|s| s.wall.as_ref().map(|w| w.id.clone())),
                        title: slot.and_then(|s| s.wall.as_ref().map(|w| w.title.clone())),
                        status: slot
                            .map(|s| match s.action {
                                Action::Keep => "playing",
                                Action::Mute => "muted",
                                Action::Pause => "paused",
                                Action::Stop => "stopped",
                            })
                            .unwrap_or("empty")
                            .into(),
                    }
                })
                .collect(),
            paused_by_user: self.user_paused,
            muted: self.cfg.general.muted,
            icons_hidden: self.icons_hidden,
            auto_pause_reason: self.reason.clone(),
            mpv_missing: !mpv::available() && self.mpv_warned,
            last_error: self.last_error.clone(),
            desktop_mode: self.desktop.map(|d| d.mode.name().to_string()).unwrap_or_default(),
        };
        let s = serde_json::to_string(&st).unwrap_or_default();
        if s != self.last_state {
            st.save();
            self.last_state = s;
        }
    }

    pub fn shutdown(mut self) {
        self.hook = None;
        self.capture = None;
        self.slots.clear();
        if let Some(d) = &self.desktop {
            desktop::set_icons_visible(d, true);
        }
        self.tray.hide();
        let st = EngineState { running: false, ..Default::default() };
        st.save();
    }
}

/// Screen point -> 0..1 inside a slot.
fn norm(r: &RECT, x: i32, y: i32) -> [f32; 2] {
    [(x - r.left) as f32 / rect_w(r).max(1) as f32, (y - r.top) as f32 / rect_h(r).max(1) as f32]
}

/// Settings that require reloading a scene when they change.
fn scene_key(cfg: &Config, s: &WallpaperSettings) -> String {
    format!("{}|{}|{}", serde_json::to_string(&s.properties).unwrap_or_default(), cfg.general.texture_quality, cfg.general.compress_textures)
}

/// Sound files inside scene packages are written once to the cache for mpv.
fn cache_sound(bytes: &[u8], ext: &str) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes[..bytes.len().min(65536)].hash(&mut h);
    let dir = lwx_common::paths::app_dir().join("cache").join("sounds");
    let f = dir.join(format!("{:016x}.{}", h.finish(), ext.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()));
    if !f.is_file() {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&f, bytes).ok()?;
    }
    Some(f)
}

/// mpv properties that come from per-wallpaper settings.
fn video_props(s: &WallpaperSettings) -> Vec<(&'static str, String)> {
    let (keepaspect, panscan, unscaled) = match s.fit {
        Fit::Fill => ("yes", "1.0", "no"),
        Fit::Fit => ("yes", "0.0", "no"),
        Fit::Stretch => ("no", "0.0", "no"),
        Fit::Center => ("yes", "0.0", "yes"),
    };
    vec![
        ("keepaspect", keepaspect.into()),
        ("panscan", panscan.into()),
        ("video-unscaled", unscaled.into()),
        ("video-align-x", format!("{:.2}", s.align_x.clamp(-1.0, 1.0))),
        ("video-align-y", format!("{:.2}", s.align_y.clamp(-1.0, 1.0))),
        ("speed", format!("{:.2}", s.speed.clamp(0.1, 4.0))),
        ("brightness", s.brightness.clamp(-100, 100).to_string()),
        ("contrast", s.contrast.clamp(-100, 100).to_string()),
        ("saturation", s.saturation.clamp(-100, 100).to_string()),
        ("gamma", s.gamma.clamp(-100, 100).to_string()),
        ("vf", if s.mirror { "hflip".into() } else { String::new() }),
    ]
}

/// Exclusive fullscreen D3D games / presentation mode.
fn exclusive_fullscreen() -> bool {
    unsafe {
        match SHQueryUserNotificationState() {
            Ok(st) => st == QUNS_RUNNING_D3D_FULL_SCREEN || st == QUNS_PRESENTATION_MODE,
            Err(_) => false,
        }
    }
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn startup_file() -> PathBuf {
    lwx_common::paths::app_dir().join("playlist_positions.json")
}

fn load_startup_index(key: &str, len: usize) -> usize {
    let map: HashMap<String, usize> = std::fs::read(startup_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let next = map.get(key).map(|p| p + 1).unwrap_or(0);
    let idx = if len == 0 { 0 } else { next % len };
    save_startup_index(key, idx);
    idx
}

fn save_startup_index(key: &str, pos: usize) {
    let mut map: HashMap<String, usize> = std::fs::read(startup_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    map.insert(key.to_string(), pos);
    if let Ok(d) = serde_json::to_vec(&map) {
        let _ = lwx_common::write_atomic(&startup_file(), &d);
    }
}
