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
cargo build --locked -p cormac-web -p cormac-link --target wasm32-unknown-unknown --profile web --target-dir "$target"
mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out" --out-name cormac --no-typescript \
    "$target/wasm32-unknown-unknown/web/cormac-web.wasm"
wasm-bindgen --target web --out-dir "$out" --out-name link --no-typescript \
    "$target/wasm32-unknown-unknown/web/cormac_link.wasm"
# Binaryen removes unreachable code and debug names left in the bindgen output.
optimize=${CORMAC_WASM_OPT:-auto}
case "$optimize" in
    auto) if command -v wasm-opt >/dev/null; then optimize=1; else optimize=0; fi;;
    0|1) ;;
    *) echo 'CORMAC_WASM_OPT must be auto, 0 or 1' >&2; exit 2;;
esac
total=0
for name in cormac link; do
    file="$out/${name}_bg.wasm"
    if [ "$optimize" = 1 ]; then
        wasm-opt -Oz --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int \
            --enable-mutable-globals --enable-reference-types --enable-multivalue \
            --strip-debug --strip-producers "$file" -o "$file.next"
        mv "$file.next" "$file"
    fi
    gzip -n -9 -c "$file" > "$file.gz.next"
    mv "$file.gz.next" "$file.gz"
    total=$((total + $(wc -c < "$file.gz")))
done
echo "Compressed WebAssembly (UI and pairing): $total bytes"
if [ "$optimize" = 1 ] && [ "$total" -gt 16777216 ]; then
    echo 'Optimized WebAssembly exceeds the 16 MiB release budget' >&2
    exit 1
fi
cp crates/web/static/* "$out/"
echo "$PWD/$out"
./scripts/package-web.sh
