"""Test the native bridge without contacting a system keyring."""

import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys
from types import SimpleNamespace
import unittest

SOURCE = Path(__file__).resolve().parents[1] / "ai" / "sidebar" / "keyring.py"
spec = importlib.util.spec_from_file_location("marder_keyring", SOURCE)
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)
ADDRESS = "https://example.org/v1/chat/completions"


class BridgeTests(unittest.TestCase):
    def test_native_framing_rejects_invalid_operation(self):
        body = json.dumps({"operation": "invalid", "endpoint": ADDRESS}).encode()
        result = subprocess.run([sys.executable, str(SOURCE)],
                                input=struct.pack("=I", len(body)) + body,
                                capture_output=True, timeout=10, check=True)
        size = struct.unpack("=I", result.stdout[:4])[0]
        self.assertEqual(len(result.stdout[4:]), size)
        self.assertEqual(json.loads(result.stdout[4:]), {"ok": False})

    def test_store_uses_stdin(self):
        def run(command, **options):
            self.assertEqual(command[:2], [bridge.SECRET_TOOL, "store"])
            self.assertNotIn("fixture-key", command)
            self.assertEqual(options["input"], "fixture-key\n")
            return SimpleNamespace(returncode=0)

        self.assertTrue(bridge.handle({
            "operation": "store", "endpoint": ADDRESS, "secret": "fixture-key",
        }, run)["ok"])

    def test_lookup_and_delete(self):
        def lookup(command, **options):
            self.assertEqual(command[:2], [bridge.SECRET_TOOL, "lookup"])
            return SimpleNamespace(returncode=0, stdout="fixture-key\n")

        self.assertEqual(bridge.handle({"operation": "lookup", "endpoint": ADDRESS}, lookup),
                         {"ok": True, "secret": "fixture-key"})
        self.assertTrue(bridge.handle({"operation": "delete", "endpoint": ADDRESS},
                                      lambda *args, **kwargs: SimpleNamespace(returncode=0))["ok"])

    def test_rejects_unsafe_input(self):
        for address in ("http://example.org/chat/completions",
                        "https://user@example.org/chat/completions",
                        "https://example.org/chat/completions?key=bad",
                        "https://example.org/\nchat/completions"):
            with self.assertRaises(ValueError):
                bridge.endpoint(address)
        with self.assertRaises(ValueError):
            bridge.secret("bad\nkey")


if __name__ == "__main__":
    unittest.main()
