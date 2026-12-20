#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if command -v rustup >/dev/null 2>&1; then
    toolchain=$(rustup which cargo)
    export PATH="${toolchain%/*}:$PATH"
fi
profile=${1:-dev}
case "$profile" in dev) folder=debug;; release) folder=release;; *) echo 'Usage: make-app-bundle.sh [dev|release]' >&2; exit 2;; esac
cargo build --locked --profile "$profile" -p Cormac
out="Build/Cormac.app/Contents"
mkdir -p "$out/MacOS" "$out/Resources"
cp crates/history/NOTICE.md "$out/Resources/"
cp "${CARGO_TARGET_DIR:-target}/$folder/Cormac" "$out/MacOS/Cormac.next"
mv "$out/MacOS/Cormac.next" "$out/MacOS/Cormac"
cat > "$out/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Cormac</string>
<key>CFBundleExecutable</key><string>Cormac</string>
<key>CFBundleIdentifier</key><string>com.terhechte.CormacRust</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppTransportSecurity</key><dict>
    <key>NSAllowsLocalNetworking</key><true/>
</dict>
</dict></plist>
PLIST
codesign --force --sign - Build/Cormac.app
codesign --verify Build/Cormac.app
printf '%s\n' "$PWD/Build/Cormac.app"
