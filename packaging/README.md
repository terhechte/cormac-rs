# Mac releases

The root Cargo package supplies the version. The [Icon Composer bundle](new-icon.icon) is copied intact from Swift Cormac’s `App/new-icon.icon`. Xcode’s `actool` compiles the layered catalog and fallback icon, and the build merges its metadata into Info.plist. The web favicon is the 128 px PNG extracted from that fallback with `iconutil`.

## Sign a local build

Use full Xcode with Icon Composer support and a Developer ID Application certificate with its private key in the login Keychain. From the repository root, run the following commands.

```sh
./scripts/make-app-bundle.sh release --web
./sign.sh --check
./sign.sh
```

The check validates the bundle and selects a unique identity. Signing applies the hardened runtime and verifies the signature and team. It runs locally without timestamping or uploading. Building again replaces the signed bundle. Pass an optional path such as `./sign.sh /path/to/Cormac.app` to sign a different local build.

The default team is `76VT9VZ6GK`. Override with `DEVELOPMENT_TEAM` or specify the full certificate name with `CODESIGN_IDENTITY`. If both are set, they must agree. Set `NOTARIZE=true` when running `./sign.sh` to timestamp the signature, submit the app to Apple, wait for the result, staple and validate the ticket, and run Gatekeeper. The Keychain profile defaults to `my-signer` and accepts `NOTARY_KEYCHAIN_PROFILE`. The Cormac-specific identity and profile variables below take precedence. No updater, system extension or provisioning profile is required for this app.

Use the release script below for Sparkle builds. Re-signing a packaged update separately would invalidate its archive signature.

## Rehearse locally

Use a Mac with Xcode 26 or newer, Python 3, Binaryen (tested with 133), and the native and WebAssembly prerequisites in the [main README](../README.md). Run from the repository root.

```sh
./scripts/release-mac.py
```

This downloads the [Sparkle 2.11.0 SDK](https://github.com/sparkle-project/Sparkle/releases/tag/2.11.0) if needed and checks its SHA-256 before extraction. It optimizes both web modules, generates the icon, builds the native app, signs the nested helpers and app ad hoc, verifies the bundle, archives it and generates a signed appcast. The rehearsal uses a disposable in-memory key, an isolated bundle ID, disabled automatic checks and a nonresolving feed address. For a test launch, point `CORMAC_PROFILE` at a temporary directory to keep the workspace isolated too.

The last line gives the directory in `Build/Rehearsals`. The script checks appcast metadata, uses Sparkle to verify both the feed and archive signatures, and includes the matching web client ZIP. Run `shasum -c SHA256SUMS` inside that directory to check all three files. The ordinary `Build/Cormac.app` remains a local build without Sparkle. Rehearsal archives are for local testing only. Their keys change on every run. The web-only `Build/Cormac-Web.zip` deploys independently of the Mac update feed.

## Distribute

1. Set up a Developer ID Application identity and a [notarytool Keychain profile](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow) on the signing Mac.
2. Generate a dedicated persistent Sparkle key once with the verified SDK’s `bin/generate_keys --account Cormac`. Back it up securely. The distribution command reads its public key and lets Sparkle sign through the Keychain. Keep the same account and key across updates.
3. Set the following environment variables. Choose a separate HTTPS directory per CPU architecture. This script builds for the current Mac and publishes one version per feed. Use a strictly increasing positive build number.
4. Run `./scripts/release-mac.py --preflight` to check the identity, release settings, Apple tools and existing Sparkle public key. It does not submit a build, authenticate to Apple or check a live update server.
5. Run the distribution command only when ready to submit the app to Apple. It enables hardened runtime and timestamped signing, waits for notarization, staples the ticket and checks Gatekeeper before archiving the stapled app.

```sh
export CORMAC_SIGN_IDENTITY='Developer ID Application: NAME (TEAMID)'
export CORMAC_NOTARY_PROFILE='Cormac-notary'
export CORMAC_BUILD_NUMBER=2
export CORMAC_UPDATE_URL='https://updates.example.org/cormac/arm64/'
export CORMAC_SPARKLE_ACCOUNT='Cormac'
./scripts/release-mac.py --distribute
```

Inspect the output in `Build/Releases`. Verify `shasum -c SHA256SUMS` inside the generated `feed` directory. Upload the ZIP to the configured HTTPS directory first, then the unchanged `appcast.xml`. Publication is manual. Retain prior ZIPs while clients might still reference them.

Distribution builds add **Cormac → Check for Updates…** and use [Sparkle’s automatic update preferences](https://sparkle-project.org/documentation/customization/). Users can opt into background checks and automatic downloads. The app requires signed feeds bound to its bundle identifier and verifies updates before extraction. Check an upgrade from the previous signed build on a test Mac before rolling out broadly. Linux and Windows use the existing Cargo build instructions. The Mac signing and update flow applies only to macOS.
