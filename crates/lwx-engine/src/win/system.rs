//! Windows integration: start with Windows, global hotkeys, process list,
//! power and session state.

use super::util::*;
use std::collections::{HashMap, HashSet};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const RUN_KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn set_autostart(enabled: bool) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_SET_VALUE | KEY_QUERY_VALUE, &mut key).is_err() {
            return;
        }
        if enabled {
            let exe = std::env::current_exe().unwrap_or_default();
            let cmd = wide(&format!("\"{}\" --autostart", exe.display()));
            let bytes = std::slice::from_raw_parts(cmd.as_ptr() as *const u8, cmd.len() * 2);
            let _ = RegSetValueExW(key, w!("LiveWallX"), Some(0), REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, w!("LiveWallX"));
        }
        let _ = RegCloseKey(key);
    }
}

pub const HK_NEXT: i32 = 1;
pub const HK_PREV: i32 = 2;
pub const HK_PAUSE: i32 = 3;
pub const HK_MUTE: i32 = 4;
pub const HK_ICONS: i32 = 5;
pub const HK_STUDIO: i32 = 6;

/// Parse "Ctrl+Alt+Right" into (modifiers, virtual key).
pub fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            "" => {}
            k => {
                vk = Some(match k {
                    "left" => VK_LEFT.0 as u32,
                    "right" => VK_RIGHT.0 as u32,
                    "up" => VK_UP.0 as u32,
                    "down" => VK_DOWN.0 as u32,
                    "space" => VK_SPACE.0 as u32,
                    "pageup" => VK_PRIOR.0 as u32,
                    "pagedown" => VK_NEXT.0 as u32,
                    "home" => VK_HOME.0 as u32,
                    "end" => VK_END.0 as u32,
                    "insert" => VK_INSERT.0 as u32,
                    "delete" => VK_DELETE.0 as u32,
                    _ if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => {
                        k.to_ascii_uppercase().as_bytes()[0] as u32
                    }
                    _ if k.starts_with('f') && k[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n)) => {
                        VK_F1.0 as u32 + k[1..].parse::<u32>().unwrap() - 1
                    }
                    _ => return None,
                })
            }
        }
    }
    // Require at least one real modifier so we never steal plain keys.
    if mods == MOD_NOREPEAT {
        return None;
    }
    Some((mods, vk?))
}

pub fn register_hotkeys(hwnd: HWND, hk: &lwx_common::config::Hotkeys) {
    unsafe {
        for id in HK_NEXT..=HK_STUDIO {
            let _ = UnregisterHotKey(Some(hwnd), id);
        }
        if !hk.enabled {
            return;
        }
        for (id, s) in [
            (HK_NEXT, &hk.next),
            (HK_PREV, &hk.previous),
            (HK_PAUSE, &hk.pause),
            (HK_MUTE, &hk.mute),
            (HK_ICONS, &hk.toggle_icons),
            (HK_STUDIO, &hk.open_studio),
        ] {
            if let Some((m, vk)) = parse_hotkey(s) {
                if RegisterHotKey(Some(hwnd), id, m, vk).is_err() {
                    crate::log!("hotkey {s} is used by another app");
                }
            }
        }
    }
}

/// Snapshot of running processes: pid -> (parent pid, lower-case exe name).
pub fn processes() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                out.insert(
                    e.th32ProcessID,
                    (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_ascii_lowercase()),
                );
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Our own pid plus every child (WebView2 processes) – used to ignore our own audio.
pub fn own_process_tree(procs: &HashMap<u32, (u32, String)>) -> HashSet<u32> {
    let me = std::process::id();
    let mut set = HashSet::from([me]);
    // Walk a few generations (browser -> renderer/audio utility).
    for _ in 0..4 {
        let before = set.len();
        for (pid, (ppid, _)) in procs {
            if set.contains(ppid) {
                set.insert(*pid);
            }
        }
        if set.len() == before {
            break;
        }
    }
    set
}

pub struct Power {
    pub on_battery: bool,
    pub saver: bool,
}

pub fn power() -> Power {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut s).is_ok() {
            // ACLineStatus: 0 offline, 1 online, 255 unknown (desktop PCs).
            return Power { on_battery: s.ACLineStatus == 0, saver: s.SystemStatusFlag == 1 };
        }
    }
    Power { on_battery: false, saver: false }
}

pub fn is_remote_session() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// Launch LiveWallX Studio (the UI) from next to the engine.
pub fn open_studio(args: &[&str]) {
    let exe = lwx_common::paths::exe_dir().join("LiveWallXStudio.exe");
    if let Err(e) = std::process::Command::new(&exe).args(args).spawn() {
        crate::log!("can't start {}: {e}", exe.display());
        message_box(
            &format!("Couldn't open LiveWallX Studio:\n{}\n\n{e}", exe.display()),
            "LiveWallX",
            MB_ICONWARNING,
        );
    }
}
