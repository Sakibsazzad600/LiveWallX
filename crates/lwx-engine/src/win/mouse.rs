//! Low-level mouse hook used to forward desktop mouse input to interactive
//! (web / scene) wallpapers. Installed only while such a wallpaper is showing.
//! The hook itself only records events; the engine thread does the work.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static MOVED: AtomicBool = AtomicBool::new(false);
pub static X: AtomicI32 = AtomicI32::new(0);
pub static Y: AtomicI32 = AtomicI32::new(0);

#[derive(Debug, Clone, Copy)]
pub enum Click {
    Down(i32, i32, i32),
    Up(i32, i32, i32),
}

thread_local! {
    pub static CLICKS: RefCell<Vec<Click>> = const { RefCell::new(Vec::new()) };
    static NOTIFY: RefCell<HWND> = RefCell::new(HWND::default());
}

pub struct Hook(HHOOK);

impl Hook {
    pub fn install(notify: HWND) -> Option<Hook> {
        NOTIFY.with(|n| *n.borrow_mut() = notify);
        unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(proc_), None, 0).ok().map(Hook) }
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
    }
}

unsafe extern "system" fn proc_(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let (x, y) = (info.pt.x, info.pt.y);
        match wp.0 as u32 {
            WM_MOUSEMOVE => {
                X.store(x, Ordering::Relaxed);
                Y.store(y, Ordering::Relaxed);
                MOVED.store(true, Ordering::Relaxed);
            }
            m @ (WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP) => {
                let button = match m {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => 0,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => 1,
                    _ => 2,
                };
                let ev = if matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                    Click::Down(x, y, button)
                } else {
                    Click::Up(x, y, button)
                };
                CLICKS.with(|c| c.borrow_mut().push(ev));
                NOTIFY.with(|n| unsafe {
                    let _ = PostMessageW(Some(*n.borrow()), super::WM_APP_MOUSE, WPARAM(0), LPARAM(0));
                });
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
