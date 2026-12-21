#!/bin/sh
# Stage only public assets. Never merge an existing directory into a deployment.
set -eu
cd "$(dirname "$0")/.."
stage=$(mktemp -d Build/site.XXXXXX)
trap 'rm -rf "$stage"' EXIT
site="$stage/Site"
mkdir "$site"
for name in cormac link; do
    cp "Build/Web/$name.js" "$site/"
    cp "Build/Web/${name}_bg.wasm.gz" "$site/$name.bin"
    gzip -t "$site/$name.bin"
done
for file in icon.png boot.js mobile.js browser.css browser.js pair.js; do cp "crates/web/static/$file" "$site/"; done
sed 's/<html lang="en">/<html lang="en" data-packed>/' crates/web/static/index.html > "$site/index.html"
cat > "$site/_headers" <<HEADERS
/*
  Content-Security-Policy: $(cat crates/web/static/policy.txt)
  Referrer-Policy: no-referrer
  Permissions-Policy: camera=(self), microphone=(), geolocation=()
  X-Content-Type-Options: nosniff
  Cross-Origin-Resource-Policy: same-origin
  Cache-Control: no-cache
HEADERS
(
    cd "$site"
    zip -q -X - _headers index.html icon.png boot.js mobile.js browser.css browser.js pair.js cormac.js cormac.bin link.js link.bin > ../Cormac-Web.zip
    unzip -tq ../Cormac-Web.zip
)
if [ -e Build/Site ] || [ -L Build/Site ]; then
    # Refuse to overwrite non-build files, including hidden files and symlinks.
    if [ ! -d Build/Site ] || [ -L Build/Site ]; then echo "Invalid Build/Site" >&2; exit 1; fi
    for old in Build/Site/* Build/Site/.[!.]* Build/Site/..?*; do
        if [ ! -e "$old" ] && [ ! -L "$old" ]; then continue; fi
        if [ ! -f "$old" ] || [ -L "$old" ] || [ ! -f "$site/${old##*/}" ]; then
            echo "Move unexpected file out of Build/Site before packaging: $old" >&2
            exit 1
        fi
    done
    mv Build/Site "$stage/previous"
fi
if ! mv "$site" Build/Site; then
    if [ -d "$stage/previous" ]; then mv "$stage/previous" Build/Site; fi
    exit 1
fi
mv "$stage/Cormac-Web.zip" Build/Cormac-Web.zip
echo "$PWD/Build/Cormac-Web.zip"
