# Downloads the mpv video engine (libmpv-2.dll) used by LiveWallX for video wallpapers.
# Source: official mpv Windows builds by shinchiro on GitHub.
#
#   tools\get-mpv.ps1             -> puts libmpv-2.dll next to LiveWallX.exe
#   tools\get-mpv.ps1 -Restart    -> same, then restarts LiveWallX
#   get-mpv.ps1 -Dest <folder>    -> used by the build (CI)
param(
    [string]$Dest = "",
    [switch]$Restart
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

if (-not $Dest) {
    # Script lives in <app>\tools\
    $Dest = Split-Path -Parent $PSScriptRoot
}
$Dest = (Resolve-Path $Dest).Path

try {
    Write-Host "LiveWallX: downloading the mpv video engine..." -ForegroundColor Cyan
    $headers = @{ 'User-Agent' = 'LiveWallX' }
    $rel = Invoke-RestMethod 'https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest' -Headers $headers
    # Plain x86_64 build (the -v3 build needs AVX2).
    $asset = $rel.assets | Where-Object { $_.name -match '^mpv-dev-x86_64-\d{8}' } | Select-Object -First 1
    if (-not $asset) { $asset = $rel.assets | Where-Object { $_.name -like 'mpv-dev-x86_64*' } | Select-Object -First 1 }
    if (-not $asset) { throw "No mpv-dev-x86_64 package in the latest release." }

    $tmp = Join-Path $env:TEMP $asset.name
    Write-Host "  $($asset.name) ($([math]::Round($asset.size / 1MB, 1)) MB)"
    Invoke-WebRequest $asset.browser_download_url -OutFile $tmp -UseBasicParsing -Headers $headers

    $out = Join-Path $env:TEMP 'lwx-mpv'
    if (Test-Path $out) { Remove-Item $out -Recurse -Force }
    New-Item -ItemType Directory $out | Out-Null

    # .7z: try 7-Zip, then Windows' built-in tar (libarchive).
    $sevenZip = @("$env:ProgramFiles\7-Zip\7z.exe", "${env:ProgramFiles(x86)}\7-Zip\7z.exe", (Get-Command 7z -ErrorAction SilentlyContinue).Source) |
        Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if ($sevenZip) {
        & $sevenZip x $tmp "-o$out" -y | Out-Null
    } else {
        tar -xf $tmp -C $out
    }
    $dll = Get-ChildItem $out -Recurse -Filter 'libmpv-2.dll' | Select-Object -First 1
    if (-not $dll) { throw "Could not extract libmpv-2.dll (install 7-Zip and try again)." }

    # Stop a running engine (it must reload to pick up the new DLL).
    $engine = Join-Path $Dest 'LiveWallX.exe'
    if ((Test-Path $engine) -and (Get-Process LiveWallX -ErrorAction SilentlyContinue)) {
        & $engine --quit
        for ($i = 0; $i -lt 20 -and (Get-Process LiveWallX -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
    }
    Copy-Item $dll.FullName (Join-Path $Dest 'libmpv-2.dll') -Force
    Remove-Item $tmp -Force -ErrorAction SilentlyContinue
    Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "Done: $(Join-Path $Dest 'libmpv-2.dll')" -ForegroundColor Green

    if ($Restart) {
        # Wait for the old engine to exit, then start again.
        for ($i = 0; $i -lt 20 -and (Get-Process LiveWallX -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
        Start-Process (Join-Path $Dest 'LiveWallX.exe')
    }
} catch {
    Write-Host "Failed: $_" -ForegroundColor Red
    Write-Host "You can download it by hand: https://github.com/shinchiro/mpv-winbuild-cmake/releases (mpv-dev-x86_64-*.7z) and put libmpv-2.dll next to LiveWallX.exe."
    if (-not $env:CI) { Read-Host "Press Enter to close" }
    exit 1
}
