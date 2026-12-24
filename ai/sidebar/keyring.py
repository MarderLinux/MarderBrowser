#!/usr/bin/python3
"""Native messaging bridge to the Linux Secret Service command-line client."""

import json
import struct
import subprocess
import sys
from urllib.parse import urlsplit

LIMIT = 65536
SECRET_TOOL = "/usr/bin/secret-tool"


def endpoint(value):
    if (not isinstance(value, str) or len(value) > 2000
            or any(ord(char) < 33 or ord(char) > 126 for char in value) or "\\" in value):
        raise ValueError()
    url = urlsplit(value)
    if (not url.hostname or url.username or url.password or url.query or url.fragment
            or not url.path.endswith("/chat/completions")):
        raise ValueError()
    if url.scheme != "https" and not (
        url.scheme == "http" and url.hostname in ("localhost", "127.0.0.1", "::1")
    ):
        raise ValueError()
    _ = url.port
    return value


def secret(value):
    if (not isinstance(value, str) or not 1 <= len(value) <= 4096
            or any(ord(char) < 33 or ord(char) > 126 for char in value)):
        raise ValueError()
    return value


def handle(message, run=subprocess.run):
    address = endpoint(message.get("endpoint"))
    operation = message.get("operation")
    attributes = ["service", "marder-browser", "endpoint", address]
    if operation == "store":
        value = secret(message.get("secret"))
        command = [SECRET_TOOL, "store", "--label=Marder Browser provider", *attributes]
        result = run(command, input=value + "\n", text=True, capture_output=True, timeout=30)
    elif operation == "lookup":
        result = run([SECRET_TOOL, "lookup", *attributes], text=True, capture_output=True, timeout=30)
        if result.returncode == 1 and not result.stdout:
            return {"ok": True, "secret": None}
        if result.returncode == 0:
            return {"ok": True, "secret": secret(result.stdout.rstrip("\n"))}
    elif operation == "delete":
        result = run([SECRET_TOOL, "clear", *attributes], text=True, capture_output=True, timeout=30)
    else:
        raise ValueError()
    return {"ok": result.returncode == 0}


def main():
    source, target = sys.stdin.buffer, sys.stdout.buffer
    while True:
        header = source.read(4)
        if not header:
            return
        if len(header) != 4:
            return
        size = struct.unpack("=I", header)[0]
        if size > LIMIT:
            return
        data = source.read(size)
        if len(data) != size:
            return
        try:
            response = handle(json.loads(data))
        except (ValueError, TypeError, AttributeError, OSError, subprocess.SubprocessError):
            response = {"ok": False}
        encoded = json.dumps(response).encode()
        target.write(struct.pack("=I", len(encoded)) + encoded)
        target.flush()


if __name__ == "__main__":
    main()
