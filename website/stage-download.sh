#!/bin/sh
set -eu
cd "$(dirname "$0")"
archive=../Build/Notarized/Cormac-0.1.0-arm64-38a28b4.zip
digest=2e1889a98132964e3cde312d4a5441eab822a14c25231faf1d5487a814387c55
printf '%s  %s\n' "$digest" "$archive" | shasum -a 256 -c -
mkdir -p downloads
cp "$archive" downloads/Cormac-0.1.0-arm64.zip
