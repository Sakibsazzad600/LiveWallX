//! Finding the window that sits behind the desktop icons, and putting our
//! wallpaper windows there. This is the same trick Wallpaper Engine and Lively use.
//!
//! * Windows 10 / 11 (before 24H2): sending 0x052C to `Progman` creates a `WorkerW`
//!   top-level window right behind the icons. We parent our windows to it.
//! * Windows 11 24H2+: the icons (`SHELLDLL_DefView`) and the new `WorkerW` are
//!   children of `Progman`. We parent to `Progman` and put our windows between
//!   `SHELLDLL_DefView` (icons, on top) and `WorkerW` (static wallpaper, bottom).

use super::util::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;
use windows::core::w;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Pre-24H2: parent = top-level WorkerW.
    Legacy,
    /// 24H2+: parent = Progman, placed below SHELLDLL_DefView.
    Raised,
    /// 24H2+ with WS_EX_LAYERED host windows (fallback if the plain mode shows nothing).
    RaisedLayered,
    /// 24H2+: parent = the WorkerW child of Progman (where Windows draws its own
    /// wallpaper). Progman has no redirection surface on 24H2, so plain child
    /// windows of Progman are never composed; WorkerW's children are.
    InWorkerW,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Legacy => "workerw",
            Mode::Raised => "progman-24h2",
            Mode::RaisedLayered => "progman-24h2-layered",
            Mode::InWorkerW => "workerw-24h2",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Desktop {
    pub mode: Mode,
    pub progman: HWND,
    pub parent: HWND,
    pub defview: HWND,
    pub workerw: HWND,
}

impl Desktop {
    pub fn is_valid(&self) -> bool {
        unsafe { IsWindow(Some(self.parent)).as_bool() && IsWindow(Some(self.progman)).as_bool() }
    }

    /// Put a freshly created host window at the right z-position.
    pub fn place(&self, host: HWND) {
        unsafe {
            match self.mode {
                Mode::Legacy | Mode::InWorkerW => {
                    let _ = SetWindowPos(host, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                Mode::Raised | Mode::RaisedLayered => {
                    if !self.defview.is_invalid() {
                        // Directly below the icons.
                        let _ = SetWindowPos(host, Some(self.defview), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                    if !self.workerw.is_invalid() {
                        // The static Windows wallpaper stays at the very bottom.
                        let _ = SetWindowPos(self.workerw, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
            }
        }
    }

    /// Convert a screen rectangle into the parent's client coordinates.
    pub fn to_parent(&self, r: &RECT) -> RECT {
        let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
        unsafe {
            windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(self.parent), &mut pts);
        }
        RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y }
    }

    /// The desktop icon list view (for hiding icons and mouse checks).
    pub fn icons_view(&self) -> Option<HWND> {
        if self.defview.is_invalid() {
            return None;
        }
        unsafe { FindWindowExW(Some(self.defview), None, w!("SysListView32"), None).ok() }
    }
}

fn spawn_workerw(progman: HWND) {
    unsafe {
        let mut res = 0usize;
        // 0xD/0x1 works on all supported versions; 0/0 is the classic form. Send both.
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut res));
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0), LPARAM(0), SMTO_NORMAL, 1000, Some(&mut res));
    }
}

struct EnumCtx {
    defview_owner: HWND,
    defview: HWND,
}

unsafe extern "system" fn enum_top(hwnd: HWND, lp: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lp.0 as *mut EnumCtx) };
    if let Ok(dv) = unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) } {
        ctx.defview_owner = hwnd;
        ctx.defview = dv;
        return false.into();
    }
    true.into()
}

/// `forced`: "auto", "legacy", "raised" or "raised_layered".
pub fn find(forced: &str) -> Option<Desktop> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        spawn_workerw(progman);

        let ex = GetWindowLongPtrW(progman, GWL_EXSTYLE) as u32;
        let raised_detected = ex & WS_EX_NOREDIRECTIONBITMAP.0 != 0
            || FindWindowExW(Some(progman), None, w!("WorkerW"), None).is_ok();

        let mode = match forced {
            "legacy" => Mode::Legacy,
            "raised" => Mode::Raised,
            "raised_layered" => Mode::RaisedLayered,
            "workerw_24h2" => Mode::InWorkerW,
            _ if raised_detected => Mode::InWorkerW,
            _ => Mode::Legacy,
        };

        {
            let dv = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
            let ww = FindWindowExW(Some(progman), None, w!("WorkerW"), None).unwrap_or_default();
            let exs = |h: HWND| if h.is_invalid() { 0 } else { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 };
            log!(
                "desktop: progman ex=0x{ex:08x} defview={} ex=0x{:08x} child-workerw={} ex=0x{:08x}",
                !dv.is_invalid(), exs(dv), !ww.is_invalid(), exs(ww)
            );
        }

        match mode {
            Mode::InWorkerW => {
                let defview = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
                let mut workerw = HWND::default();
                for _ in 0..10 {
                    workerw = FindWindowExW(Some(progman), None, w!("WorkerW"), None).unwrap_or_default();
                    if !workerw.is_invalid() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if workerw.is_invalid() {
                    return Some(Desktop { mode: Mode::Raised, progman, parent: progman, defview, workerw });
                }
                Some(Desktop { mode, progman, parent: workerw, defview, workerw })
            }
            Mode::Raised | Mode::RaisedLayered => {
                let defview = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
                let workerw = FindWindowExW(Some(progman), None, w!("WorkerW"), None).unwrap_or_default();
                Some(Desktop { mode, progman, parent: progman, defview, workerw })
            }
            Mode::Legacy => {
                let mut ctx = EnumCtx { defview_owner: HWND::default(), defview: HWND::default() };
                // WorkerW may take a moment to appear after the 0x052C message.
                for _ in 0..10 {
                    let _ = EnumWindows(Some(enum_top), LPARAM(&mut ctx as *mut _ as isize));
                    if !ctx.defview_owner.is_invalid() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                // The WorkerW we want is the next top-level WorkerW after the one holding the icons.
                let workerw = if ctx.defview_owner.is_invalid() {
                    HWND::default()
                } else {
                    FindWindowExW(None, Some(ctx.defview_owner), w!("WorkerW"), None).unwrap_or_default()
                };
                if workerw.is_invalid() {
                    // Some setups keep icons in Progman; fall back to drawing inside Progman.
                    log!("desktop: WorkerW not found, falling back to Progman");
                    return Some(Desktop {
                        mode: Mode::Raised,
                        progman,
                        parent: progman,
                        defview: ctx.defview,
                        workerw: HWND::default(),
                    });
                }
                Some(Desktop { mode, progman, parent: workerw, defview: ctx.defview, workerw })
            }
        }
    }
}

/// Make Windows repaint its own wallpaper (used when we exit or stop).
pub fn refresh_system_wallpaper() {
    unsafe {
        let mut buf = [0u16; 520];
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(buf.as_mut_ptr() as *mut _),
                SPIF_SENDCHANGE,
            );
        }
    }
}

/// Show/hide the desktop icons.
pub fn set_icons_visible(d: &Desktop, visible: bool) {
    if let Some(lv) = d.icons_view() {
        unsafe {
            let _ = ShowWindow(lv, if visible { SW_SHOW } else { SW_HIDE });
        }
    }
}

/// Is this window part of the desktop/shell (not a real app)?
pub fn is_shell_window(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return true;
    }
    let cls = class_name(hwnd);
    matches!(
        cls.as_str(),
        "Progman"
            | "WorkerW"
            | "SHELLDLL_DefView"
            | "SysListView32"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "XamlExplorerHostIslandWindow"
            | "Windows.UI.Core.CoreWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "LiveWallX.Host"
            | "LiveWallX.Engine.Ipc"
    )
}
