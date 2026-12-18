//! LiveWallX Studio: the window where you manage wallpapers, monitors,
//! playlists, performance rules and settings. It only runs while open;
//! the small LiveWallX engine keeps playing wallpapers in the background.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod engine;
mod importer;
mod pages;
mod studio;
mod theme;
mod thumbs;
mod win;

fn main() -> eframe::Result {
    let welcome = std::env::args().any(|a| a == "--welcome");
    if !win::single_instance() {
        return Ok(());
    }
    // Start the engine if it isn't running (Studio is useless without it).
    let _ = std::fs::create_dir_all(lwx_common::paths::wallpapers_dir());
    if !engine::is_running() {
        engine::start();
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon_256.png")).ok();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(studio::WINDOW_TITLE)
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([860.0, 540.0])
        .with_drag_and_drop(true);
    if let Some(i) = icon {
        viewport = viewport.with_icon(std::sync::Arc::new(i));
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        studio::WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(studio::Studio::new(cc, welcome)))),
    )
}
