#!/bin/sh
# Render the real UI with deterministic terminal and agent fixtures, without a host.
set -eu
cd "$(dirname "$0")/.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
command -v magick >/dev/null || { echo 'Install ImageMagick 7 to compare screenshots' >&2; exit 1; }
mkdir -p Build/visual
out=$(mktemp -d Build/visual/run.XXXXXX)
echo "Visual artifacts: $PWD/$out"
cargo run --locked -p cormac-ui --example minimap -- "$PWD/$out"
failed=0
for name in workspace all pending current; do
    image="$out/$name.png"
    [ "$(magick identify -format '%wx%h' "$image")" = 1320x840 ]
    [ "$(magick identify -format '%k' "$image")" -gt 100 ] || { echo "$name is blank"; exit 1; }
    # Ignore tiny rounding differences and allow up to 0.1% of the frame for cursors.
    count=$(magick "tests/visual/$name.png" "$image" -compose difference -composite \
        -channel RGB -separate -evaluate-sequence max -threshold '4%' \
        -write "$out/$name-diff.png" -format '%[fx:round(mean*w*h)]' info:)
    echo "$name: $count changed pixels"
    if [ "$count" -gt 1108 ]; then failed=1; fi
done
for pair in 'all pending' 'pending current' 'all current'; do
    set -- $pair
    if cmp -s "$out/$1.png" "$out/$2.png"; then echo "$1 and $2 are identical"; exit 1; fi
done
exit "$failed"
