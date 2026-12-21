#!/usr/bin/env python3
"""Stage a local Sparkle rehearsal, or explicitly sign and notarize for distribution."""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tempfile
from urllib.parse import urlsplit
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "Build"
SDK = "Sparkle-2.11.0.tar.xz"
SHA = "34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def sdk(folder):
    archive = BUILD / SDK
    if not archive.exists():
        url = f"https://github.com/sparkle-project/Sparkle/releases/download/2.11.0/{SDK}"
        download = folder / SDK
        run("curl", "--proto", "=https", "--proto-redir", "=https", "-fsSL", url, "-o", download)
        if digest(download) != SHA:
            raise SystemExit("Sparkle download failed checksum verification")
        download.replace(archive)
    if digest(archive) != SHA:
        raise SystemExit("Cached Sparkle SDK checksum mismatch")
    run("tar", "-xf", archive, "-C", folder)


def archive(app, path):
    run("ditto", "-c", "-k", "--keepParent", app, path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--distribute", action="store_true",
                        help="Use Developer ID, submit to Apple and sign the feed with the Keychain")
    args = parser.parse_args()
    os.chdir(ROOT)
    BUILD.mkdir(exist_ok=True)
    identity = "-"
    build = "1"
    base = "https://updates.invalid/"
    if args.distribute:
        identity = os.environ.get("CORMAC_SIGN_IDENTITY", "")
        profile = os.environ.get("CORMAC_NOTARY_PROFILE", "")
        build = os.environ.get("CORMAC_BUILD_NUMBER", "")
        base = os.environ.get("CORMAC_UPDATE_URL", "")
        account = os.environ.get("CORMAC_SPARKLE_ACCOUNT", "Cormac")
        url = urlsplit(base)
        if not (identity.startswith("Developer ID Application: ") and profile
                and re.fullmatch(r"[1-9][0-9]*", build)
                and url.scheme == "https" and url.hostname and not url.username
                and not url.query and not url.fragment and base.endswith("/")):
            parser.error("Configure a Developer ID, notary profile, positive build number and HTTPS update directory")
    with tempfile.TemporaryDirectory(dir=BUILD) as tmp:
        stage = Path(tmp)
        sdk(stage)
        if args.distribute:
            public = subprocess.check_output([stage / "bin/generate_keys", "--account", account, "-p"]).strip()
            key_args = ["--account", account]
            secret = None
        else:
            # Exercise real appcast signing without accessing the user's Keychain.
            secret, public = subprocess.check_output(["swift", "-e", """
import CryptoKit
let key = Curve25519.Signing.PrivateKey()
print(key.rawRepresentation.base64EncodedString())
print(key.publicKey.rawRepresentation.base64EncodedString())
"""]).splitlines()
            key_args = ["--ed-key-file", "-"]
        run("./scripts/make-app-bundle.sh", "release", "--web",
            env=dict(os.environ, CORMAC_WASM_OPT="1"))
        app = stage / "Cormac.app"
        run("ditto", BUILD / "Cormac.app", app)
        contents = app / "Contents"
        plist = contents / "Info.plist"
        info = plistlib.loads(plist.read_bytes())
        version = info["CFBundleShortVersionString"]
        info.update(CFBundleVersion=build, LSMinimumSystemVersion="12.0",
                    SUFeedURL=base + "appcast.xml", SUPublicEDKey=public.decode("ascii"),
                    SUVerifyUpdateBeforeExtraction=True, SURequireSignedFeed=True,
                    SURequireFeedBundleIdentifier=True)
        if not args.distribute:
            info.update(SUEnableAutomaticChecks=False,
                        CFBundleIdentifier="com.terhechte.CormacRust.Rehearsal")
        plist.write_bytes(plistlib.dumps(info))
        framework = contents / "Frameworks/Sparkle.framework"
        framework.parent.mkdir(exist_ok=True)
        run("ditto", stage / "Sparkle.framework", framework)
        shutil.copy(stage / "LICENSE", contents / "Resources/Sparkle-LICENSE")
        sign = ["codesign", "--force", "--sign", identity]
        if args.distribute:
            sign.extend(["--options", "runtime", "--timestamp"])
        # Sign nested executables first, preserving the downloader's sandbox.
        root = framework / "Versions/B"
        for item in ["XPCServices/Downloader.xpc", "XPCServices/Installer.xpc",
                     "Autoupdate", "Updater.app"]:
            run(*sign, "--preserve-metadata=entitlements", root / item)
        run(*sign, framework)
        run(*sign, app)
        run("codesign", "--verify", "--deep", "--strict", app)
        if args.distribute:
            upload = stage / "notarize.zip"
            archive(app, upload)
            run("xcrun", "notarytool", "submit", upload, "--keychain-profile", profile, "--wait")
            run("xcrun", "stapler", "staple", app)
            run("xcrun", "stapler", "validate", app)
            run("spctl", "--assess", "--type", "execute", app)
        feed = stage / "feed"
        feed.mkdir()
        package = feed / f"Cormac-{version}-{build}-{platform.machine()}.zip"
        archive(app, package)
        run(stage / "bin/generate_appcast", *key_args, "--download-url-prefix", base, feed, input=secret)
        xml = ET.parse(feed / "appcast.xml")
        item = xml.find("./channel/item/enclosure")
        ns = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
        if (item is None or item.get("url") != base + package.name or not item.get(ns + "edSignature")
                or xml.findtext("./channel/" + ns + "bundleIdentifier") != info["CFBundleIdentifier"]):
            raise SystemExit("Incomplete signed Sparkle feed")
        (feed / "SHA256SUMS").write_text(f"{digest(package)}  {package.name}\n")
        dest = BUILD / ("Releases" if args.distribute else "Rehearsals")
        dest.mkdir(exist_ok=True)
        result = Path(tempfile.mkdtemp(prefix=package.stem + "-", dir=dest))
        feed.rename(result / "feed")
        app.rename(result / "Cormac.app")
        print(result)


if __name__ == "__main__":
    main()
