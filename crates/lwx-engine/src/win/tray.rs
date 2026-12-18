//! System tray icon and its menu.

use super::util::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

pub const ID_OPEN: u32 = 1;
pub const ID_PAUSE: u32 = 2;
pub const ID_MUTE: u32 = 3;
pub const ID_NEXT: u32 = 4;
pub const ID_ICONS: u32 = 5;
pub const ID_PREV: u32 = 6;
pub const ID_EXIT: u32 = 9;
pub const ID_PROFILE_BASE: u32 = 100;

pub struct Tray {
    hwnd: HWND,
    added: bool,
}

pub struct MenuState<'a> {
    pub paused: bool,
    pub muted: bool,
    pub icons_hidden: bool,
    pub profiles: Vec<&'a str>,
}

fn icon() -> HICON {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        LoadIconW(Some(hinst.into()), PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

fn copy_tip(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

impl Tray {
    pub fn new(hwnd: HWND) -> Tray {
        Tray { hwnd, added: false }
    }

    fn data(&self, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: super::WM_APP_TRAY,
            hIcon: icon(),
            ..Default::default()
        };
        copy_tip(&mut nid.szTip, tip);
        nid
    }

    pub fn show(&mut self, tip: &str) {
        let nid = self.data(tip);
        unsafe {
            if self.added {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            } else {
                self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
        }
    }

    /// Re-add after Explorer restarted.
    pub fn readd(&mut self, tip: &str) {
        self.added = false;
        self.show(tip);
    }

    pub fn hide(&mut self) {
        if self.added {
            let nid = self.data("");
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }

    /// Show the right-click menu, returns the chosen command id.
    pub fn menu(&self, st: &MenuState) -> u32 {
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return 0 };
            let add = |id: u32, text: &str, checked: bool| {
                let w = wide(text);
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                let _ = AppendMenuW(m, flags, id as usize, pcwstr(&w));
            };
            add(ID_OPEN, "Open LiveWallX", false);
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            add(ID_PAUSE, if st.paused { "Resume wallpapers" } else { "Pause wallpapers" }, false);
            add(ID_MUTE, "Mute", st.muted);
            add(ID_NEXT, "Next wallpaper", false);
            add(ID_PREV, "Previous wallpaper", false);
            add(ID_ICONS, "Hide desktop icons", st.icons_hidden);
            if !st.profiles.is_empty() {
                if let Ok(sub) = CreatePopupMenu() {
                    for (i, p) in st.profiles.iter().enumerate() {
                        let w = wide(p);
                        let _ = AppendMenuW(sub, MF_STRING, (ID_PROFILE_BASE + i as u32) as usize, pcwstr(&w));
                    }
                    let w = wide("Profiles");
                    let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, pcwstr(&w));
                }
            }
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            add(ID_EXIT, "Exit LiveWallX", false);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), self.hwnd, None);
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            cmd.0 as u32
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.hide();
    }
}
