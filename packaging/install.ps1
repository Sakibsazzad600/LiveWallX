# Installs LiveWallX for the current user (no admin needed):
#   - copies the app to %LOCALAPPDATA%\Programs\LiveWallX
#   - adds a Start menu shortcut
#   - downloads the video engine if it isn't bundled
#   - starts LiveWallX (it registers itself to start with Windows)
$ErrorActionPreference = 'Stop'
$src = $PSScriptRoot
$dst = Join-Path $env:LOCALAPPDATA 'Programs\LiveWallX'

Write-Host "Installing LiveWallX to $dst" -ForegroundColor Cyan
Get-Process LiveWallX, LiveWallXStudio -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 500
New-Item -ItemType Directory $dst -Force | Out-Null
Copy-Item (Join-Path $src '*') $dst -Recurse -Force -Exclude 'Install.cmd'

$shell = New-Object -ComObject WScript.Shell
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'LiveWallX.lnk'
$lnk = $shell.CreateShortcut($menu)
$lnk.TargetPath = Join-Path $dst 'LiveWallXStudio.exe'
$lnk.WorkingDirectory = $dst
$lnk.Description = 'LiveWallX live wallpapers'
$lnk.Save()

if (-not (Test-Path (Join-Path $dst 'libmpv-2.dll'))) {
    & (Join-Path $dst 'tools\get-mpv.ps1') -Dest $dst
}

Start-Process (Join-Path $dst 'LiveWallX.exe')
Write-Host "Done! LiveWallX is running. Find it in the Start menu or the tray." -ForegroundColor Green
Start-Sleep -Seconds 2
