#!/usr/bin/python3
"""Launch the installed Linux Bau session from a native messaging action."""

import json
import os
from pathlib import Path
import struct
import subprocess
import sys

sys.dont_write_bytecode = True
from bau import runtime_directory

ROOT = Path(__file__).resolve().parent
LIMIT = 4096


def open_session(root=ROOT, spawn=subprocess.Popen):
    runtime_directory()
    root = root.resolve(strict=True)
    config = json.loads((root / "bau-browser.json").read_text(encoding="utf-8"))
    binary = Path(config["browser"])
    if not binary.is_absolute():
        raise ValueError("Expected an absolute browser path.")
    binary = binary.resolve(strict=True)
    launcher = (root / "bau.py").resolve(strict=True)
    preferences = (root / "bau.js").resolve(strict=True)
    if (binary.parent != root or launcher.parent != root or preferences.parent != root
            or not binary.is_file() or not os.access(binary, os.X_OK)):
        raise ValueError("Expected the installed browser and launcher.")
    spawn([sys.executable, "-B", str(launcher), str(binary)], cwd=root,
          stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
          start_new_session=True, close_fds=True)


def respond(data):
    try:
        message = json.loads(data)
        if message != {"action": "open"}:
            return {"ok": False}
        open_session()
        return {"ok": True}
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
        return {"ok": False}


def main():
    source, target = sys.stdin.buffer, sys.stdout.buffer
    header = source.read(4)
    if len(header) != 4:
        return
    size = struct.unpack("=I", header)[0]
    if size > LIMIT:
        return
    data = source.read(size)
    if len(data) != size:
        return
    response = json.dumps(respond(data)).encode()
    target.write(struct.pack("=I", len(response)) + response)
    target.flush()


if __name__ == "__main__":
    main()
