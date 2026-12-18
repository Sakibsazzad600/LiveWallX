# LiveWallX

Live wallpapers for Windows 10 / 11, written in Rust for very low RAM use.
Plays your Wallpaper Engine **video** and **web** wallpapers (workshop folders work as-is),
plain videos / GIFs / images, and scenes you make yourself in the built-in editor.

## Features

**Playback**
- Wallpaper behind the desktop icons, starts with Windows (right after login)
- Video (mp4, webm, mkv, mov, avi, GIF…) via mpv with GPU hardware decoding
- Web wallpapers (HTML/JS/WebGL) via WebView2, with the Wallpaper Engine JS API:
  `wallpaperPropertyListener` (user properties, general properties, `setPaused`),
  `wallpaperRegisterAudioListener` (128-band audio), media listener stubs
- Images with fit / align / brightness / contrast / saturation / gamma / mirror
- LiveWallX scenes (made in the editor)
- Reads Wallpaper Engine `project.json`: title, preview, tags, user properties
- Scene (`.pkg`) and application (`.exe`) workshop items are skipped

**Monitors**
- Different wallpaper per monitor, same on all, or one wallpaper spanned across all
- Profiles (save a setup, switch from the tray)
- Handles monitor plug/unplug, DPI changes and Explorer restarts

**Performance**
- Pause / stop / mute automatically when: a game or app is fullscreen, an app is maximized,
  another app has focus, on battery, battery saver, PC locked / Remote Desktop
- Per-monitor pausing (the other screens keep playing)
- App rules: e.g. stop wallpapers while `valorant.exe` is running
- Auto-mute when another app plays sound
- Long pauses turn into a full stop that frees RAM/VRAM and shows a still frame
- FPS limit for web/scene wallpapers, low-quality mode for weak GPUs

**Library & playlists**
- Folder scanning, thumbnails, search, filter by type/tag, sort, favorites
- Per-wallpaper settings with live preview: fit, position, speed, volume, colors
- Wallpaper Engine property editor (colors, sliders, checkboxes, combos, text)
- Playlists: every N minutes, at every startup, by time of day, or manual; shuffle

**Interactive**
- Mouse input forwarded to web/scene wallpapers (move + click)
- Audio-reactive wallpapers (system sound via WASAPI loopback)

**Editor** (Studio → Editor)
- Layers: image, video, text, clock, particles, audio visualizer
- Particles: snow, rain, fireflies, dust, sparkle, bubbles, stars, sakura, embers, confetti
  (mouse repel, react to music)
- Effects: parallax, shake, sway, float, breathe, spin, pulse to music, fade with music,
  water/wave, blur, glow, hue shift/cycle, color adjust; blend modes
- Auto-saves; scenes set as wallpaper update on the desktop while you edit

**Other**
- Tray menu (pause, next, previous, mute, hide icons, profiles, exit)
- Global hotkeys (next, previous, pause, mute, hide icons, open)
- Hide desktop icons

## Install

Download the zip from **Actions → latest build → Artifacts** (or Releases), unzip, run `Install.cmd`.
See `packaging/README.txt` for details.

Requirements: Windows 10 1809+ or Windows 11, x64. WebView2 Runtime (built into Windows 11
and current Windows 10) for web/scene wallpapers.

## Build

```powershell
cargo build --release
./packaging/get-mpv.ps1 -Dest target/release     # downloads libmpv-2.dll
./packaging/package.ps1 -Bin target/release -Out dist
```

Cross-compiling from Linux also works (`--target x86_64-pc-windows-gnu`, needs mingw-w64).

## How it works

```
LiveWallX.exe (engine, ~1.3 MB)            LiveWallXStudio.exe (UI, only while open)
 ├─ attaches windows behind the icons        ├─ library, displays, playlists
 │  (WorkerW / Windows 11 24H2 Progman)      ├─ performance rules, settings
 ├─ mpv player per monitor (video)           └─ scene editor
 ├─ WebView2 per monitor (web/scene)               │  writes %APPDATA%\LiveWallX\config.json
 ├─ GDI painter (images, still frames)             └─ sends commands (WM_COPYDATA)
 ├─ pause rules, playlists, tray, hotkeys
 └─ writes state.json for Studio
```

| Crate | What |
|---|---|
| `crates/lwx-common` | config, library scan, `project.json`, scene format, IPC |
| `crates/lwx-engine` | the background engine (`LiveWallX.exe`) |
| `crates/lwx-studio` | the UI (`LiveWallXStudio.exe`, egui) |
| `runtime/scene` | scene player (HTML canvas) |

## Troubleshooting

- **Wallpaper doesn't show:** Studio → Settings → Advanced → *Desktop attach mode*, try the
  other options. Logs: `%APPDATA%\LiveWallX\engine.log`.
- **Video wallpapers don't play:** `libmpv-2.dll` is missing. Studio → Settings → *Download video engine*.

## License

MIT
