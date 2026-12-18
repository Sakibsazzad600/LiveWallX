//! Talking to the LiveWallX engine process.

use lwx_common::ipc::Command;
use lwx_common::state::EngineState;
use std::time::{Duration, Instant, SystemTime};

pub fn engine_exe() -> std::path::PathBuf {
    lwx_common::paths::exe_dir().join("LiveWallX.exe")
}

#[cfg(windows)]
pub fn is_running() -> bool {
    crate::win::find_engine_window().is_some()
}

#[cfg(not(windows))]
pub fn is_running() -> bool {
    false
}

pub fn start() -> bool {
    std::process::Command::new(engine_exe()).arg("--reload").spawn().is_ok()
}

#[cfg(windows)]
pub fn send(cmd: &Command) -> bool {
    crate::win::send_command(cmd)
}

#[cfg(not(windows))]
pub fn send(_cmd: &Command) -> bool {
    false
}

pub fn stop() {
    send(&Command::Quit);
}

/// Quit the engine, wait for it to exit, start it again.
pub fn restart() {
    stop();
    let t = Instant::now();
    while is_running() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    start();
}

/// Polls `state.json` written by the engine.
#[derive(Default)]
pub struct Link {
    pub state: EngineState,
    pub running: bool,
    last_poll: Option<Instant>,
    last_mtime: Option<SystemTime>,
}

impl Link {
    pub fn poll(&mut self) {
        if self.last_poll.is_some_and(|t| t.elapsed() < Duration::from_millis(800)) {
            return;
        }
        self.last_poll = Some(Instant::now());
        self.running = is_running();
        let path = lwx_common::paths::state_path();
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime != self.last_mtime {
            self.last_mtime = mtime;
            if let Some(s) = EngineState::load() {
                self.state = s;
            }
        }
        if !self.running {
            self.state.running = false;
        }
    }

    pub fn force_poll(&mut self) {
        self.last_poll = None;
        self.last_mtime = None;
    }
}
