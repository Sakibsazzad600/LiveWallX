//! Monitor enumeration.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// Device name like `\\.\DISPLAY1`.
    pub id: String,
    pub rect: RECT,
    pub primary: bool,
    pub hmon: isize,
}

unsafe extern "system" fn cb(hmon: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let list = unsafe { &mut *(lp.0 as *mut Vec<Monitor>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        let n = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
        list.push(Monitor {
            id: String::from_utf16_lossy(&info.szDevice[..n]),
            rect: info.monitorInfo.rcMonitor,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            hmon: hmon.0 as isize,
        });
    }
    true.into()
}

/// All monitors, sorted left-to-right, top-to-bottom.
pub fn list() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|m| (m.rect.left, m.rect.top));
    v
}

/// Bounding box of all monitors.
pub fn virtual_screen() -> RECT {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

/// Index into `list` of the monitor a window is on.
pub fn monitor_of_window(list: &[Monitor], hwnd: HWND) -> Option<usize> {
    let h = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) };
    if h.is_invalid() {
        return None;
    }
    list.iter().position(|m| m.hmon == h.0 as isize)
}
