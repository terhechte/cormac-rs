# Cormac landing page

Open `index.html` directly or run `python3 -m http.server 8743 --bind 127.0.0.1` from this folder. The page has no build step or external runtime dependencies.

## Release download

Run `./stage-download.sh` before deploying. It verifies the SHA-256 digest of the local notarized Apple silicon archive in `../Build/Notarized/` and copies it into `downloads/`. Both locations are ignored by Git. A clean checkout needs the release archive supplied separately.

To update the release, change the input filename, digest, and destination in the script and the two download links, sizes, and version in `index.html`. Serve `index.html`, `site.js`, `preview.js`, `styles.css`, `media/`, and `downloads/` together. Use a static host with byte-range support for seeking in MP4 files.

## Media

The screenshots and silent recordings show the native Rust app at revision 6b1b119 with an isolated Pulse demo workspace, sample shell output, a local ACP test agent, and a sample dashboard. The linked release is 38a28b4 and predates the latest Mac menus and Settings changes. No provider account or personal workspace was used in the demo. The workspace video has pauses trimmed, and the agent video is cropped and sped up. The time cues in `site.js` match these edits.

The icon comes from `crates/web/static/icon.png`. Inter Latin is bundled with its OFL license in `media/`.

The interactive hero uses cropped native captures on a shared 17-second timeline in `preview.js`. The search results are from sample conversations in the isolated Pulse, Atlas, and Relay projects. The hero pauses out of view, while a media dialog is open, and in background tabs. With reduced motion enabled, the scene buttons select representative stills until the visitor chooses Play.
