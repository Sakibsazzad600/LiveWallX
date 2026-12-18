//! Web wallpapers (HTML/JS/WebGL) in a WebView2 child window, with the
//! Wallpaper Engine JavaScript API so workshop web wallpapers work unchanged:
//! `wallpaperPropertyListener` (user/general properties, setPaused),
//! `wallpaperRegisterAudioListener` (128 audio bands) and the media listeners.

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use std::borrow::Cow;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;
use wry::http::{Request, Response, StatusCode};
use wry::{MemoryUsageLevel, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

/// Messages from pages to the engine: (player id, message).
pub type WebInbox = Arc<Mutex<Vec<(u64, String)>>>;

struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(h));
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

pub struct WebPlayer {
    view: WebView,
    _ctx: Box<WebContext>,
    pub wants_audio: bool,
    pub wants_media: bool,
    paused: bool,
}

/// Browser flags shared by every wallpaper (WebView2 needs identical flags
/// for all views that share a data folder). Tuned for low memory.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,AutofillServerCommunication \
--renderer-process-limit=2 --disable-background-networking --autoplay-policy=no-user-gesture-required \
--disable-component-update --disable-domain-reliability --no-first-run";

pub struct WebSpec<'a> {
    /// Folder that is served as the site root.
    pub root: PathBuf,
    /// Page inside root to open, e.g. `index.html`.
    pub start: String,
    /// Extra folder mounted at `/__content/` (used by the scene runtime).
    pub content: Option<PathBuf>,
    /// User properties object for `applyUserProperties`.
    pub properties: serde_json::Value,
    pub fps: u32,
    pub volume: f32,
    pub muted: bool,
    pub inbox: &'a WebInbox,
    pub id: u64,
    /// Engine window to wake when a page sends a message.
    pub notify: isize,
}

impl WebPlayer {
    pub fn new(parent: HWND, width: i32, height: i32, spec: WebSpec) -> Result<WebPlayer, String> {
        let data_dir = lwx_common::paths::app_dir().join("WebView2");
        let mut ctx = Box::new(WebContext::new(Some(data_dir)));

        let root = spec.root.clone();
        let content = spec.content.clone();
        let inbox = spec.inbox.clone();
        let id = spec.id;
        let notify = spec.notify;
        let init = init_script(&spec);
        let url = format!("lwx://localhost/{}", encode_path(&spec.start));

        let builder = WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(url)
            .with_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(width.max(1) as u32, height.max(1) as u32).into(),
            })
            .with_initialization_script(init)
            .with_autoplay(true)
            .with_devtools(cfg!(debug_assertions))
            .with_focused(false)
            .with_background_color((0, 0, 0, 255))
            .with_default_context_menus(false)
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(BROWSER_ARGS)
            .with_custom_protocol("lwx".into(), move |_id, req| serve(&root, content.as_deref(), req))
            .with_ipc_handler(move |req: Request<String>| {
                if let Ok(mut q) = inbox.lock() {
                    q.push((id, req.body().clone()));
                }
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(HWND(notify as *mut _)),
                        super::WM_APP_WEB,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            })
            .with_navigation_handler(|url: String| {
                // Wallpapers may load remote resources but can't navigate the page away.
                url.starts_with("http://lwx.") || url.starts_with("lwx:") || url.starts_with("about:") || url.starts_with("data:")
            })
            .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny);

        let view = builder
            .build_as_child(&Parent(parent))
            .map_err(|e| format!("WebView2: {e} (is the WebView2 Runtime installed?)"))?;
        Ok(WebPlayer { view, _ctx: ctx, wants_audio: false, wants_media: false, paused: false })
    }

    pub fn eval(&self, js: &str) {
        let _ = self.view.evaluate_script(js);
    }

    pub fn set_properties(&self, props: &serde_json::Value) {
        self.eval(&format!("window.__lwx&&__lwx.applyUser({props})"));
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        self.eval(&format!("window.__lwx&&__lwx.setPaused({paused})"));
        let _ = self.view.set_memory_usage_level(if paused { MemoryUsageLevel::Low } else { MemoryUsageLevel::Normal });
    }

    pub fn set_audio(&self, volume: f32, muted: bool) {
        self.eval(&format!("window.__lwx&&__lwx.setVolume({},{})", volume.clamp(0.0, 1.0), muted));
    }

    pub fn set_fps(&self, fps: u32) {
        self.eval(&format!("window.__lwx&&__lwx.applyGeneral({{fps:{fps}}})"));
    }
}

fn encode_path(p: &str) -> String {
    p.replace('\\', "/")
        .split('/')
        .map(|seg| {
            seg.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn decode_path(p: &str) -> String {
    let b = p.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&p[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime(path: &Path) -> &'static str {
    match lwx_common::library::ext_of(path).as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogg" | "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "glsl" | "frag" | "vert" | "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Serve files of the wallpaper folder. Never allows escaping the folder.
fn serve(root: &Path, content: Option<&Path>, req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let raw = decode_path(req.uri().path());
    let rel = raw.trim_start_matches('/');
    let (base, rel) = match (content, rel.strip_prefix("__content/")) {
        (Some(c), Some(r)) => (c, r),
        _ => (root, rel),
    };
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let mut path = base.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return status(StatusCode::FORBIDDEN);
        }
        path.push(part);
    }
    match std::fs::read(&path) {
        Ok(bytes) => Response::builder()
            .header("Content-Type", mime(&path))
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-cache")
            .body(Cow::Owned(bytes))
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR)),
        Err(_) => status(StatusCode::NOT_FOUND),
    }
}

fn status(code: StatusCode) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(code)
        .body(Cow::Borrowed(&[][..]))
        .unwrap()
}

fn init_script(spec: &WebSpec) -> String {
    format!(
        "window.__LWX_INIT={{props:{props},fps:{fps},volume:{vol},muted:{muted}}};\n{SHIM}",
        props = spec.properties,
        fps = spec.fps.max(1),
        vol = spec.volume.clamp(0.0, 1.0),
        muted = spec.muted,
    )
}

/// Wallpaper Engine compatible JavaScript API + pause/FPS/mouse helpers.
const SHIM: &str = r#"
(function(){
  if (window.__lwx) return;
  var init = window.__LWX_INIT || {props:{}, fps:30, volume:0.5, muted:true};
  var paused = false, fps = init.fps, lastFrame = 0, queue = [];
  var nativeRAF = window.requestAnimationFrame.bind(window);
  var post = function(m){ try { window.ipc.postMessage(m); } catch(e){} };

  // Frame limiter + pause: hold requestAnimationFrame callbacks.
  function pump(t){
    if (paused) { pending = false; return; }
    var interval = 1000 / Math.max(1, fps);
    if (t - lastFrame < interval - 1) { nativeRAF(pump); return; }
    lastFrame = t;
    var cbs = queue; queue = []; pending = false;
    for (var i = 0; i < cbs.length; i++) { try { cbs[i](t); } catch(e) { console.error(e); } }
  }
  var pending = false, nextId = 1;
  window.requestAnimationFrame = function(cb){
    queue.push(cb);
    if (!pending && !paused) { pending = true; nativeRAF(pump); }
    return nextId++;
  };
  window.cancelAnimationFrame = function(){ /* callbacks are cheap; ignore */ };

  function listener(){ return window.wallpaperPropertyListener || {}; }
  function media(selector){ return document.querySelectorAll('video,audio'); }

  var audioCbs = [], mediaCbs = {status:[], props:[], thumb:[], playback:[], timeline:[]};
  window.wallpaperRegisterAudioListener = function(cb){ if (typeof cb === 'function') { audioCbs.push(cb); post('audio:on'); } };
  function reg(kind){ return function(cb){ if (typeof cb === 'function') { mediaCbs[kind].push(cb); post('media:on'); } }; }
  window.wallpaperRegisterMediaStatusListener = reg('status');
  window.wallpaperRegisterMediaPropertiesListener = reg('props');
  window.wallpaperRegisterMediaThumbnailListener = reg('thumb');
  window.wallpaperRegisterMediaPlaybackListener = reg('playback');
  window.wallpaperRegisterMediaTimelineListener = reg('timeline');
  window.wallpaperRequestRandomFileForProperty = function(name, cb){ if (cb) cb(name, null); };

  var userProps = init.props || {};
  var volume = init.volume, muted = init.muted;
  function applyMediaVolume(){
    media().forEach(function(m){ m.volume = volume; m.muted = muted; });
  }

  window.__lwx = {
    applyUser: function(p){
      userProps = p || {};
      var l = listener();
      if (l.applyUserProperties) { try { l.applyUserProperties(userProps); } catch(e){ console.error(e); } }
    },
    applyGeneral: function(g){
      if (g && g.fps) fps = g.fps;
      var l = listener();
      if (l.applyGeneralProperties) { try { l.applyGeneralProperties(g); } catch(e){ console.error(e); } }
    },
    setPaused: function(p){
      paused = !!p;
      media().forEach(function(m){ if (paused) { m.__lwxWasPlaying = !m.paused; m.pause(); } else if (m.__lwxWasPlaying !== false) { m.play().catch(function(){}); } });
      var l = listener();
      if (l.setPaused) { try { l.setPaused(paused); } catch(e){} }
      if (!paused && queue.length && !pending) { pending = true; nativeRAF(pump); }
    },
    setVolume: function(v, m){ volume = v; muted = m; applyMediaVolume(); },
    audio: function(arr){ for (var i = 0; i < audioCbs.length; i++) { try { audioCbs[i](arr); } catch(e){} } },
    media: function(kind, data){ var l = mediaCbs[kind] || []; for (var i = 0; i < l.length; i++) { try { l[i](data); } catch(e){} } },
    mouse: function(type, x, y, button){
      var dpr = window.devicePixelRatio || 1;
      var cx = x / dpr, cy = y / dpr;
      var el = document.elementFromPoint(cx, cy) || document.body || document.documentElement;
      var init = {clientX:cx, clientY:cy, screenX:cx, screenY:cy, pageX:cx, pageY:cy, bubbles:true, cancelable:true, view:window, button:button||0, buttons:(type==='down'||type==='move'&&window.__lwxDown)?1:0};
      var map = {move:['pointermove','mousemove'], down:['pointerdown','mousedown'], up:['pointerup','mouseup','click']};
      if (type==='down') window.__lwxDown = true; if (type==='up') window.__lwxDown = false;
      (map[type]||[]).forEach(function(n){
        try { el.dispatchEvent(n.indexOf('pointer')===0 ? new PointerEvent(n, Object.assign({pointerId:1,pointerType:'mouse',isPrimary:true}, init)) : new MouseEvent(n, init)); } catch(e){}
      });
    }
  };

  // Keep media elements at the engine volume.
  new MutationObserver(applyMediaVolume).observe(document, {childList:true, subtree:true});

  function start(){
    applyMediaVolume();
    window.__lwx.applyGeneral({fps: fps});
    window.__lwx.applyUser(userProps);
    post('loaded');
  }
  if (document.readyState === 'complete') setTimeout(start, 0);
  else window.addEventListener('load', function(){ setTimeout(start, 0); });

  // No scrollbars, no selection, no drag.
  document.addEventListener('DOMContentLoaded', function(){
    var st = document.createElement('style');
    st.textContent = 'html,body{overflow:hidden!important;user-select:none!important;}';
    (document.head || document.documentElement).appendChild(st);
  });
})();
"#;
