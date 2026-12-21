"""Offline release checks. No Keychain operations or uploads."""
import os
from pathlib import Path
import runpy
import sys
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
release = runpy.run_path(str(SCRIPTS / "release-mac.py"))
import mac_sign


class ReleaseTests(unittest.TestCase):
    def test_update_url(self):
        check = release["update_url"]
        self.assertTrue(check("https://updates.example.org:443/cormac/arm64/"))
        for base in ["http://localhost/", "https://example.org", "https://name@example.org/",
                     "https://:password@example.org/", "https://example.org/?q=/",
                     "https://example.org/#/", "https://example.org:bad/", "https://[bad/",
                     "https://example.org/\n/", "https://example.org/a b/"]:
            with self.subTest(base=base):
                self.assertFalse(check(base))

    @patch.dict(os.environ, {"DEVELOPMENT_TEAM": "1234567890"}, clear=True)
    @patch("mac_sign.subprocess.check_output")
    def test_identity_matches_exact_team_and_name(self, lookup):
        label = "Developer ID Application: Example (1234567890)"
        lookup.return_value = f'  1) {"A"*40} "{label}"\n  2) {"B"*40} "Apple Development: Example (1234567890)"'
        self.assertEqual(mac_sign.signing_identity(), ("A"*40, "1234567890"))
        lookup.return_value += f'\n  3) {"C"*40} "Developer ID Application: Another (1234567890)"'
        with self.assertRaises(SystemExit):
            mac_sign.signing_identity()
        os.environ["CODESIGN_IDENTITY"] = label
        self.assertEqual(mac_sign.signing_identity(), ("A"*40, "1234567890"))
        os.environ["DEVELOPMENT_TEAM"] = "AAAAAAAAAA"
        with self.assertRaises(SystemExit):
            mac_sign.signing_identity()

    @patch("mac_sign.run")
    def test_local_signing_is_offline_and_hardened(self, run):
        run.return_value.stderr = "TeamIdentifier=1234567890\nCodeDirectory flags=0x10000(runtime)"
        mac_sign.sign(Path("Sample.app"), "example", "1234567890")
        commands = [call.args for call in run.call_args_list]
        self.assertIn("--timestamp=none", commands[0])
        self.assertIn("runtime", commands[0])
        self.assertIn("--strict", commands[1])
        self.assertTrue(all(cmd[0] == "codesign" for cmd in commands))


if __name__ == "__main__":
    unittest.main()
