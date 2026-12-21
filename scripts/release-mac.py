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
import sys
import tempfile
from urllib.parse import urlsplit
import xml.etree.ElementTree as ET

sys.dont_write_bytecode = True
from mac_sign import ROOT, archive, notarize, notary_profile, run, sign, signing_identity

BUILD = ROOT / "Build"
SDK = "Sparkle-2.11.0.tar.xz"
SHA = "34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e"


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


def update_url(base):
    try:
        url = urlsplit(base)
        _ = url.port
        return (url.scheme == "https" and bool(url.hostname) and url.username is None
                and url.password is None and not any(c in base for c in "?#" + chr(92))
                and all(32 < ord(c) < 127 for c in base) and base.endswith("/"))
    except ValueError:
        return False


def verify_feed(feed, package, info, base, signer, key_args, secret):
    path = feed / "appcast.xml"
    xml = ET.parse(path)
    ns = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
    items = xml.findall("./channel/item")
    expected = {"version": info["CFBundleVersion"],
                "shortVersionString": info["CFBundleShortVersionString"],
                "minimumSystemVersion": info["LSMinimumSystemVersion"]}
    if (len(items) != 1 or len(items[0].findall("enclosure")) != 1
            or xml.findtext("./channel/" + ns + "bundleIdentifier") != info["CFBundleIdentifier"]
            or any(items[0].findtext(ns + k) != v for k, v in expected.items())):
        raise SystemExit("Sparkle feed does not match the application")
    item = items[0].find("enclosure")
    signature = item.get(ns + "edSignature")
    if (item.get("url") != base + package.name or not signature
            or item.get("length") != str(package.stat().st_size)):
        raise SystemExit("Sparkle enclosure does not match the archive")
    run(signer, "--verify", *key_args, path, input=secret)
    run(signer, "--verify", *key_args, package, signature, input=secret)
    (feed / "SHA256SUMS").write_text(
        "".join(f"{digest(file)}  {file.name}\n" for file in (package, path)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--preflight", action="store_true",
                      help="Check production settings, signing identity and Sparkle key without uploading")
    mode.add_argument("--distribute", action="store_true",
                      help="Use Developer ID, submit to Apple and sign the feed with the Keychain")
    args = parser.parse_args()
    os.chdir(ROOT)
    BUILD.mkdir(exist_ok=True)
    identity = "-"
    build = "1"
    base = "https://updates.invalid/"
    team = None
    if args.distribute or args.preflight:
        identity, team = signing_identity()
        profile = notary_profile()
        build = os.environ.get("CORMAC_BUILD_NUMBER", "")
        base = os.environ.get("CORMAC_UPDATE_URL", "")
        account = os.environ.get("CORMAC_SPARKLE_ACCOUNT", "Cormac")
        errors = []
        if not re.fullmatch(r"[1-9][0-9]*", build):
            errors.append("set CORMAC_BUILD_NUMBER to a positive integer")
        if not update_url(base):
            errors.append("set CORMAC_UPDATE_URL to a credential-free HTTPS directory ending in /")
        if not account.strip():
            errors.append("set a nonempty CORMAC_SPARKLE_ACCOUNT")
        if errors:
            parser.error(", ".join(errors))
        for tool in ("notarytool", "stapler"):
            run("xcrun", "--find", tool)
    with tempfile.TemporaryDirectory(dir=BUILD) as tmp:
        stage = Path(tmp)
        sdk(stage)
        if args.distribute or args.preflight:
            public = subprocess.check_output([stage / "bin/generate_keys", "--account", account, "-p"]).strip()
            if not public:
                parser.error("No Sparkle signing key available")
            if args.preflight:
                print("Local release prerequisites passed. Apple credentials and hosting still need live verification.")
                return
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
        sign(app, identity, team, timestamp=args.distribute)
        if args.distribute:
            notarize(app, profile)
        feed = stage / "feed"
        feed.mkdir()
        package = feed / f"Cormac-{version}-{build}-{platform.machine()}.zip"
        archive(app, package)
        run(stage / "bin/generate_appcast", *key_args, "--download-url-prefix", base, feed, input=secret)
        verify_feed(feed, package, info, base, stage / "bin/sign_update", key_args, secret)
        dest = BUILD / ("Releases" if args.distribute else "Rehearsals")
        dest.mkdir(exist_ok=True)
        result = Path(tempfile.mkdtemp(prefix=package.stem + "-", dir=dest))
        feed.rename(result / "feed")
        app.rename(result / "Cormac.app")
        web = result / "Cormac-Web.zip"
        shutil.copyfile(BUILD / web.name, web)
        (result / "SHA256SUMS").write_text(
            "".join(f"{digest(file)}  {file.relative_to(result)}\n" for file in
                    (web, result / "feed" / package.name, result / "feed/appcast.xml")))
        print(result)


if __name__ == "__main__":
    main()
