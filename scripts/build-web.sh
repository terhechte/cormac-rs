#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if command -v rustup >/dev/null 2>&1; then
    # Keep rustup's environment for rust-lld and rust-objcopy on macOS.
    export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
fi
target="${CORMAC_WEB_TARGET_DIR:-target/webcheck}"
out="Build/Web"
version=$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/"/,"",$3); print $3; exit}' Cargo.lock)
if [ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]; then
    echo "Install the matching CLI with cargo install wasm-bindgen-cli --version $version --locked" >&2
    exit 1
fi
cargo build --locked -p cormac-web --target wasm32-unknown-unknown --profile web --target-dir "$target"
mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out" --out-name cormac --no-typescript \
    "$target/wasm32-unknown-unknown/web/cormac-web.wasm"
gzip -n -6 -c "$out/cormac_bg.wasm" > "$out/cormac_bg.wasm.gz.next"
mv "$out/cormac_bg.wasm.gz.next" "$out/cormac_bg.wasm.gz"
echo "$PWD/$out"
