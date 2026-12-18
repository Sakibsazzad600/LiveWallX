# Removes LiveWallX for the current user. Add -Purge to also delete settings
# (%APPDATA%\LiveWallX). Your wallpaper files are never touched.
param([switch]$Purge)
$dst = Join-Path $env:LOCALAPPDATA 'Programs\LiveWallX'

if (Test-Path (Join-Path $dst 'LiveWallX.exe')) { & (Join-Path $dst 'LiveWallX.exe') --quit }
Start-Sleep -Seconds 1
Get-Process LiveWallX, LiveWallXStudio -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'LiveWallX' -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath('Programs')) 'LiveWallX.lnk') -ErrorAction SilentlyContinue
Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
if ($Purge) { Remove-Item (Join-Path $env:APPDATA 'LiveWallX') -Recurse -Force -ErrorAction SilentlyContinue }
Write-Host "LiveWallX removed." -ForegroundColor Green
