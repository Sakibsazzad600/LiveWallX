# Builds the release folder + zip from compiled binaries (used by CI).
#   ./packaging/package.ps1 -Bin target/release -Out dist
param(
    [string]$Bin = "target/release",
    [string]$Out = "dist"
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "LiveWallX-$version-windows-x64"
$dir = Join-Path $Out $name
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory $dir, (Join-Path $dir 'tools'), (Join-Path $dir 'runtime') -Force | Out-Null

Copy-Item (Join-Path $Bin 'LiveWallX.exe') $dir
Copy-Item (Join-Path $Bin 'LiveWallXStudio.exe') $dir
$loader = Get-ChildItem (Join-Path $Bin 'build') -Recurse -Filter 'WebView2Loader.dll' | Where-Object { $_.FullName -match '\\x64\\' } | Select-Object -First 1
if ($loader) { Copy-Item $loader.FullName $dir }
if (Test-Path (Join-Path $Bin 'libmpv-2.dll')) { Copy-Item (Join-Path $Bin 'libmpv-2.dll') $dir }
Copy-Item (Join-Path $root 'runtime\*') (Join-Path $dir 'runtime') -Recurse
Copy-Item (Join-Path $PSScriptRoot 'get-mpv.ps1') (Join-Path $dir 'tools')
Copy-Item (Join-Path $PSScriptRoot 'install.ps1'), (Join-Path $PSScriptRoot 'uninstall.ps1'), (Join-Path $PSScriptRoot 'Install.cmd') $dir
Copy-Item (Join-Path $PSScriptRoot 'README.txt') $dir

$zip = Join-Path $Out "$name.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $dir -DestinationPath $zip
Write-Host "Packaged $zip"
