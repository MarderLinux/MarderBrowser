"""Check Bau native messaging without launching a browser."""

import argparse
import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "settings"))
spec = importlib.util.spec_from_file_location("bau_host", ROOT / "settings" / "bau-host.py")
host = importlib.util.module_from_spec(spec)
spec.loader.exec_module(host)
WORK = None


class HostTests(unittest.TestCase):
    def test_only_installed_browser_can_be_launched(self):
        with TemporaryDirectory(dir=WORK) as temporary:
            root = Path(temporary).resolve()
            binary = root / "browser"
            for path in (binary, root / "bau.py", root / "bau.js"):
                path.write_text("", encoding="utf-8")
            config = root / "bau-browser.json"
            config.write_text(json.dumps({"browser": str(binary)}), encoding="utf-8")
            spawn = Mock()
            with patch.object(host, "runtime_directory"), patch.object(host.os, "access", return_value=True):
                host.open_session(root, spawn)
                self.assertEqual(spawn.call_args.args[0][-2:], [str(root / "bau.py"), str(binary)])
                self.assertTrue(spawn.call_args.kwargs["start_new_session"])
                config.write_text(json.dumps({"browser": str(ROOT / "README.md")}), encoding="utf-8")
                with self.assertRaises(ValueError):
                    host.open_session(root, spawn)
                self.assertEqual(spawn.call_count, 1)

    def test_invalid_messages_do_not_launch(self):
        with patch.object(host, "open_session") as launch:
            for data in (b"{}", b"invalid", b'{"action":"open","path":"other"}'):
                self.assertEqual(host.respond(data), {"ok": False})
            launch.assert_not_called()
        body = b'{"action":"invalid"}'
        result = subprocess.run([sys.executable, "-B", str(ROOT / "settings" / "bau-host.py")],
                                input=struct.pack("=I", len(body)) + body,
                                capture_output=True, timeout=10, check=True)
        size = struct.unpack("=I", result.stdout[:4])[0]
        self.assertEqual(len(result.stdout[4:]), size)
        self.assertEqual(json.loads(result.stdout[4:]), {"ok": False})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    WORK = args.work.resolve(strict=True)
    unittest.main(argv=[sys.argv[0]])
