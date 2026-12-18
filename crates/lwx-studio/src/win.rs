//! Windows-only helpers for Studio: single instance, engine IPC, folder picker,
//! opening Explorer, listing apps, system fonts.

#[cfg(windows)]
mod imp {
    use lwx_common::ipc::{COPYDATA_MAGIC, Command, ENGINE_WINDOW_CLASS};
    use std::collections::BTreeSet;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{BOOL, PCWSTR, PWSTR, w};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn single_instance() -> bool {
        unsafe {
            let _m = CreateMutexW(None, true, w!("Local\\LiveWallX.Studio"));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let title = wide(crate::studio::WINDOW_TITLE);
                if let Ok(h) = FindWindowW(None, PCWSTR(title.as_ptr())) {
                    let _ = ShowWindow(h, SW_RESTORE);
                    let _ = SetForegroundWindow(h);
                }
                return false;
            }
            // Keep the mutex for the life of the process.
            std::mem::forget(_m);
        }
        true
    }

    pub fn find_engine_window() -> Option<HWND> {
        let class = wide(ENGINE_WINDOW_CLASS);
        unsafe { FindWindowW(PCWSTR(class.as_ptr()), None).ok() }
    }

    pub fn send_command(cmd: &Command) -> bool {
        let Some(h) = find_engine_window() else { return false };
        let data = cmd.to_bytes();
        let cds = COPYDATASTRUCT { dwData: COPYDATA_MAGIC, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
        let mut res = 0usize;
        unsafe {
            SendMessageTimeoutW(
                h,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(&cds as *const _ as isize),
                SMTO_ABORTIFHUNG,
                2000,
                Some(&mut res),
            )
            .0 != 0
        }
    }

    /// Native "choose folder" dialog.
    pub fn pick_folder(title: &str) -> Option<std::path::PathBuf> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dlg.GetOptions().ok()?;
            dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
            let t = wide(title);
            let _ = dlg.SetTitle(PCWSTR(t.as_ptr()));
            dlg.Show(None).ok()?;
            let item = dlg.GetResult().ok()?;
            let p: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(std::path::PathBuf::from)
        }
    }

    /// Native "open file" dialog. `filter` like ("Images", "*.png;*.jpg").
    pub fn pick_file(title: &str, filter: (&str, &str)) -> Option<std::path::PathBuf> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let t = wide(title);
            let _ = dlg.SetTitle(PCWSTR(t.as_ptr()));
            let (n, p) = (wide(filter.0), wide(filter.1));
            let spec = [windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(p.as_ptr()) }];
            let _ = dlg.SetFileTypes(&spec);
            dlg.Show(None).ok()?;
            let item = dlg.GetResult().ok()?;
            let p: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(std::path::PathBuf::from)
        }
    }

    /// Open a folder (or select a file) in Explorer.
    pub fn reveal(path: &std::path::Path) {
        let _ = if path.is_file() {
            std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn()
        } else {
            std::process::Command::new("explorer.exe").arg(path).spawn()
        };
    }

    /// Exe names of apps that currently have a visible window (for app rules).
    pub fn windowed_apps() -> Vec<String> {
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            let set = unsafe { &mut *(lp.0 as *mut BTreeSet<String>) };
            unsafe {
                if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut buf = [0u16; 520];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                            let full = String::from_utf16_lossy(&buf[..len as usize]);
                            if let Some(n) = full.rsplit('\\').next() {
                                let n = n.to_ascii_lowercase();
                                if n != "explorer.exe" && !n.starts_with("livewallx") {
                                    set.insert(n);
                                }
                            }
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }
            true.into()
        }
        let mut set = BTreeSet::new();
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut set as *mut _ as isize));
        }
        set.into_iter().collect()
    }

    pub fn local_hm() -> (u16, u16) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (t.wHour, t.wMinute)
    }

    pub fn fonts_dir() -> std::path::PathBuf {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        std::path::PathBuf::from(windir).join("Fonts")
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
mod imp_stub {
    pub fn single_instance() -> bool {
        true
    }
    pub fn pick_folder(_t: &str) -> Option<std::path::PathBuf> {
        None
    }
    pub fn pick_file(_t: &str, _f: (&str, &str)) -> Option<std::path::PathBuf> {
        None
    }
    pub fn reveal(_p: &std::path::Path) {}
    pub fn windowed_apps() -> Vec<String> {
        vec![]
    }
    pub fn fonts_dir() -> std::path::PathBuf {
        "/usr/share/fonts".into()
    }
    pub fn local_hm() -> (u16, u16) {
        (12, 0)
    }
}

#[cfg(not(windows))]
pub use imp_stub::*;
