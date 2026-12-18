//! Windows engine: window, message loop and event dispatch.

#[macro_use]
pub mod log;
mod app;
mod audio;
mod desktop;
mod host;
mod image;
mod media;
mod monitors;
mod mouse;
mod mpv;
mod scene;
mod system;
mod tray;
mod util;
mod web;

use app::App;
use lwx_common::ipc::{COPYDATA_MAGIC, Command, ENGINE_WINDOW_CLASS};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use util::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub const WM_APP_MPV: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_MOUSE: u32 = WM_APP + 3;
pub const WM_APP_WEB: u32 = WM_APP + 4;
pub const WM_APP_DRAIN: u32 = WM_APP + 5;

pub const TIMER_TICK: usize = 1;
pub const TIMER_MOUSE: usize = 2;
pub const TIMER_AUDIO: usize = 3;
pub const TIMER_REBUILD: usize = 4;

pub enum Event {
    Tick,
    MouseMove,
    MouseClicks,
    AudioFrame,
    Rebuild,
    Mpv,
    Web,
    Tray(u32),
    Hotkey(i32),
    Command(Command),
    TaskbarCreated,
    DisplayChanged,
    Session(u32),
    Power,
    EndSession,
    /// No-op: just process queued events.
    Drain,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// Queue an event and process the queue unless the app is already busy
/// (re-entrant window messages are handled right after the current one).
fn dispatch(ev: Event) {
    QUEUE.with(|q| q.borrow_mut().push_back(ev));
    APP.with(|a| {
        let Ok(mut guard) = a.try_borrow_mut() else { return };
        let Some(app) = guard.as_mut() else { return };
        while let Some(ev) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
            app.handle(ev);
        }
        app.flush_state();
        if app.quit {
            unsafe { PostQuitMessage(0) };
        }
    });
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let tb = TASKBAR_CREATED.with(|t| t.get());
    if tb != 0 && msg == tb {
        dispatch(Event::TaskbarCreated);
        return LRESULT(0);
    }
    match msg {
        WM_TIMER => {
            match wp.0 {
                TIMER_TICK => dispatch(Event::Tick),
                TIMER_MOUSE => dispatch(Event::MouseMove),
                TIMER_AUDIO => dispatch(Event::AudioFrame),
                TIMER_REBUILD => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_REBUILD);
                    }
                    dispatch(Event::Rebuild)
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
            if cds.dwData == COPYDATA_MAGIC && !cds.lpData.is_null() {
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                if let Some(cmd) = Command::from_bytes(bytes) {
                    // Reply to the sender right away; do the work after this message returns.
                    QUEUE.with(|q| q.borrow_mut().push_back(Event::Command(cmd)));
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_APP_DRAIN, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }
            LRESULT(0)
        }
        WM_APP_MPV => {
            dispatch(Event::Mpv);
            LRESULT(0)
        }
        WM_APP_WEB => {
            dispatch(Event::Web);
            LRESULT(0)
        }
        WM_APP_DRAIN => {
            dispatch(Event::Drain);
            LRESULT(0)
        }
        WM_APP_MOUSE => {
            dispatch(Event::MouseClicks);
            LRESULT(0)
        }
        WM_APP_TRAY => {
            dispatch(Event::Tray((lp.0 & 0xFFFF) as u32));
            LRESULT(0)
        }
        WM_HOTKEY => {
            dispatch(Event::Hotkey(wp.0 as i32));
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            dispatch(Event::DisplayChanged);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if wp.0 as u32 == SPI_SETWORKAREA.0 {
                dispatch(Event::DisplayChanged);
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            dispatch(Event::Session(wp.0 as u32));
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            dispatch(Event::Power);
            LRESULT(1)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                dispatch(Event::EndSession);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            dispatch(Event::Command(Command::Quit));
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Send a command to an already running engine. Returns false if none is running.
pub fn send_to_running(cmd: &Command) -> bool {
    unsafe {
        let class = wide(ENGINE_WINDOW_CLASS);
        let Ok(h) = FindWindowW(pcwstr(&class), None) else { return false };
        let data = cmd.to_bytes();
        let cds = COPYDATASTRUCT { dwData: COPYDATA_MAGIC, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
        let mut res = 0usize;
        let _ = SendMessageTimeoutW(
            h,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut res),
        );
        true
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // One engine per user session.
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\LiveWallX.Engine")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let cmd = if has("--quit") {
            Command::Quit
        } else if has("--next") {
            Command::Next { monitor: None }
        } else if has("--pause") {
            Command::TogglePause
        } else {
            Command::Reload
        };
        send_to_running(&cmd);
        // Double-clicking LiveWallX.exe again opens the UI.
        if !has("--quit") && !has("--next") && !has("--pause") && !has("--autostart") && !has("--reload") {
            system::open_studio(&[]);
        }
        return;
    }
    if has("--quit") {
        return;
    }

    unsafe {
        let _ = OleInitialize(None); // STA: needed by WebView2 and WIC
    }
    log!("LiveWallX engine {} starting (args {:?})", lwx_common::VERSION, args);

    let hwnd = unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class = wide(ENGINE_WINDOW_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: pcwstr(&class),
            hIcon: LoadIconW(Some(hinst.into()), windows::core::PCWSTR(1 as _)).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        // A hidden top-level window (not message-only) so we get broadcasts like
        // WM_DISPLAYCHANGE, WM_POWERBROADCAST and "TaskbarCreated".
        match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            pcwstr(&class),
            w!("LiveWallX Engine"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log!("cannot create engine window: {e}");
                return;
            }
        }
    };

    TASKBAR_CREATED.with(|t| t.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }));
    unsafe {
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        // Allow Studio (normal integrity) to send WM_COPYDATA even if we were started elevated.
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
    }

    let app = App::new(hwnd, has("--autostart"));
    APP.with(|a| *a.borrow_mut() = Some(app));
    dispatch(Event::Rebuild);
    unsafe {
        SetTimer(Some(hwnd), TIMER_TICK, 1000, None);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    log!("engine shutting down");
    APP.with(|a| {
        if let Some(app) = a.borrow_mut().take() {
            app.shutdown();
        }
    });
    unsafe {
        let _ = WTSUnRegisterSessionNotification(hwnd);
        let _ = DestroyWindow(hwnd);
    }
    desktop::refresh_system_wallpaper();
}
