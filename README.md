# Cormac for macOS, Linux and Windows

Cormac keeps terminals, ACP agents, file browsers, image previews and web pages side by side in a horizontal workspace. Each project has a folder, a tab, a selected pane and an optional Quick Terminal. The host owns the processes. On macOS, closing the window hides the app and leaves work running. Click Cormac in the Dock to return. Use **⌘Q** to save and shut down.

This Rust version of Cormac uses a separate profile from the [original Swift version](https://github.com/terhechte/Cormac).

## Run

Keep the two Rust checkouts adjacent as `Rust/cormac-rs` and `Rust/hyperUI`. Use the matching hyperUI changes in `crates/hui-acp`, `crates/hui-design` and `src/terminal`, including `src/terminal/search.rs`. The workspace uses the Bevy 0.20.1 patches in hyperUI’s `third_party`.

With Xcode 26 or newer selected for Icon Composer and a current stable Rust toolchain installed, run these from this directory.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
./scripts/make-app-bundle.sh
/usr/bin/open Build/Cormac.app
```

The script builds an ad-hoc signed development app. Pass `release` for an optimized build. You can also use `cargo run --locked -- /path/to/project`. The optional folder seeds a new profile and defaults to your home directory. Subsequent launches restore the saved workspace. Use the **+** beside the project tabs to open another folder.

The app uses Swift Cormac’s original Icon Composer bundle. Run `./sign.sh` after building to sign `Build/Cormac.app` locally with Developer ID. See [Mac distribution and update testing](packaging/README.md) for a local release rehearsal, Developer ID signing, notarization and Sparkle updates.

### Workspace recovery

Cormac saves workspace changes atomically after about half a second. It keeps up to 12 distinct checkpoints in the profile’s `backups` folder, starting at launch and at most once every five minutes during editing. It also checks for changes on normal quit. A pending checkpoint is written even when you stop editing.

When `workspace.json` is missing or contains invalid JSON, the host tries the most recent valid checkpoint. An existing damaged file is copied to `pre-restore-*.json` in the profile before replacement. Incompatible versions and invalid layouts require manual review. With no valid backup, a damaged file is left intact. A new profile starts with your chosen project.

List snapshots newest first and quit the host before restoring a filename from the list. Both commands honor `CORMAC_PROFILE`. Relaunch normally after restoring.

```sh
app=./Build/Cormac.app/Contents/MacOS/Cormac
"$app" --list-backups
"$app" --restore-backup FILENAME
```

These files contain paths, URLs, session identifiers and settings. Keep the whole profile private, including preserved originals. Checkpoints exclude terminal output, device credentials and the conversation archive. Relaunching starts fresh shells and uses the existing ACP session resume behavior. Unsaved process state cannot be recovered.

### Linux and Windows

Use stable Rust with a native C/C++ toolchain. On Linux, use an X11 or XWayland session with a working graphics driver, Fontconfig, pkg-config and a desktop portal for file dialogs. On Windows, use the MSVC Rust toolchain with the Visual Studio C++ build tools and Windows SDK. The PTY runs through ConPTY. Use a recent Windows 10 or Windows 11 installation.

From the Cormac checkout, run `cargo run --locked -- /path/to/project` on Linux or `cargo run --locked -- 'C:\Users\me\project'` in PowerShell. Omit the folder to start at home. Closing the native window quits Cormac on these two platforms. Minimize it to leave sessions running.

| Action | Linux and Windows |
| --- | --- |
| Commands, settings | Ctrl+Shift+K, Ctrl+Shift+, |
| Switch projects | Ctrl+Shift+1 through Ctrl+Shift+0 |
| New card, new agent, browser | Ctrl+Shift+N, Ctrl+Shift+J, Ctrl+Shift+T |
| Previous or next card | Ctrl+Shift+[ or Ctrl+Shift+] |
| Split rows or columns | Ctrl+Shift+D or Ctrl+Shift+Alt+D |
| Current or all-project minimap | Ctrl+Shift+. or Ctrl+Shift+M |
| Find files, search conversations | Ctrl+Shift+P, Ctrl+Shift+F |
| Copy selection, paste in a terminal | Ctrl+Shift+C, Ctrl+Shift+V |

Open **Menu** to see the rest of the bindings. **Remote Devices**, **Open Web Client**, **Copy Web Link** and **Stop Web Access** are available from the command palette. To serve the bundled web client, build it with the shell scripts below or copy the generated `Build/Web` directory to `Web` beside the executable. The static pairing site and the host assets use different packaging.

Windows and Linux render PDFs with Hayro and preview PNG, JPEG, GIF, WebP, TIFF, BMP, ICO and SVG files. Browser cards use a compatible installed Chrome, Chromium or Edge browser via private pipes. Set `CORMAC_CHROMIUM` to an absolute executable path if discovery fails. Click the address bar or use Ctrl+L, then enter an HTTP(S) URL or a search. For local HTML, run a development server. Browser panes share the [Host session](#host-sessions-and-profiles) with remote viewers. The default profile is temporary. Audio, file transfers and browser dialogs are unavailable in this mode.

To exercise these renderers on a Mac, run `cargo run --locked --features portable`. This keeps the native macOS window and substitutes the cross-platform browser and preview backends. It does not exercise Windows pipe creation or Linux window management.

## Web access

The host runs the workspace and its processes. Use a WebGPU browser to connect. Web and remote access are off by default. Choose a private loopback link for local use or [pair a device with iroh](#pair-a-device-with-iroh) for remote access.

### Build and connect

Install the WebAssembly target and the version of the wasm-bindgen CLI that matches `Cargo.lock`. The build script checks the version.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/make-app-bundle.sh dev --web
/usr/bin/open Build/Cormac.app
```

When Binaryen’s `wasm-opt` is available, the script optimizes both modules and checks a combined 16 MiB gzip budget. Use `CORMAC_WASM_OPT=1` to require optimization or `CORMAC_WASM_OPT=0` for faster local builds. The release script requires Binaryen.

The build flag `--web` refreshes and bundles the browser client. Use `release --web` for an optimized Mac app. Without the flag the script reuses any existing `Build/Web` output. Rebuild both parts after changing shared code.

1. In the native command palette, choose **Open Web Client** to start the local server and launch your default browser. **Copy Web Link** also starts the server and puts the private link on your clipboard. Open the palette with **⌘K** on macOS or **Ctrl+Shift+K** on Windows and Linux.
2. **Treat the link as a password.** Anyone who can reach the listener with this link can run commands as the host user, access files, search history and control agents. Keep it out of shared logs and screenshots. The page removes the key from the address bar and keeps it in memory for reconnects. After a reload, reopen the original link or paste it into the connection form.
3. Choose **Stop Web Access** or click **Web on · Stop** in the app footer to disconnect browsers and revoke the link. Starting again creates a fresh link. Hiding the macOS window or closing a browser tab keeps the server and workspace running. Quitting Cormac stops both.

### Pair a device with iroh

1. Choose **Remote Devices** from the command palette on the host. Choose **Enable iroh**. The app contacts the n0 discovery and relay services and shows its connection status. Leave this host awake with Cormac running.
2. On the other device, open the static client as described below. On the host, click **Pair device**. The invitation expires after three minutes and accepts one pairing request. Closing the pairing panel cancels an outstanding invitation.
3. Choose **Scan QR code** in the web client and point the camera at the host. The scanner decodes frames locally. You can also use **Copy invitation** on the host and paste it into the client. When a trusted client URL is configured, your phone’s camera can open the link directly.
4. Name the device and click **Pair**. Compare the six digits on both screens. Approve only if you initiated the connection and the codes match. **Allow once** grants access until this connection ends. Reloading, switching networks after a disconnect or closing the tab may require pairing again. **Remember** allows future connections. **Deny** cancels the invitation. **Both approval options give full access to the shell, files, agents and shared browser sessions.**
5. To return after choosing **Remember**, open the same client site in the same browser profile. Choose **Connect** beside the saved host identifier. If you quit Cormac, enable iroh again after restarting. The trust list survives a restart.

Use **Revoke** on the host to disconnect that device and remove its authorization, including while remote access is off. **Forget** in the browser deletes the local identity for that host. Use both when retiring a device. **Turn off remote** disconnects iroh without stopping a separate loopback web client. **Stop Web Access** stops both. Hiding the native window keeps the sessions running.

#### Run the client without hosting a site

The web build creates `Build/Site/` and `Build/Cormac-Web.zip`. Copy the ZIP to the viewing computer, extract it, and run a static server from the extracted directory. From a development checkout you can run the same command inside `Build/Site/`.

```sh
python3 -m http.server 8765 --bind 127.0.0.1
```

Open [the local client](http://127.0.0.1:8765/) on that computer. The static server serves only the UI. The browser connects to the host through iroh. Keep the port consistent because browser storage belongs to the origin. Do not serve the repository or profile directory.

#### Configure a phone camera link later

Deploy the **contents** of `Build/Cormac-Web.zip` at a dedicated HTTPS origin that you control. The files work at the site root or under a directory. Serve JavaScript as JavaScript and the two `.bin` files as ordinary binary files. The client decompresses the WebAssembly itself. No server API, reverse proxy, session data or secret key goes into this deployment. Update the static files together with the native application. The ZIP includes `_headers` for compatible hosts. Apply those HTTP response headers through your server configuration if your host ignores the file. Verify the headers on the deployed page. See [security and access](SECURITY.md).

In **Remote Devices → Set client URL…**, enter the HTTPS directory, for example `https://your-site.example/cormac/`, and save. Choose **Pair device** to generate a link. Select the URL with **⌘A**, delete it and save an empty value to return to in-app scanning. Keep the site free of third-party scripts. Code served by that origin can use paired credentials. Changing the URL does not revoke devices paired through a previous deployment.

For remembered devices the browser stores a private iroh identity per host in IndexedDB. Clearing site data or switching browsers requires pairing again. The host stores its identity and trusted public keys in `devices.json` in the private profile directory. Keep this file private and out of shared folders. QR invitations are short-lived and kept in memory. An invitation in a link uses the URL fragment. Treat it as sensitive until it expires.

#### Transport

The host uses iroh with n0 discovery and relays. The browser uses encrypted iroh streams over relay WebSockets. The relay and discovery infrastructure see network metadata. A native iroh peer can also use direct UDP. The public website serves static files only. Local Axum access stays bound to loopback. Avoid publishing the loopback server or forwarding a private web link to a hosted site.

### Connect through SSH instead

The local Axum server listens only on `127.0.0.1`. If you already have SSH access to the host, use **Copy Web Link**, then run a tunnel on the other computer. Replace both instances of `8765` with the port in your link and replace `user@your-mac` with your SSH destination.

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8765:127.0.0.1:8765 user@your-mac
```

Leave SSH running and open the original private link in the other computer’s browser. Keep the exact `127.0.0.1` address and port because the server checks the host and browser origin. Stop web access on the host when finished. Do not publish the HTTP listener on a network.

### Browser behavior

Workspace changes are shared. Each client controls its own focus and view. Every terminal has one live PTY. The most recent typist controls its rows and columns. Other viewers see the same grid scaled to fit their panes. Opening or resizing a spectator window leaves running programs alone. Type in the terminal to take over sizing.

After an interruption the browser reconnects and receives the current workspace and a checkpoint for each running terminal. Checkpoints include the normal and alternate screens, cursor, character styles, input modes and up to 2,000 rows of scrollback. If a checkpoint exceeds 2 MiB, Cormac restores both screens without older scrollback. Terminal graphics and custom palette overrides are outside the checkpoint format. A local selection or scroll position can reset.

Cormac leaves the shell running on the host through a disconnect. Quitting the native app still ends the processes. The browser never automatically repeats a command, prompt, approval or keystroke after a disconnect. Check the workspace before retrying.

File browsing, image previews, agent attachments and project paths refer to the host. Enter absolute host paths where a native file picker would normally appear. The web client cannot upload files to the workspace or open files in desktop apps. Use the on-screen controls if the browser reserves a shortcut.

### Phones and tablets

Use the same web client and private link or device pairing. On a touch screen, swipe left or right across the canvas or tap the arrows to switch cards. Tap the project name for the all-project minimap or the card title for the current project. Swipe vertically to scroll, including in menus. Swipe horizontally in the current-project minimap to reveal more cards.

The touch view fits one card to the viewport. Below 700 CSS pixels wide or 460 high, it shows the selected pane alone. The numbered pane button cycles through splits. Changing the viewport leaves the saved split tree and card widths intact. In a short viewport use **Menu** to access commands from the bottom bar.

Tap a terminal, agent composer or search field to open the software keyboard. The extra key row includes Escape, Tab, Ctrl C and arrows. **Done** dismisses the keyboard. Touch input inside an embedded web page belongs to that page, so use the header arrows to leave its card. A WebGPU-capable browser is required.

### Browser panes on the web

Choose **+ Card → Web browser**. Type an address, a search or a development URL such as `localhost:3000`. Use the selector beside the address bar to choose where to run the page.

| Mode | Where the page runs | When to use it |
| --- | --- | --- |
| **Embed** | A sandboxed iframe on the viewing device | Sites that permit embedding or a server running on the viewing device |
| **Host** | A shared Chromium page on the computer running Cormac | Development servers on that computer, searches and sites that block embedding |

Loopback addresses and DuckDuckGo searches default to **Host**. Other addresses default to **Embed**. Selecting a mode overrides that choice for the pane until you reload Cormac’s web client. If a site refuses to load in an iframe, click **Try Host**. The external arrow always opens a new tab on the viewing device.

**Host** requires Chrome, Chromium or Microsoft Edge installed on the host. Set `CORMAC_CHROMIUM` to an absolute executable path before launching Cormac to use another compatible installation.

### Host sessions and profiles

Each browser pane has at most one live Host session. All viewers of that session see and control the same page, including any signed-in accounts. The last visible viewer to resize sets the shared viewport. The Host streams at 2× when any visible viewer uses a Retina display. It restores the other viewer’s dimensions after a disconnect. The viewport is limited to 1920 × 1440 logical pixels, with up to 3840 × 2880 physical pixels. The host pauses streaming when no viewer is visible. The page keeps running across disconnects, project switches, switching to Embed and stopping web access. Rejoin it by choosing **Host** again. Close the pane, change its profile or quit Cormac to end the session. Up to four Host sessions can run at once, including sessions without viewers.

Use **Card actions → Host browser profile** to choose how the pane runs.

| Choice | Behavior |
| --- | --- |
| Auto | macOS uses WebKit. Windows, Linux and portable builds use temporary Host sessions. The web client offers Embed and Host. |
| Temporary | Use one Host page on every client. Its site data is discarded at session end. |
| A name such as `work` | Use one Host page on every client. Reuse its saved site data after quitting or reopening the pane. |

Use 1–32 lowercase ASCII letters, numbers, underscores or dashes. A saved name can be assigned to one pane at a time. Changing the profile restarts the page without copying cookies. Saved profiles live under `browser-profiles/profile-NAME` in the Cormac profile directory, separate from WebKit and personal browsers. Keep this directory private. To erase one, quit Cormac first and remove that profile folder. After a restart Cormac reopens the saved URL. Site policies determine whether logins persist. Live form state and page history last only for the life of the renderer.

The host streams JPEG frames and accepts pointer, scroll, keyboard and text paste events. Use **Shift+Escape** to move keyboard focus out of the stream. Audio, file transfers and browser dialogs are unsupported. Both modes accept HTTP and HTTPS. Serve local HTML from a development server to access it from the web client.

Addresses entered in the toolbar update the shared workspace. The Host toolbar tracks page navigation within the session. Cross-origin iframe navigation is private to the iframe, so Embed history and the address bar track addresses submitted through Cormac. Do not rely on an embedded address bar to verify the identity of a page.

### Development

Run `./scripts/build-web.sh` and then `cargo run --locked -- --web` to print a private link on startup. Use `--web-port 8765` in place of `--web` for a fixed port. Run only one instance per profile. The CLI uses `Build/Web` and the app uses its bundled resources. Set `CORMAC_WEB_DIR` only to a trusted directory containing the matching `cormac.js`, `cormac_bg.wasm`, `link.js`, `link_bg.wasm` and optional gzip copies.

## Work in a project

The shortcuts below use macOS notation. See [Linux and Windows](#linux-and-windows) for PC bindings.

| Action | Keys or gesture |
| --- | --- |
| Open a project, switch to a tab | ⌥⌘N, ⌘1 through ⌘0 |
| Edit a project’s name, color or position | Right-click any tab for its menu, or click the selected tab for Project Settings. Drag to reorder |
| Open recent folders | ⌘R outside Files and browser panes |
| Find project files | ⌘P |
| Insert a card after the current card, append at the end | ⌘N, ⇧⌘N |
| Open the picker with an ACP profile selected | ⇧⌘C |
| Browse the project folder | ⌥⌘F |
| Choose an image or PDF | ⌘O on Mac |
| Open a web browser | ⌘T |
| Move between cards or projects | ⌘[ and ⌘], add ⇧ for projects |
| Move a card | ⌃⌘← or ⌃⌘→ |
| Resize a card or split | Drag the right card edge or divider |
| Scroll the strip | Horizontal trackpad gesture or ⇧ and scroll |
| Maximize or restore | ⌃Space |
| Split top and bottom, split side by side | ⌘D, ⇧⌘D |
| Cycle panes | ⌥Tab, add ⇧ to reverse |
| Close pane, card or project | ⌃⌘W, ⌘W, ⇧⌘W, then confirm |
| Minimap for this project or all projects | ⌘. or ⇧⌘. |
| Toggle Quick Terminal | ⌘ and the backtick key |
| Agent Control Center, search sessions | ⇧⌘A, ⌘F |
| Command palette, shortcuts, settings | ⌘K, ⌘?, ⌘, |

Use the **Current / All** switch to change scope. In Current, you can type a pane number directly for the active card. In All, type a project number, then a card letter. For a split card, type the pane number. Click any visible pane directly or scroll to reveal additional entries. Escape dismisses the overlay. The bars identify terminals in green, agents in indigo, file browsers in teal, images in purple and web pages in blue. Yellow shows focus, cyan identifies a pending pane choice, and blue highlights agent activity that needs attention. Terminal labels use the shell’s window title when available.

Splitting any pane creates a new shell in the project folder. Closing one branch leaves the others running.

### Working in a terminal

Terminals use your normal interactive shell and configuration. Git commands work as usual. Select a pane or open Quick Terminal, then use its shortcuts or the command palette.

| Action | Mac | Linux and Windows |
| --- | --- | --- |
| Find in terminal | ⌘G | Ctrl+Shift+G |
| Previous or next match | Shift+Return or Return | Shift+Enter or Enter |
| Page through scrollback | Shift+Page Up / Down | Shift+Page Up / Down |
| Jump to top or live output | ⌘↑ / ⌘↓ or Shift+Home / End | Shift+Home / End |
| Larger or smaller text | ⌘= / ⌘− | Ctrl+Shift+= / Ctrl+Shift+− |
| Reset pane text size | ⌥⌘0 | Ctrl+Shift+Alt+0 |
| Copy or paste | ⌘C / ⌘V | Ctrl+Shift+C / Ctrl+Shift+V |

**Find in terminal** searches the screen and scrollback held by this viewer, including wrapped lines. Open it from the card’s **•••** menu or Quick Terminal’s **Find** button. A single-line selection supplies the initial query. Type up to 256 characters of literal text, toggle **Aa** for exact case and use ↑ or ↓ to cycle through results. Search highlights the current match in gold and refreshes as output arrives. A **+** after the count indicates that only the first 10,000 hits are available. Escape closes search at the viewed position. Choose **Live output** to return to the bottom. After reconnecting, available history depends on the restored checkpoint. Use ⌘F for historical agent sessions.

Drag to select text, double-click a word or triple-click a line. Hold Shift to select through a mouse-aware program. **Copy terminal output** copies the entire locally buffered text. **Terminal history** shows output from the previous clean quit. A relaunched shell starts fresh.

When a paste could submit commands, Cormac shows a scrollable preview with **Cancel** selected. Click **Paste** or use Tab and Return to confirm. Applications that enable bracketed paste usually accept multiline text directly. Text size overrides are local to the current pane and viewer. Reset the size to follow the shared setting again.

## Settings and navigation

On macOS, choose **Cormac → Settings…**, press **⌘,** or click the gear to open the Settings window. Use the toolbar to switch sections. **⌘W** closes Settings and returns to the workspace. Reopening the window restores the last selected section. The host saves changes for all connected clients.

Use **File** to open projects and create cards, **Edit** for clipboard and search commands, **View** for the minimap and Quick Terminal, and **Card** to split or move cards. **Navigate → Switch to Project** lists your open projects. **Agents** and **Remote** provide access to agent and sharing tools. **Help → Keyboard Shortcuts** shows the current bindings.

In the embedded Settings panel on other platforms and the web, Tab and Shift-Tab switch sections. Use ↑ and ↓ to select rows and Return to activate one. Use − and + to adjust numbers and 0 to reset them.

- **General** controls new terminal width, Quick Terminal height, close confirmations and Vim keys. Drag the horizontal handle above Quick Terminal to resize it. **Recent folders** remembers up to eight folders. Choosing one switches to an open project or reopens its folder. Clearing the list leaves your tabs intact.
- **Theming** (**Appearance** in the embedded panel) includes Dark, Light and four themes from Swift Cormac. Select a color to enter a six- or eight-digit hex value. Clear it to inherit the fallback. The Mac app imports and exports Cormac v1 JSON themes. Rust applies the workspace, panel, text, accent, status and terminal colors, ANSI palette and card radius. Other color and number entries survive export.
- **Terminal** adjusts the font size, cursor shape and blinking for existing and new terminals.
- **Shortcuts** records combinations with Command, Option or Control. Escape cancels. Delete restores the selected default. The command palette and shortcut overview show your current keys. Browser and system shortcuts may take precedence.
- **Coding Agents** (**Agents** in the embedded panel) controls the [active agent, registry installs and model defaults](#acp).

With **Vim keys** enabled, press Control and the semicolon key or click the footer mode button on a non-terminal pane. Press i to return to Insert. Normal mode and selections stay local to each viewer. A terminal always receives its normal keyboard input.

| Pane | Normal mode |
| --- | --- |
| Files | j/k move, h goes up, l or Return opens, v extends a selection, y copies paths, / filters, r reloads |
| Images and PDFs | h/j/k/l pan, + and − zoom, Return fits the page |
| Agent | j/k scroll, Return returns to the composer |
| Web | H/L go back and forward, r reloads, o focuses the address bar. Use the footer if an embedded page captures keys. |

Use a numeric prefix to repeat movement. In Files, images and agent transcripts, gg and G jump to the beginning and end, u and d move by pages, and H and L switch cards.

## Files, images, PDFs and web pages

Choose **File browser**, **Image or PDF preview** or **Web browser** in **+ Card**. You can also drop a folder, picture, PDF or HTML file from Finder onto the workspace. A drop uses the first item and reuses a matching pane under the pointer. The current folder, image path and last page URL are restored when you relaunch Cormac.

**Find project files** (⌘P) matches names and relative paths, ignoring case. Return opens a matching folder, previews an image or PDF, or selects another file in its containing folder. The host checks up to 100,000 directory entries and returns up to 100 matches. It skips symbolic links and directories named `.git`, `target`, `node_modules`, `.build` or `.venv`.

**Files** opens at the project root. Use the breadcrumb trail or back and forward buttons, double-click a folder, or move up with ⌘↑. Type to filter, press Escape to clear and click a column heading to sort. The eye button shows hidden files. ⌘R refreshes the listing, which is limited to 20,000 entries. Shift-click selects a range and ⌘-click toggles individual items. ⌘C copies paths and ⇧⌘R reveals items in Finder. **Terminal here** opens a shell in the displayed folder.

Double-click or press Return to open a picture or PDF beside Files. On macOS, this also works for local HTML files. The native app opens other files in their default applications. Press Space on a picture to reuse the next image pane if it’s empty or showing the same folder. Return opens a separate card for comparisons.

**PDF preview** renders one page at a time on the host. Use ← and → or the footer buttons to change pages. Each viewer has an independent page and zoom. Previews use up to 2560 pixels on the longest edge and support unprotected PDFs up to 128 MiB.

**Image preview** on macOS supports PNG, JPEG, GIF, WebP, TIFF, BMP, HEIC, HEIF, AVIF, ICO, ICNS and SVG. Raster support depends on macOS ImageIO. It displays the first frame and uses a preview up to 4096 pixels on the longest edge. File limits are 128 MiB for raster images and 8 MiB for SVG. SVG previews do not load external files.

| Image action | Keys or gesture |
| --- | --- |
| Previous or next image in this folder | ← or → |
| Fit, actual size | F or 0, 1, double-click to toggle |
| Zoom around a point | Pinch or ⌘-scroll, + and − zoom from center |
| Pan, cycle transparency backgrounds, reload | Drag, G, R |

**Web browser** uses a native WebKit view by default in the Mac app. Choose a [Host profile](#host-sessions-and-profiles) for a shared Chromium page with local automation. The web client provides [Embed and Host modes](#browser-panes-on-the-web). Press ⌘L to enter a web address, a local development address such as `localhost:3000`, or a DuckDuckGo search. Use ⌘← and ⌘→ to navigate, and ⌘R to reload or stop. The arrow button opens a web page in your default browser. A local HTML document has access to its own file. Use a local development server when it needs nearby stylesheets, scripts or images. Page history is kept while the card is open. The saved URL may contain query parameters, so treat the workspace file as private.

## ACP

New projects start with the **Active agent** in **Settings → Coding Agents** (**Agents** in the embedded panel). The initial selection is `codex-acp`. Changing it leaves existing panes intact. With no profiles, new projects start with a terminal.

Choose **Add Agent from Registry…** and select an entry to review its version, source and requirements. You can also press ⇧⌘C and choose **Browse ACP Registry** to search by name. Installation runs third-party software on the host and checks ACP initialization before making the agent active. Only install agents you trust. Removing a profile leaves downloaded files in place.

For a program you already have, choose **Add Custom Agent…** and enter its quoted executable and arguments. The initial profiles use `codex-acp`, `claude-agent-acp` and `opencode acp`. Cormac invokes the executable directly, without shell expansion or aliases. Use absolute paths for tools outside PATH, the usual Homebrew locations, `~/.cargo/bin`, `~/.local/bin` and `~/bin`. Keep credentials out of launch arguments and authenticate with the provider separately. **Check ACP connection** starts a temporary process and initializes ACP without sending a prompt.

Use **Refresh Model Choices** to ask the active agent for models and reasoning options in a temporary session. Choosing a model refreshes its reasoning options. **Configure Profile…** opens the workspace editor for the display name, mode, manual defaults and connection check. To set defaults from a working session, choose from the options advertised by that agent and select **Use current choices for new cards** in the agent controls. Press ⇧⌘A to switch between agent panes in the Agent Control Center.

Each pane owns a long-lived ACP connection. Enter submits, Shift-Enter adds a line, and the stop button cancels the current turn. Attach up to eight files of at most 5 MiB each. UTF-8 files are sent as text and images require agent image support. **Review** shows the agent’s permission options. An approval applies to its specific pending request.

Expand tool activity in the transcript or open **Tool calls and results** from the agent controls. Select a call to inspect its status, input and result. Cormac limits each input and output preview to 16 KiB. Tool data can contain private text.

Cormac stores the session ID and tries ACP load on restart. A missing session or lack of load support starts a fresh conversation with an explanation. Use **Retry** after a connection failure. When idle, you can reconnect to the saved session or confirm starting a new session in the same pane.

## Local automation

In a Cormac terminal, run `cormac-rs help`. The app adds a launcher to the environment of terminals and ACP agents. Use `"$CORMAC_CTL"` for its absolute path if your shell changes PATH or you also use Swift Cormac. `$CORMAC_PANE_ID` identifies the calling pane. From another terminal, run `./Build/Cormac.app/Contents/MacOS/Cormac --ctl help` and replace `help` with any action below.

```sh
cormac-rs state
cormac-rs new_workspace --path .
cormac-rs new_card --kind terminal --position end
cormac-rs terminal_insert_text --text 'pwd' --enter
cormac-rs terminal_read_scrollback
cormac-rs new_web_card --url https://example.com
cormac-rs browser state
cormac-rs browser navigate localhost:3000
cormac-rs profiles
cormac-rs new_agent_card --profile codex-acp
cormac-rs send_agent_prompt --text 'Summarize this project' --attach README.md
cormac-rs agent_state
cormac-rs settings_set --key terminal_font_size --value 16
```

Each command returns JSON with `ok`, `result` and `error`. Use IDs from `state` with `--workspace`, `--card` or `--pane` to avoid depending on the remembered selection. For example, `"$CORMAC_CTL" terminal_read_scrollback --pane "$CORMAC_PANE_ID"` reads the current terminal. Close actions require an explicit target and `--yes`. Use `restart_agent` to reconnect or `restart_agent --fresh --yes` for a new conversation. Managed profile keys use `@registry/<id>`.

Terminal input queues the supplied bytes and adds Return only with `--enter`. Use `browser state` for the URL, profile, Host session status and available desktop metadata.

### Browser automation

In a Cormac terminal or ACP agent environment, `cormac-browser` is shorthand for `cormac-rs browser`. Open a shared Host pane, then use the returned pane ID to target it. These examples assume a development server on port 3000 and pane 5.

```sh
cormac-browser open localhost:3000 --profile work
cormac-browser list
cormac-browser inspect --pane 5
cormac-browser input 1 "test query" --pane 5
cormac-browser click 2 --pane 5
cormac-browser scroll down --pane 5
cormac-browser find_text "Results" --pane 5
cormac-browser evaluate "document.title" --pane 5
cormac-browser screenshot ./preview.png --pane 5
cormac-browser close --pane 5 --yes
```

Omit `--profile` on open for a temporary session. Use `profile NAME`, `profile temporary` or `profile auto` to change the selected pane. Opening a pane starts navigation asynchronously. Check `inspect` (alias `snapshot`) for page readiness, text and numbered controls in the top document. Inspect again when the DOM changes. Numbers start at 1. Actions use the current DOM and can trigger real form submissions. Screenshots capture the viewport and require a new file path. Closing the browser in a split preserves its other panes.

These actions target Host pages. Embedded frames and native WebKit views remain outside the automation interface. Only the local control channel accepts scripts and screenshot requests. Any process with access to that channel can act on logged-in pages and read sensitive content. Give agents a dedicated profile and treat page content as untrusted input. Anyone with full workspace access can also run shell commands on the host.

The running native app accepts commands through a private Unix socket on macOS and Linux, or an owner-only local named pipe on Windows. In PowerShell, use `& $env:CORMAC_CTL state` inside a Cormac terminal or `.\target\debug\Cormac.exe --ctl state` outside it. Quote Windows ACP program paths with single quotes to preserve backslashes. The CLI uses `CORMAC_SOCKET` when set, otherwise it reads the socket path from the active profile. Set `CORMAC_PROFILE` to target a separate profile. These commands can operate other panes in that profile. The socket is independent of the web and iroh listeners.

## Search and saved data

⌘F searches indexed text across the current host account, including projects Cormac has never opened. Combine terms with filters such as `agent:codex project:hyperUI since:2026-01-01`. Use the arrows and Return to open a result. Scroll to read, or use ⌘C to copy the transcript. Cormac can focus or resume a recorded ACP session with its original project open and launch profile available. Imported provider logs are read-only.

The [adapted aissence readers](crates/history/NOTICE.md) and normalize-chat-sessions cover Codex, Claude Code, Gemini, Pi, OMP, OpenCode, Kimi, Amp, Antigravity, VS Code Copilot and Crush. Coverage depends on readable stores and supported formats. Project-local Crush databases are found through registered project roots and Spotlight. Discovery runs on startup and every five minutes. Some shared stores require a full reread. Missing folder metadata does not exclude a session.

The default profile is `~/Library/Application Support/Cormac Rust` on macOS, `$XDG_DATA_HOME/Cormac Rust` (normally under `~/.local/share`) on Linux and `%LOCALAPPDATA%\Cormac Rust` on Windows. It can contain sensitive local text in plaintext. Keep it private. Only one host can open a given profile.

| File | Contents |
| --- | --- |
| `devices.json` | Private iroh host identity, trusted client URL and device public keys |
| `workspace.json` | Versioned layout, settings, launch commands, selections, session IDs, paths and page URLs |
| `agents.json` and `Agents/` | Private registry launch details and managed downloads |
| `control.json` | Address of the running host’s local socket or named pipe |
| `history.json` | Last 256 KiB of plain terminal text per pane at clean quit |
| `conversations.db` | Cormac’s own ACP transcripts saved after turns |
| `sessions.db` | Rebuildable SQLite FTS5 index including imported text |

Set `CORMAC_PROFILE` to a separate directory for testing. Set `CORMAC_NO_INDEX=1` to disable discovery of external stores. Existing indexed data remains available and Cormac continues to save its own conversations.

## Architecture and verification

- `cormac-core` defines the workspace tree, edits, commands, replies, snapshots and client interface.
- `cormac-host` owns the Tokio runtime, processes, persistence and history workers. The native client uses in-process channels. Folder listings and decoded previews are returned on demand to the requesting client and excluded from workspace snapshots and the replay cache. Only the host opens PTYs and starts agents.
- `cormac-ui` runs the common hyperUI workspace with TerminalPlugin and ConversationPlugin. The toolbar uses the same grayscale artwork as Deck. Buttons, fields, switches, segmented controls, typography, icons and popup surfaces come from hyperUI’s `hui-design`. Cormac owns pane geometry, focus, overlays, scrolling and input routing. The minimap keeps its split previews and project colors. Native WebKit and browser DOM controls use the workspace palette while retaining platform text input. Files and image rendering are shared with the WASM build. The macOS browser plugin positions WebKit. The WebAssembly plugin sends the same pane rectangles and visibility changes to the DOM.
- `cormac-history` contains the provider readers, conversation archive and index.
- `cormac-link` implements the shared iroh stream framing, browser transport and QR decoder. The native host alone manages invitations, approval and revocation. A single authenticated connection carries the workspace and separate streams for Host browser panes.
- `cormac-web` runs the same hyperUI workspace through WebGPU. Both Axum WebSockets and iroh carry versioned JSON state and replies alongside binary terminal frames.

The workspace stream uses wire version 3. Rebuild and deploy both ends together. Earlier web clients navigate on every Host connection, which can reset a shared page. The saved workspace and command formats remain at version 1. Each connection begins with a full snapshot at sequence zero. The host then computes a delta from the last state sent to that client. A layout change sends the workspace tree. Changes to a running agent send the changed chat header, appended text or replacement rows, without repeating unrelated transcripts. A missing or out-of-order state update makes the client reconnect for a fresh baseline.

Each live terminal has a headless Rio parser on the host. Keep `rio-vt` in sync with hyperUI’s `librio` revision. Only the host answers terminal queries. The native and browser mirrors consume ordered output and actual resize events. When the desktop queue fills, the host keeps reading the PTY and streaming to remote viewers. The desktop receives a fresh checkpoint when capacity returns. A reconnect starts with a binary restore frame at the host grid size and output sequence. If a subscriber falls behind the host broadcast queue, the host sends fresh terminal checkpoints over the existing connection. Workspace updates and pending command replies remain on that connection.

`Service::serve_web` starts the opt-in Axum listener. It serves only the bootstrap and build artifacts. The browser sends the random key from the link fragment as its first WebSocket message. The host checks it before sending workspace data. Dropping the server closes the listener and active connections. A separate `Service::router` adapter for trusted loopback integrations uses a bearer token, rejects browser origins and accepts an optional `X-Cormac-Client` for command deduplication. Both adapters share the session handler at `/v1/ws`.

The authenticated `/v1/browser/{pane}` socket carries browser input and frames separately from workspace traffic. The host checks that the ID still belongs to a browser pane. [`crates/core/src/browser.rs`](crates/core/src/browser.rs) defines typed browser input and output. [`remote/chromium.rs`](crates/host/src/remote/chromium.rs) operates on asynchronous byte streams. The Unix and Windows launchers own process discovery, private pipes and cleanup. The host [renderer pool](crates/host/src/remote/pool.rs) owns browser lifetimes. The [viewer hub](crates/host/src/remote/hub.rs) keeps only the latest frame and page state for each viewer. The desktop Host plugin uses an in-process channel. No listener or web client is required for a native browser card.

The `panes` example uses a temporary profile. Run `cargo run --example panes -- /absolute/path/to/output` for the Files and image panes, or `cargo run --features portable --example panes -- /absolute/path/to/output --browser` to capture a loopback sample page beside an SVG.

Run `./scripts/test-visual.sh` on macOS with ImageMagick 7 and a graphical session. The fixture captures a fixed 1320 × 840 render target for the split workspace with an agent pane, all projects, a pending selection, the current project, general and terminal settings, and the command palette in dark and light appearances. Blank and duplicate captures fail. The comparison permits a 4% channel difference and up to 0.1% changed pixels for cursor blinking. Review the images and difference masks in `Build/visual/run.*` before intentionally updating the reference PNGs in `tests/visual`.

Run `cargo run --locked --release -p cormac-core --example workload` for a repeatable profile of 96 cards across eight projects. It simulates 48 agents with 100 transcript lines each, validates 500 streamed updates and reports snapshot clone, JSON round-trip and delta timings. These measurements cover the shared state and protocol code. They exclude GPU rendering, provider latency, PTYs and network time.

### Testing load and recovery

- Run `cargo run --locked --release -p cormac-ui --example render_load -- 30` in a graphical session. After a three-second warmup it feeds simulated output to 24 terminal panes and eight conversations, switches projects and measures frame intervals for 30 seconds. First-to-Last timings measure the main Bevy schedules. Frame intervals also include pacing and presentation delays. Keep the window in front when comparing runs.
- On macOS or Linux, run `CORMAC_SOAK_ROUNDS=240 cargo test --release --locked -p cormac-host --test soak -- --ignored --nocapture`. This opens 24 real shells and eight local Python ACP agents under a disposable profile. Each round reconnects over authenticated loopback, checks every terminal checkpoint, exercises all panes and drops the socket. The native terminal reader stays paused until the end. Use fewer rounds for a quick check. For a longer run monitor the test process and its children separately.
- Run `node --test tests/heartbeat.mjs` with Node 22.7+ for suspension, wake and missed-response checks. After 20 seconds without traffic, a visible web client probes a compatible host and allows 15 seconds for a response. Hidden tabs pause the timer. The client sends a fresh probe when the page becomes visible or the network returns.
- Check actual mobile recovery on a paired device by switching from Wi-Fi to cellular, locking the screen, then returning to the tab. Verify the current terminal prompt, selected pane, pending approvals and any unsent input before retrying an operation. On a Mac, repeat after sleep and wake. Loopback measurements do not include mobile network delays.

The integration suite uses Python 3 for a local ACP fixture, Git with a disposable bare remote, real PTYs and an ephemeral loopback socket. It does not need a provider account. Select packages explicitly when formatting so Cargo leaves the sibling checkout alone.

```sh
cargo fmt -p Cormac -p cormac-core -p cormac-host -p cormac-ui -p cormac-history -p cormac-web -p cormac-link -- --check
cargo test --locked --workspace
# Optional registry fetch and initialize-only check of an installed ACP executable
cargo test --locked -p cormac-host --test service live_acp_catalog -- --ignored
CORMAC_TEST_ACP=codex-acp cargo test --locked -p cormac-host --lib live_probe -- --ignored
# Optional end-to-end rendering and input test with a local Chromium installation
cargo test --locked -p cormac-host --test web host_browser -- --ignored
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --manifest-path ../hyperUI/Cargo.toml -p hui-acp
cargo test --locked --manifest-path ../hyperUI/Cargo.toml -p hyperui --features agent,terminal --lib terminal
rustup target add wasm32-unknown-unknown
cargo clippy --locked --target wasm32-unknown-unknown --profile web --target-dir target/webcheck -p cormac-link -p cormac-web -- -D warnings
./scripts/build-web.sh
```
