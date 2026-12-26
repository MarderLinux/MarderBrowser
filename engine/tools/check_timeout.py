"""Verify that a stalled HTTPS peer cannot hold the command past its deadline."""

import socket
import subprocess
import sys
import time


def main(executable):
    with socket.socket() as server:
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        server.settimeout(8)
        address = f"https://127.0.0.1:{server.getsockname()[1]}/"
        started = time.monotonic()
        process = subprocess.Popen([executable, "--check-url", address], stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, text=True)
        try:
            with server.accept()[0]:
                stdout, stderr = process.communicate(timeout=19)
            elapsed = time.monotonic() - started
            if process.returncode == 0 or elapsed > 19 or not stderr:
                raise RuntimeError(f"Unexpected result after {elapsed:.1f}s: {stdout} {stderr}")
            print(f"Stalled HTTPS peer rejected after {elapsed:.1f}s")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: check_timeout.py PATH_TO_MARDER_BROWSER")
    main(sys.argv[1])
