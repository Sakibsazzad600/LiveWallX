//! Host window: one child window per wallpaper slot that lives behind the icons.
//! Video (mpv) and web (WebView2) players render into it; images and frozen
//! frames are painted straight onto it with GDI (very little memory).

use super::desktop::{Desktop, Mode};
use super::image::Picture;
use super::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

thread_local! {
    static PICTURES: RefCell<HashMap<isize, Picture>> = RefCell::new(HashMap::new());
}

pub struct Host {
    pub hwnd: HWND,
    pub width: i32,
    pub height: i32,
}

static mut REGISTERED: bool = false;

fn register() {
    unsafe {
        if REGISTERED {
            return;
        }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_proc),
            hInstance: hinst.into(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("LiveWallX.Host"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        REGISTERED = true;
    }
}

impl Host {
    /// Create a host covering `screen_rect` (screen coordinates).
    pub fn new(desktop: &Desktop, screen_rect: &RECT) -> Option<Host> {
        register();
        let r = desktop.to_parent(screen_rect);
        let (w, h) = (rect_w(&r), rect_h(&r));
        unsafe {
            let ex = if desktop.mode == Mode::RaisedLayered {
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT
            } else {
                WS_EX_NOACTIVATE | WS_EX_TRANSPARENT
            };
            let hwnd = CreateWindowExW(
                ex,
                w!("LiveWallX.Host"),
                w!("LiveWallX"),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                r.left,
                r.top,
                w,
                h,
                Some(desktop.parent),
                None,
                Some(GetModuleHandleW(None).unwrap_or_default().into()),
                None,
            )
            .ok()?;
            if desktop.mode == Mode::RaisedLayered {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
            desktop.place(hwnd);
            Some(Host { hwnd, width: w, height: h })
        }
    }

    pub fn set_picture(&self, pic: Option<Picture>) {
        PICTURES.with(|p| {
            let mut p = p.borrow_mut();
            match pic {
                Some(pic) => {
                    p.insert(self.hwnd.0 as isize, pic);
                }
                None => {
                    p.remove(&(self.hwnd.0 as isize));
                }
            }
        });
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    pub fn has_picture(&self) -> bool {
        PICTURES.with(|p| p.borrow().contains_key(&(self.hwnd.0 as isize)))
    }

    /// Move the host above or below its sibling host (used for smooth switching).
    pub fn bring_above(&self, desktop: &Desktop) {
        desktop.place(self.hwnd);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        PICTURES.with(|p| {
            p.borrow_mut().remove(&(self.hwnd.0 as isize));
        });
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let black = GetStockObject(BLACK_BRUSH);
                let painted = PICTURES.with(|p| {
                    if let Some(pic) = p.borrow().get(&(hwnd.0 as isize)) {
                        pic.paint(hdc, &rc);
                        true
                    } else {
                        false
                    }
                });
                if !painted {
                    FillRect(hdc, &rc, HBRUSH(black.0));
                }
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
