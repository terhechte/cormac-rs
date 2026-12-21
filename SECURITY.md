# Access and distribution

## What approval grants

Treat any approved device or loopback link like an unlocked terminal under your account. It can read workspace data and history, operate agents, run commands, access files and interact with logged-in Host pages. Neither approval option restricts the available commands. Processes started or files copied during a session can outlive it.

* **Allow once** grants one workspace stream and its Host browser streams on the same live iroh connection. The host forgets the grant when the workspace connection ends. The client skips saving a new device identity. A reconnect requires a new invitation.
* **Remember** saves the device public key on the host. Anyone with its browser identity can reconnect while iroh is enabled. Choose **Revoke** on the host before retiring a device. **Forget** clears the browser copy only.
* The host issues a single-use invitation for three minutes. Compare the six digits on both devices. A name is supplied by the requester and might be misleading.
* **Stop Web Access** closes both listeners. Merely hiding the app leaves the host alive. Stopping remote access leaves workspace sessions and browser processes running. If saving revocation fails, retry it offline before enabling remote access again.

The loopback link uses a random capability in the URL fragment. Keep it out of screenshots, logs and shared clipboards. The host checks Host, Origin and the initial WebSocket credential. Do not expose this port through a proxy. Use device pairing for connections from another machine.

## Local data

Keep the entire Cormac profile on private storage. `devices.json` contains the host secret in plaintext. Remembered browser credentials live in IndexedDB for the client origin. Neither is protected against someone who controls the same account, browser profile or site. Workspace checkpoints exclude device credentials. Protect full-profile backups separately.

On Unix, the host checks ownership and rejects group or world writable profile roots for pairing and saved Chromium profiles. It rejects symlinked identity files, group or world accessible identity files and shared or linked Chromium profile subdirectories. If restoring a backup, inspect the paths and ownership first. Use mode 0700 on private directories and 0600 on `devices.json`. On Windows use a private user directory with restricted ACLs.

Local control runs under your account. Agents and scripts running as that user can access it, including browser automation. Treat instructions from websites and untrusted repositories as untrusted input.

## Browser boundaries

Host panes use Chromium with a private debugging pipe, separate data directories and downloads disabled before navigation. Cormac removes its own environment variables from the Chromium launch. Temporary profiles are cleaned up on normal shutdown. Named profiles preserve browsing data. Use a separate profile for agent work. The Chromium process still runs as your OS user and can reach services available on the host.

Embed loads a sandboxed frame on the viewing device and may access services and site sessions available there. The native WebKit view has separate state. Treat any origin serving the Cormac client as trusted code. Use a dedicated HTTPS origin without other apps, untrusted uploads or third-party scripts. Apply `Build/Site/_headers` as HTTP response headers and verify them on the live site. In particular, [frame-ancestors](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/frame-ancestors) requires an HTTP header. A simple local file server is for development.

## Before publishing

Follow the [Mac release procedure](packaging/README.md). Keep production keys out of the repository. Verify the signed app, feed and archive, test an upgrade from the previous production build, and check pairing and revocation from the deployed site. Rehearsals use disposable signing keys and cannot be distributed as production updates.
