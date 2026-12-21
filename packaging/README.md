# Mac releases

The root Cargo package supplies the version. The app icon source is Swift Cormac’s `AppIcon.appiconset/icon-cormac.png`. The web client uses its 128 px variant.

## Rehearse locally

Use a Mac with Xcode command line tools, Python 3, Binaryen (tested with 133), and the native and WebAssembly prerequisites in the [main README](../README.md). Run from the repository root.

```sh
./scripts/release-mac.py
```

This downloads the [Sparkle 2.11.0 SDK](https://github.com/sparkle-project/Sparkle/releases/tag/2.11.0) if needed and checks its SHA-256 before extraction. It optimizes both web modules, generates the icon, builds the native app, signs the nested helpers and app ad hoc, verifies the bundle, archives it and generates a signed appcast. The rehearsal uses a disposable in-memory key, an isolated bundle ID, disabled automatic checks and a nonresolving feed address. For a test launch, point `CORMAC_PROFILE` at a temporary directory to keep the workspace isolated too.

The last line gives the directory in `Build/Rehearsals`. The ordinary `Build/Cormac.app` remains a local build without Sparkle. Rehearsal archives are for local testing only. Their keys change on every run. The web-only `Build/Cormac-Web.zip` deploys independently of the Mac update feed.

## Distribute

1. Set up a Developer ID Application identity and a [notarytool Keychain profile](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow) on the signing Mac.
2. Generate a dedicated persistent Sparkle key once with the verified SDK’s `bin/generate_keys --account Cormac`. Back it up securely. The distribution command reads its public key and lets Sparkle sign through the Keychain. Keep the same account and key across updates.
3. Set the following environment variables. Choose a separate HTTPS directory per CPU architecture. This script builds for the current Mac and publishes one version per feed. Use a strictly increasing positive build number.
4. Run the distribution command only when ready to submit the app to Apple. It enables hardened runtime and timestamped signing, waits for notarization, staples the ticket and checks Gatekeeper before archiving the stapled app.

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
