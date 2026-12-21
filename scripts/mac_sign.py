"""Developer ID signing shared by local app builds and Sparkle releases."""
import argparse
import os
from pathlib import Path
import plistlib
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
APP_ID = "com.terhechte.CormacRust"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def signing_identity():
    name = os.getenv("CORMAC_SIGN_IDENTITY") or os.getenv("CODESIGN_IDENTITY")
    team = os.getenv("DEVELOPMENT_TEAM")
    if not name and not team:
        team = "76VT9VZ6GK"
    available = subprocess.check_output(["security", "find-identity", "-v", "-p", "codesigning"], text=True)
    matches = {
        (fingerprint, owner)
        for fingerprint, label, owner in re.findall(
            r'([A-Fa-f0-9]{40}) "(Developer ID Application: [^"]+ \(([A-Z0-9]{10})\))"', available)
        if (not name or name == label) and (not team or team == owner)
    }
    if len(matches) != 1:
        raise SystemExit("Expected one matching Developer ID Application certificate. Check CODESIGN_IDENTITY and DEVELOPMENT_TEAM.")
    return matches.pop()


def notary_profile():
    return os.getenv("CORMAC_NOTARY_PROFILE") or os.getenv("NOTARY_KEYCHAIN_PROFILE") or "my-signer"


def archive(app, path):
    run("ditto", "-c", "-k", "--keepParent", app, path)


def verify(app):
    run("codesign", "--verify", "--deep", "--strict", app)


def sign(app, identity, team=None, timestamp=False):
    options = ["codesign", "--force", "--sign", identity]
    if identity != "-":
        options.extend(["--options", "runtime", "--timestamp" if timestamp else "--timestamp=none"])
    framework = app / "Contents/Frameworks/Sparkle.framework"
    if framework.exists():
        root = framework / "Versions/B"
        for item in ["XPCServices/Downloader.xpc", "XPCServices/Installer.xpc",
                     "Autoupdate", "Updater.app"]:
            run(*options, "--preserve-metadata=entitlements", root / item)
        run(*options, framework)
    run(*options, app)
    verify(app)
    if team:
        details = run("codesign", "-dv", "--verbose=4", app, capture_output=True, text=True).stderr
        if f"TeamIdentifier={team}" not in details.splitlines() or "(runtime)" not in details:
            raise SystemExit("Unexpected signing team or missing hardened runtime")


def notarize(app, profile):
    with tempfile.TemporaryDirectory() as tmp:
        upload = Path(tmp) / "notarize.zip"
        archive(app, upload)
        run("xcrun", "notarytool", "submit", upload, "--keychain-profile", profile, "--wait")
    run("xcrun", "stapler", "staple", app)
    run("xcrun", "stapler", "validate", app)
    run("spctl", "--assess", "--type", "execute", "--verbose=4", app)
    verify(app)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, nargs="?", default=ROOT / "Build/Cormac.app")
    parser.add_argument("--check", action="store_true", help="Check bundle and identity without signing or uploading")
    args = parser.parse_args()
    app = args.app.resolve()
    plist = app / "Contents/Info.plist"
    if not plist.is_file() or not (app / "Contents/MacOS/Cormac").is_file():
        parser.error("Build Cormac.app with ./scripts/make-app-bundle.sh first")
    info = plistlib.loads(plist.read_bytes())
    if info.get("CFBundleIdentifier") != APP_ID or info.get("CFBundleExecutable") != "Cormac":
        parser.error("Expected a Cormac application bundle")
    if "SUFeedURL" in info or (app / "Contents/Frameworks/Sparkle.framework").exists():
        parser.error("Use release-mac.py for Sparkle builds to keep the update signature valid")
    upload = os.getenv("NOTARIZE", "false").lower()
    if upload not in ("true", "false"):
        parser.error("NOTARIZE must be true or false")
    identity, team = signing_identity()
    print(f"Developer ID available for team {team}", flush=True)
    if args.check:
        return
    sign(app, identity, team, timestamp=upload == "true")
    if upload == "true":
        notarize(app, notary_profile())
    print(f"Signed and verified {app}")


if __name__ == "__main__":
    main()
