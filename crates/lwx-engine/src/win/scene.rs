//! Wallpaper Engine scene player: one render thread per wallpaper slot with
//! its own OpenGL context on the host window. The thread sleeps (no GPU work)
//! while paused and frees every GPU resource when stopped.

use lwx_scene::{Inputs, Media, Options, Quality, SceneRenderer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::OpenGL::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, w};

pub enum Msg {
    Paused(bool),
    Fps(u32),
    Mouse([f32; 2], bool),
    Click([f32; 2]),
    Quit,
}

/// What the render thread reports back once the scene is loaded.
pub struct Loaded {
    pub sounds: Vec<(Vec<u8>, String, f32, bool)>,
    pub wants_audio: bool,
    pub wants_media: bool,
    pub warnings: Vec<String>,
}

pub struct ScenePlayer {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
    pub loaded: Option<Loaded>,
    rx_loaded: Receiver<Result<Loaded, String>>,
    pub error: Option<String>,
    paused: bool,
}

/// Shared live data (audio spectrum, media info) for all scene threads.
#[derive(Clone)]
pub struct Shared {
    pub audio: Arc<Mutex<[f32; 128]>>,
    pub media: Arc<Mutex<Media>>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared { audio: Arc::new(Mutex::new([0.0; 128])), media: Default::default() }
    }
}

pub struct SceneSpec {
    pub path: std::path::PathBuf,
    pub width: i32,
    pub height: i32,
    pub fps: u32,
    pub quality: Quality,
    pub compress: bool,
    pub user: serde_json::Map<String, serde_json::Value>,
    pub paused: bool,
}

type WglCreateContextAttribs = unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC;
type WglSwapInterval = unsafe extern "system" fn(i32) -> i32;

struct GlWindow {
    hwnd: HWND,
    hdc: HDC,
    ctx: HGLRC,
}

impl GlWindow {
    unsafe fn new(hwnd: HWND) -> Result<GlWindow, String> {
        unsafe {
            let hdc = GetDC(Some(hwnd));
            if hdc.is_invalid() {
                return Err("GetDC failed".into());
            }
            let pfd = PIXELFORMATDESCRIPTOR {
                nSize: std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                cAlphaBits: 8,
                iLayerType: PFD_MAIN_PLANE.0 as u8,
                ..Default::default()
            };
            let pf = ChoosePixelFormat(hdc, &pfd);
            if pf == 0 || SetPixelFormat(hdc, pf, &pfd).is_err() {
                ReleaseDC(Some(hwnd), hdc);
                return Err("no OpenGL pixel format".into());
            }
            // Legacy context first, to get wglCreateContextAttribsARB.
            let legacy = wglCreateContext(hdc).map_err(|e| format!("wglCreateContext: {e}"))?;
            let _ = wglMakeCurrent(hdc, legacy);
            let mut ctx = legacy;
            if let Some(f) = wglGetProcAddress(PCSTR(c"wglCreateContextAttribsARB".as_ptr() as *const u8)) {
                let create: WglCreateContextAttribs = std::mem::transmute(f);
                // OpenGL 3.3 core.
                let attribs = [0x2091, 3, 0x2092, 3, 0x9126, 0x1, 0];
                let core = create(hdc, HGLRC::default(), attribs.as_ptr());
                if !core.is_invalid() {
                    let _ = wglMakeCurrent(hdc, core);
                    let _ = wglDeleteContext(legacy);
                    ctx = core;
                }
            }
            // We pace frames ourselves; don't block on vsync.
            if let Some(f) = wglGetProcAddress(PCSTR(c"wglSwapIntervalEXT".as_ptr() as *const u8)) {
                let swap: WglSwapInterval = std::mem::transmute(f);
                swap(0);
            }
            Ok(GlWindow { hwnd, hdc, ctx })
        }
    }

    fn loader() -> impl Fn(&str) -> *const std::ffi::c_void {
        let gl32 = unsafe { LoadLibraryW(w!("opengl32.dll")).ok() };
        move |name: &str| {
            let c = std::ffi::CString::new(name).unwrap();
            unsafe {
                if let Some(p) = wglGetProcAddress(PCSTR(c.as_ptr() as *const u8)) {
                    let v = p as usize;
                    if v > 3 && v != usize::MAX {
                        return p as *const _;
                    }
                }
                gl32.and_then(|m| GetProcAddress(m, PCSTR(c.as_ptr() as *const u8))).map(|p| p as *const _).unwrap_or(std::ptr::null())
            }
        }
    }

    fn swap(&self) {
        unsafe {
            let _ = SwapBuffers(self.hdc);
        }
    }
}

impl Drop for GlWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = wglMakeCurrent(HDC::default(), HGLRC::default());
            let _ = wglDeleteContext(self.ctx);
            ReleaseDC(Some(self.hwnd), self.hdc);
        }
    }
}

impl ScenePlayer {
    pub fn new(host: HWND, spec: SceneSpec, shared: Shared) -> ScenePlayer {
        let (tx, rx) = channel::<Msg>();
        let (tx_loaded, rx_loaded) = channel();
        let hwnd = host.0 as isize;
        let paused = spec.paused;
        let thread = std::thread::Builder::new()
            .name("lwx-scene".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || run(HWND(hwnd as *mut _), spec, shared, rx, tx_loaded))
            .ok();
        ScenePlayer { tx, thread, loaded: None, rx_loaded, error: None, paused }
    }

    /// Check whether loading finished (call from the engine tick).
    pub fn poll(&mut self) -> Option<&Loaded> {
        if self.loaded.is_none() && self.error.is_none() {
            match self.rx_loaded.try_recv() {
                Ok(Ok(l)) => self.loaded = Some(l),
                Ok(Err(e)) => self.error = Some(e),
                Err(_) => {}
            }
        }
        self.loaded.as_ref()
    }

    pub fn set_paused(&mut self, p: bool) {
        if self.paused != p {
            self.paused = p;
            let _ = self.tx.send(Msg::Paused(p));
        }
    }

    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }
}

impl Drop for ScenePlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(hwnd: HWND, spec: SceneSpec, shared: Shared, rx: Receiver<Msg>, loaded: Sender<Result<Loaded, String>>) {
    let win = match unsafe { GlWindow::new(hwnd) } {
        Ok(w) => w,
        Err(e) => {
            let _ = loaded.send(Err(e));
            return;
        }
    };
    let gl = unsafe { glow::Context::from_loader_function(GlWindow::loader()) };
    let fonts = std::env::var("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).ok();
    let storage = Some(lwx_common::paths::app_dir().join("storage").join(format!("{:016x}", hash(&spec.path)) + ".json"));
    if let Some(d) = storage.as_ref().and_then(|p| p.parent()) {
        let _ = std::fs::create_dir_all(d);
    }
    let opts = Options {
        width: spec.width.max(1) as u32,
        height: spec.height.max(1) as u32,
        quality: spec.quality,
        user: spec.user.clone(),
        fonts_dir: fonts,
        storage,
        compress_textures: spec.compress,
        cache_dir: Some(lwx_common::paths::app_dir().join("cache").join("textures")),
    };
    let t0 = Instant::now();
    let mut renderer = match SceneRenderer::load(&gl, &spec.path, opts) {
        Ok(r) => r,
        Err(e) => {
            let _ = loaded.send(Err(e));
            return;
        }
    };
    crate::log!("scene loaded in {:?}: {} (VRAM {:.1} MB)", t0.elapsed(), spec.path.display(), lwx_scene::gpu::vram_used() as f64 / 1e6);
    for w in &renderer.warnings {
        crate::log!("  scene: {w}");
    }
    let sounds = renderer
        .sounds()
        .into_iter()
        .flat_map(|s| {
            let vol = s.volume;
            let looping = s.looping;
            s.files.into_iter().take(1).filter_map(move |f| {
                let ext = f.rsplit('.').next().unwrap_or("mp3").to_string();
                Some((f, ext, vol, looping))
            })
        })
        .filter_map(|(f, ext, vol, looping)| renderer.read_asset(&f).map(|b| (b, ext, vol, looping)))
        .collect();
    let _ = loaded.send(Ok(Loaded {
        sounds,
        wants_audio: renderer.wants_audio(),
        wants_media: renderer.wants_media(),
        warnings: renderer.warnings.clone(),
    }));

    let mut paused = spec.paused;
    let mut fps = spec.fps.clamp(5, 240);
    let mut inp = Inputs::default();
    let start = Instant::now();
    let mut paused_at: Option<Instant> = if paused { Some(start) } else { None };
    let mut paused_total = Duration::ZERO;
    // Draw at least one frame even when we start paused (a maximized window,
    // battery, ...), so the desktop never shows an empty/black wallpaper.
    let mut need_frame = true;
    let mut first = true;
    let quit = AtomicBool::new(false);
    loop {
        // While paused, block on the channel: zero CPU/GPU.
        let msg = if paused && !need_frame { rx.recv().ok() } else { rx.try_recv().ok() };
        if let Some(m) = msg {
            match m {
                Msg::Quit => quit.store(true, Ordering::Relaxed),
                Msg::Paused(p) => {
                    if p && !paused {
                        paused_at = Some(Instant::now());
                    } else if !p && paused {
                        if let Some(t) = paused_at.take() {
                            paused_total += t.elapsed();
                        }
                    }
                    if p && !paused {
                        need_frame = true; // keep a fresh still frame on screen
                    }
                    paused = p;
                }
                Msg::Fps(f) => fps = f.clamp(5, 240),
                Msg::Mouse(p, down) => {
                    inp.mouse = p;
                    inp.mouse_down = down;
                }
                Msg::Click(p) => inp.clicks.push(p),
            }
            if quit.load(Ordering::Relaxed) {
                break;
            }
            continue; // drain all messages before drawing
        }
        if paused && !need_frame {
            continue;
        }
        need_frame = false;
        let frame_start = Instant::now();
        let now = paused_at.unwrap_or_else(Instant::now);
        inp.time = (now.duration_since(start).saturating_sub(paused_total)).as_secs_f64();
        if let Ok(a) = shared.audio.lock() {
            inp.audio = *a;
        }
        if renderer.wants_media() {
            if let Ok(m) = shared.media.lock() {
                if m.revision != inp.media.revision {
                    inp.media = m.clone();
                }
            }
        }
        renderer.render(&gl, &inp, None);
        inp.clicks.clear();
        win.swap();
        if first {
            first = false;
            let e = unsafe { glow::HasContext::get_error(&gl) };
            crate::log!("scene: first frame drawn ({}x{}, gl error 0x{e:x}, paused {paused})", spec.width, spec.height);
        }
        let budget = Duration::from_secs_f64(1.0 / fps as f64);
        if let Some(rest) = budget.checked_sub(frame_start.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    renderer.destroy(&gl);
    drop(win);
}

fn hash(p: &std::path::Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}
