//! LiveWallX engine: the small background process that plays live wallpapers
//! behind the desktop icons. Everything with a UI lives in LiveWallX Studio.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("LiveWallX engine only runs on Windows.");
}
