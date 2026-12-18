LiveWallX - live wallpapers for Windows 10 / 11
================================================

Install
-------
1. Double-click Install.cmd
   (installs for your user into %LOCALAPPDATA%\Programs\LiveWallX, adds a
   Start menu entry, downloads the video engine if needed and starts LiveWallX)

Or run it portable: double-click LiveWallX.exe in this folder.
If libmpv-2.dll is missing, LiveWallX offers to download it the first time a
video wallpaper is played (or run tools\get-mpv.ps1).

Use
---
* Put downloaded wallpapers (folders or .zip files) into Documents\LiveWallX\Wallpapers
  - they appear in the library by themselves. Or drag them onto the LiveWallX window.
* You can also add other folders, e.g. your Wallpaper Engine workshop folder:
  ...\Steam\steamapps\workshop\content\431960
* Double-click a wallpaper to set it. Right-click for more options.
* Closing the window does NOT stop the wallpaper. Use the tray icon to pause,
  skip, mute or exit.
* LiveWallX starts with Windows and pauses itself while games run fullscreen.

Files
-----
LiveWallX.exe        background engine (plays wallpapers, tray icon)
LiveWallXStudio.exe  the window (library, displays, playlists, editor, settings)
libmpv-2.dll         mpv video engine (video wallpapers)
WebView2Loader.dll   Microsoft WebView2 loader (web & scene wallpapers)
runtime\             scene wallpaper player
tools\get-mpv.ps1    downloads libmpv-2.dll

Settings and logs: %APPDATA%\LiveWallX
Uninstall: run uninstall.ps1 (add -Purge to delete settings too)
