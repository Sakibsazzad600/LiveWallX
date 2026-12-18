#!/usr/bin/env bash
# Package a cross-compiled (x86_64-pc-windows-gnu) build from Linux.
set -euo pipefail
cd "$(dirname "$0")/.."
BIN=target/x86_64-pc-windows-gnu/release
VER=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
NAME="LiveWallX-$VER-windows-x64"
OUT=dist/$NAME
rm -rf "$OUT" "dist/$NAME.zip"
mkdir -p "$OUT/tools" "$OUT/runtime"
cp "$BIN/LiveWallX.exe" "$BIN/LiveWallXStudio.exe" "$OUT/"
cp "$(ls -d $BIN/build/webview2-com-sys-*/out/x64/WebView2Loader.dll | head -1)" "$OUT/"
[ -f "$BIN/libmpv-2.dll" ] && cp "$BIN/libmpv-2.dll" "$OUT/" || true
cp -r runtime/* "$OUT/runtime/"
cp packaging/get-mpv.ps1 "$OUT/tools/"
cp packaging/install.ps1 packaging/uninstall.ps1 packaging/Install.cmd packaging/README.txt "$OUT/"
(cd dist && zip -qr "$NAME.zip" "$NAME")
echo "dist/$NAME.zip"
