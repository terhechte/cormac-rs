#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if command -v rustup >/dev/null 2>&1; then
    # Keep rustup's environment for rust-lld and rust-objcopy on macOS.
    export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
fi
usage() {
    echo 'Usage: make-app-bundle.sh [dev|release] [--web]' >&2
    exit 2
}
profile=dev
case "${1:-}" in dev|release) profile=$1; shift;; esac
case "$profile" in dev) folder=debug;; release) folder=release;; esac
if [ "$#" -gt 0 ]; then
    [ "$#" -eq 1 ] && [ "$1" = "--web" ] || usage
    ./scripts/build-web.sh
fi
cargo build --locked --profile "$profile" -p Cormac
version=$(awk '/^\[package\]$/ {pkg=1} pkg && /^version = / {gsub(/"/,"",$3);print $3;exit}' Cargo.toml)
stage=$(mktemp -d Build/bundle.XXXXXX)
trap 'rm -rf "$stage"' EXIT
out="$stage/Cormac.app/Contents"
mkdir -p "$out/MacOS" "$out/Resources"
# Xcode compiles the original Icon Composer layers and the legacy fallback.
xcrun actool --compile "$out/Resources" --platform macosx --target-device mac \
    --minimum-deployment-target 12.0 --app-icon new-icon \
    --output-format human-readable-text --output-partial-info-plist "$stage/icon.plist" \
    packaging/new-icon.icon
test -s "$out/Resources/Assets.car"
test -s "$out/Resources/new-icon.icns"
cp crates/history/NOTICE.md "$out/Resources/"
if [ -f Build/Web/cormac_bg.wasm.gz ] && [ -f Build/Web/link_bg.wasm.gz ]; then
    mkdir -p "$out/Resources/Web"
    for module in cormac link; do
        cp "Build/Web/$module.js" "Build/Web/${module}_bg.wasm" "Build/Web/${module}_bg.wasm.gz" "$out/Resources/Web/"
    done
fi
cp "${CARGO_TARGET_DIR:-target}/$folder/Cormac" "$out/MacOS/Cormac.next"
mv "$out/MacOS/Cormac.next" "$out/MacOS/Cormac"
cat > "$out/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Cormac</string>
<key>CFBundleExecutable</key><string>Cormac</string>
<key>CFBundleIdentifier</key><string>com.terhechte.CormacRust</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppTransportSecurity</key><dict>
    <key>NSAllowsLocalNetworking</key><true/>
</dict>
</dict></plist>
PLIST
/usr/libexec/PlistBuddy -c "Merge $stage/icon.plist" "$out/Info.plist"
codesign --force --sign - "$stage/Cormac.app"
codesign --verify --strict "$stage/Cormac.app"
# Replace the bundle as a unit so old web assets or frameworks never leak into a build.
if [ -e Build/Cormac.app ]; then mv Build/Cormac.app "$stage/previous.app"; fi
if ! mv "$stage/Cormac.app" Build/Cormac.app; then
    if [ -e "$stage/previous.app" ]; then mv "$stage/previous.app" Build/Cormac.app; fi
    exit 1
fi
printf '%s\n' "$PWD/Build/Cormac.app"
