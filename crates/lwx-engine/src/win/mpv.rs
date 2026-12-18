//! Minimal libmpv binding. The DLL (`libmpv-2.dll`) is loaded at runtime from the
//! folder of LiveWallX.exe, so building needs no mpv SDK.
//! mpv draws straight into our host window (`--wid`) with GPU decoding.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;

type Handle = *mut c_void;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

const EV_NONE: c_int = 0;
const EV_SHUTDOWN: c_int = 1;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_PLAYBACK_RESTART: c_int = 21;
const END_REASON_ERROR: c_int = 4;

struct Lib {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut MpvEvent,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    set_wakeup_callback: unsafe extern "C" fn(Handle, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
}

unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIB: OnceLock<Result<Lib, String>> = OnceLock::new();

fn lib() -> Result<&'static Lib, String> {
    LIB.get_or_init(|| unsafe { load_lib() }).as_ref().map_err(|e| e.clone())
}

pub fn available() -> bool {
    lib().is_ok()
}

pub fn load_error() -> Option<String> {
    lib().err()
}

unsafe fn load_lib() -> Result<Lib, String> {
    let dir = lwx_common::paths::exe_dir();
    let mut last = String::from("libmpv-2.dll not found");
    for name in ["libmpv-2.dll", "mpv-2.dll", "mpv-1.dll"] {
        let p = dir.join(name);
        let l = if p.is_file() {
            unsafe { libloading::Library::new(&p) }
        } else {
            unsafe { libloading::Library::new(name) }
        };
        match l {
            Ok(l) => {
                macro_rules! sym {
                    ($n:literal) => {
                        *unsafe { l.get(concat!($n, "\0").as_bytes()) }
                            .map_err(|e| format!("{name}: missing {}: {e}", $n))?
                    };
                }
                let lib = Lib {
                    create: sym!("mpv_create"),
                    initialize: sym!("mpv_initialize"),
                    terminate_destroy: sym!("mpv_terminate_destroy"),
                    set_option_string: sym!("mpv_set_option_string"),
                    set_property_string: sym!("mpv_set_property_string"),
                    command: sym!("mpv_command"),
                    wait_event: sym!("mpv_wait_event"),
                    error_string: sym!("mpv_error_string"),
                    set_wakeup_callback: sym!("mpv_set_wakeup_callback"),
                    _lib: l,
                };
                return Ok(lib);
            }
            Err(e) => last = format!("{name}: {e}"),
        }
    }
    Err(last)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    FileLoaded,
    /// First frame is on screen.
    Ready,
    Error(i32),
}

pub struct Mpv {
    ctx: Handle,
}

/// Called by mpv on its own thread when events are waiting; we just wake the UI thread.
unsafe extern "C" fn wakeup(data: *mut c_void) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    let _ = unsafe { PostMessageW(Some(HWND(data)), super::WM_APP_MPV, WPARAM(0), LPARAM(0)) };
}

impl Mpv {
    /// Create a player that renders into `wid`. `options` are mpv options set before init.
    pub fn new(wid: isize, notify_hwnd: isize, options: &[(&str, String)]) -> Result<Mpv, String> {
        Self::create(Some(wid), notify_hwnd, options)
    }

    /// Audio-only player (sound layers of scenes).
    pub fn new_audio(notify_hwnd: isize, options: &[(&str, String)]) -> Result<Mpv, String> {
        Self::create(None, notify_hwnd, options)
    }

    fn create(wid: Option<isize>, notify_hwnd: isize, options: &[(&str, String)]) -> Result<Mpv, String> {
        let l = lib()?;
        unsafe {
            let ctx = (l.create)();
            if ctx.is_null() {
                return Err("mpv_create failed".into());
            }
            let m = Mpv { ctx };
            match wid {
                Some(w) => {
                    m.opt("wid", &w.to_string());
                }
                None => {
                    m.opt("vid", "no");
                    m.opt("vo", "null");
                    m.opt("force-window", "no");
                }
            }
            for (k, v) in options {
                let r = m.opt(k, v);
                if r < 0 {
                    crate::log!("mpv option {k}={v} rejected: {}", m.err(r));
                }
            }
            let r = (l.initialize)(ctx);
            if r < 0 {
                return Err(format!("mpv_initialize: {}", m.err(r)));
            }
            (l.set_wakeup_callback)(ctx, Some(wakeup), notify_hwnd as *mut c_void);
            Ok(m)
        }
    }

    fn err(&self, code: c_int) -> String {
        match lib() {
            Ok(l) => unsafe { CStr::from_ptr((l.error_string)(code)).to_string_lossy().into_owned() },
            Err(e) => e,
        }
    }

    fn opt(&self, k: &str, v: &str) -> c_int {
        let (Ok(k), Ok(v)) = (CString::new(k), CString::new(v)) else { return -1 };
        match lib() {
            Ok(l) => unsafe { (l.set_option_string)(self.ctx, k.as_ptr(), v.as_ptr()) },
            Err(_) => -1,
        }
    }

    pub fn set(&self, k: &str, v: &str) {
        let (Ok(kc), Ok(vc)) = (CString::new(k), CString::new(v)) else { return };
        if let Ok(l) = lib() {
            let r = unsafe { (l.set_property_string)(self.ctx, kc.as_ptr(), vc.as_ptr()) };
            if r < 0 {
                crate::log!("mpv set {k}={v}: {}", self.err(r));
            }
        }
    }

    pub fn command(&self, args: &[&str]) -> bool {
        let Ok(l) = lib() else { return false };
        let owned: Vec<CString> = args.iter().filter_map(|a| CString::new(*a).ok()).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let r = unsafe { (l.command)(self.ctx, ptrs.as_mut_ptr()) };
        if r < 0 {
            crate::log!("mpv command {:?}: {}", args, self.err(r));
        }
        r >= 0
    }

    pub fn load(&self, path: &std::path::Path) -> bool {
        self.command(&["loadfile", &path.to_string_lossy(), "replace"])
    }

    /// Save what is on screen right now (used before stopping, to keep a still frame).
    pub fn screenshot(&self, path: &std::path::Path) -> bool {
        self.command(&["screenshot-to-file", &path.to_string_lossy(), "window"])
    }

    pub fn drain(&self) -> Vec<Event> {
        let mut out = Vec::new();
        let Ok(l) = lib() else { return out };
        loop {
            let ev = unsafe { &*(l.wait_event)(self.ctx, 0.0) };
            match ev.event_id {
                EV_NONE | EV_SHUTDOWN => break,
                EV_FILE_LOADED => out.push(Event::FileLoaded),
                EV_PLAYBACK_RESTART => out.push(Event::Ready),
                EV_END_FILE => {
                    if !ev.data.is_null() {
                        let ef = unsafe { &*(ev.data as *const MpvEventEndFile) };
                        if ef.reason == END_REASON_ERROR {
                            out.push(Event::Error(ef.error));
                            crate::log!("mpv end-file error: {}", self.err(ef.error));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        if let Ok(l) = lib() {
            unsafe {
                (l.set_wakeup_callback)(self.ctx, None, std::ptr::null_mut());
                (l.terminate_destroy)(self.ctx);
            }
        }
    }
}
