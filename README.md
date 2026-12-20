# Cormac for macOS

Cormac keeps terminal and ACP agent cards side by side in a horizontal workspace. Each project has a folder, a tab, a selected pane and an optional Quick Terminal. The Mac owns the processes. Closing the window hides the app and leaves work running. Click Cormac in the Dock to return. Use **⌘Q** to save and shut down.

## Run

Keep the two Rust checkouts adjacent as `Rust/Cormac` and `Rust/hyperUI`. Use the matching hyperUI changes in `crates/hui-acp` and `src/terminal`. The workspace uses the Bevy 0.20.1 patches in hyperUI’s `third_party`. Swift Cormac and its profile are independent.

With the macOS command line tools and a current stable Rust toolchain installed, run these from this directory.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
./scripts/make-app-bundle.sh
/usr/bin/open Build/Cormac.app
```

The script builds an ad-hoc signed development app. Pass `release` for an optimized build. You can also use `cargo run --locked -- /path/to/project`. The optional folder seeds a new profile and defaults to your home directory. Subsequent launches restore the saved workspace. Use the **+** beside the project tabs to open another folder.

## Work in a project

| Action | Keys or gesture |
| --- | --- |
| Open a project, switch to a tab | ⌥⌘N, ⌘1 through ⌘0 |
| Edit a project’s name, color or position | Click the selected tab |
| Insert a card after the current card, append at the end | ⌘N, ⇧⌘N |
| Open the picker with an ACP profile selected | ⇧⌘C |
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

Use the **Current / All** switch to change scope. In Current, you can type a pane number directly for the active card. In All, type a project number, then a card letter. For a split card, type the pane number. Click any visible pane directly or scroll to reveal additional entries. Escape dismisses the overlay. Green bars mark terminals and indigo bars mark agents. Yellow shows focus, cyan identifies a pending pane choice, and blue highlights agent activity that needs attention. Terminal labels use the shell’s window title when available.

Splitting any pane creates a new shell in the project folder. Closing one branch leaves the others running.

Terminals use your normal interactive shell and configuration. Git commands work as usual. Drag to select and use ⌘C or ⌘V. Hold Shift to select through a mouse-aware program. Use **Terminal history** in the palette to view output from the previous clean quit. A relaunched shell starts fresh.

## ACP

Install and authenticate an ACP-compatible program separately. New profiles start with launch commands for `codex-acp`, `claude-agent-acp` and `opencode acp`. Settings lets you add a quoted executable and arguments or remove a profile. Use absolute paths for tools outside PATH, the usual Homebrew locations, `~/.cargo/bin`, `~/.local/bin` and `~/bin`. Cormac invokes the executable directly. Shell substitutions and aliases are unavailable. Keep credentials out of launch arguments.

Each agent pane owns a long-lived ACP connection. Enter submits, Shift-Enter adds a line, and the stop button cancels the current turn. **Agent** lists advertised models and modes and lets you remove attachments. Attach up to eight files of at most 5 MiB each. UTF-8 files are sent as text and supported images require agent image capability. **Review** shows the agent’s permission options. An approval applies to its specific pending request.

Cormac stores the returned session ID and tries ACP load on restart. A missing session or lack of load support starts a fresh conversation with an explanation. A failed connection exposes **Retry**. Only use agents you trust to operate in the project.

## Search and saved data

⌘F searches indexed text across the current Mac account, including projects Cormac has never opened. Combine terms with filters such as `agent:codex project:hyperUI since:2026-01-01`. Use the arrows and Return to open a result. Scroll to read, or use ⌘C to copy the transcript. Cormac can focus or resume a recorded ACP session with its original project open and launch profile available. Imported provider logs are read-only.

The [adapted aissence readers](crates/history/NOTICE.md) and normalize-chat-sessions cover Codex, Claude Code, Gemini, Pi, OMP, OpenCode, Kimi, Amp, Antigravity, VS Code Copilot and Crush. Coverage depends on readable stores and supported formats. Project-local Crush databases are found through registered project roots and Spotlight. Discovery runs on startup and every five minutes. Some shared stores require a full reread. Missing folder metadata does not exclude a session.

The profile defaults to `~/Library/Application Support/Cormac Rust`. It can contain sensitive local text in plaintext. Keep it private. Only one host can open a given profile.

| File | Contents |
| --- | --- |
| `workspace.json` | Versioned layout, settings, launch commands, selections and session IDs |
| `history.json` | Last 256 KiB of plain terminal text per pane at clean quit |
| `conversations.db` | Cormac’s own ACP transcripts saved after turns |
| `sessions.db` | Rebuildable SQLite FTS5 index including imported text |

Set `CORMAC_PROFILE` to a separate directory for testing. Set `CORMAC_NO_INDEX=1` to disable discovery of external stores. Existing indexed data remains available and Cormac continues to save its own conversations.

## Architecture and verification

- `cormac-core` defines the workspace tree, edits, commands, replies, snapshots and client interface.
- `cormac-host` owns the Tokio runtime, processes, persistence and history workers. The Mac client uses in-process channels. Only the host opens PTYs and starts agents.
- `cormac-ui` runs the common hyperUI workspace with TerminalPlugin and ConversationPlugin. Each client owns its focus, overlays and scrolling.
- `cormac-history` contains the provider readers, conversation archive and index.
- `cormac-web` links the same workspace to a read-only fixture with a terminal bridge and an agent transcript.

The native app opens no listening port. The Axum adapter at `Service::router` is for trusted loopback tests. It checks a bearer token and rejects browser origins. The test peer uses `/v1/ws`, versioned JSON commands and snapshots, and binary terminal frames. Optional `X-Cormac-Client` identifies a retrying peer. The host retains the last 256 control outcomes across peers. A lagging terminal subscriber disconnects. Reconnecting fetches the latest workspace snapshot. Terminal byte replay, a live browser client, asset serving, remote authentication and encrypted connectivity are future work. Do not expose this test router to a network.

The integration suite uses Python 3 for a local ACP fixture, Git with a disposable bare remote, real PTYs and an ephemeral loopback socket. It does not need a provider account. Select packages explicitly when formatting so Cargo leaves the sibling checkout alone.

```sh
cargo fmt -p Cormac -p cormac-core -p cormac-host -p cormac-ui -p cormac-history -p cormac-web -- --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --manifest-path ../hyperUI/Cargo.toml -p hui-acp
cargo test --locked --manifest-path ../hyperUI/Cargo.toml -p hyperui --features agent,terminal --lib terminal
rustup target add wasm32-unknown-unknown
cargo build --locked -p cormac-web --target wasm32-unknown-unknown
```
