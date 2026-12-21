#!/bin/sh
# Package the browser client without any native host, identity or profile files.
set -eu
cd "$(dirname "$0")/.."
site=Build/Site
mkdir -p "$site"
for name in cormac link; do
    cp "Build/Web/$name.js" "$site/"
    cp "Build/Web/${name}_bg.wasm.gz" "$site/$name.bin"
done
for file in icon.png boot.js mobile.js browser.css browser.js pair.js; do cp "crates/web/static/$file" "$site/"; done
sed 's/<html lang="en">/<html lang="en" data-packed>/' crates/web/static/index.html > "$site/index.html"
(
    cd "$site"
    zip -q -X - index.html icon.png boot.js mobile.js browser.css browser.js pair.js cormac.js cormac.bin link.js link.bin > ../Cormac-Web.zip.next
)
mv Build/Cormac-Web.zip.next Build/Cormac-Web.zip
echo "$PWD/Build/Cormac-Web.zip"
