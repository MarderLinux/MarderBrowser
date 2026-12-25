"""Measure local normal and aria2 transfers and check validation."""

import argparse
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
from pathlib import Path
import re
import socketserver
import subprocess
import tempfile
from threading import Event, Lock, Thread
import time
from unittest.mock import patch
from urllib.request import urlopen

SOURCE = Path(__file__).resolve().parents[1] / "downloads" / "host.py"
spec = importlib.util.spec_from_file_location("download_host", SOURCE)
host = importlib.util.module_from_spec(spec)
spec.loader.exec_module(host)
DATA = b"marder-test-data" * (768 * 1024)


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path in ("/cookie-redirect", "/cookie-target"):
            self.server.cookies_seen.append(self.headers.get("Cookie"))
        if self.path == "/cookie-redirect":
            self.send_response(302)
            self.send_header("Location", f"http://127.0.0.1:{self.server.redirect_port}/cookie-target")
            self.end_headers()
            return
        if self.path == "/redirect-ftp":
            self.send_response(302)
            self.send_header("Location", self.server.ftp_address)
            self.end_headers()
            return
        start, end = 0, len(DATA) - 1
        match = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        if match:
            start = int(match[1])
            if match[2]:
                end = min(end, int(match[2]))
        if start > end:
            self.send_error(416)
            return
        with self.server.lock:
            self.server.active += 1
            self.server.peak = max(self.server.peak, self.server.active)
        try:
            self.send_response(206 if match else 200)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(end - start + 1))
            if match:
                self.send_header("Content-Range", f"bytes {start}-{end}/{len(DATA)}")
            self.end_headers()
            for offset in range(start, end + 1, 65536):
                if self.path.startswith("/restart"):
                    time.sleep(0.12)
                elif self.path.startswith("/pause"):
                    time.sleep(0.06)
                elif self.path.startswith("/slow"):
                    time.sleep(0.02)
                self.wfile.write(DATA[offset:min(offset + 65536, end + 1)])
        except ConnectionError:
            pass
        finally:
            with self.server.lock:
                self.server.active -= 1


class FtpProbe(socketserver.BaseRequestHandler):
    def handle(self):
        self.server.connected.set()
        self.request.sendall(b"421 Not available\r\n")


def wait(job):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        result = job.status()
        if result["state"] not in ("running", "pausing", "cancelling"):
            return result
        time.sleep(0.05)
    job.stop(cancel=True)
    raise TimeoutError("Download timed out")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("aria2", type=Path)
    parser.add_argument("work", type=Path)
    parser.add_argument("--guarded", action="store_true", help="Require the patched engine")
    args = parser.parse_args()
    class FailedJob:
        state = "failed"

        def status(self):
            return {"state": self.state}

        def stop(self, cancel=False):
            if cancel:
                self.state = "cancelled"

    native = host.Host()
    try:
        host.terminate_host(None, None)
    except SystemExit as error:
        assert error.code == 0
    else:
        raise AssertionError("Termination did not trigger cleanup")
    native.job = FailedJob()
    with patch.object(native, "release") as release:
        assert native.handle({"action": "status"})["state"] == "failed"
        release.assert_not_called()
        assert native.handle({"action": "cancel"})["state"] == "cancelled"
        release.assert_called_once()
    with tempfile.TemporaryDirectory(dir=args.work.resolve(strict=True)) as temp:
        root = Path(temp)
        engine = root / "aria2c"
        engine.write_bytes(b"fixture")
        engine.chmod(0o700)
        manifest = root / "aria2-http-only.json"
        assert not host.verified_engine(engine)
        manifest.write_text(json.dumps({"profile": "marder-http-only-v2",
                                        "sha256": sha256(b"fixture").hexdigest()}), encoding="utf-8")
        assert host.verified_engine(engine)
        engine.write_bytes(b"changed")
        assert not host.verified_engine(engine)
        bundle = root / "cert.pem"
        with patch.object(host, "CA_BUNDLE", bundle):
            assert host.certificate_options("win32") == []
            try:
                host.certificate_options("linux")
            except ValueError:
                pass
            else:
                raise AssertionError("Missing certificate bundle accepted")
            bundle.write_text("fixture", encoding="utf-8")
            assert host.certificate_options("linux") == ["--ca-certificate=" + str(bundle)]
    for value in ("file:///tmp/a", "ftp://example.org/a", "https://user@example.org/a", "http://a/\nx"):
        try:
            host.validate_url(value)
        except ValueError:
            continue
        raise AssertionError("Invalid address accepted")
    for value in ("../a", "a/b", "a\\b", "CON.txt", ".", "a ", "x:stream"):
        try:
            host.validate_name(value)
        except ValueError:
            continue
        raise AssertionError("Invalid file name accepted")
    for cookies in ([{"name": "a", "value": "x\r\ny"}], [{"name": "a;", "value": "x"}]):
        try:
            host.cookie_header(cookies)
        except ValueError:
            continue
        raise AssertionError("Invalid cookies accepted")
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, \
            ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as target, \
            socketserver.TCPServer(("127.0.0.1", 0), FtpProbe) as ftp:
        server.lock, server.active, server.peak = Lock(), 0, 0
        target.lock, target.active, target.peak = Lock(), 0, 0
        server.cookies_seen, target.cookies_seen = [], []
        server.redirect_port = target.server_port
        ftp.connected = Event()
        server.ftp_address = f"ftp://127.0.0.1:{ftp.server_address[1]}/file"
        thread = Thread(target=server.serve_forever, daemon=True)
        ftp_thread = Thread(target=ftp.serve_forever, daemon=True)
        target_thread = Thread(target=target.serve_forever, daemon=True)
        thread.start()
        ftp_thread.start()
        target_thread.start()
        try:
            with tempfile.TemporaryDirectory(dir=args.work.resolve(strict=True)) as temp:
                root = Path(temp)
                for speed in ("fast", "slow"):
                    url = f"http://127.0.0.1:{server.server_port}/{speed}"
                    begin = time.monotonic()
                    with urlopen(url, timeout=30) as response:
                        normal = response.read()
                    normal_seconds = time.monotonic() - begin
                    assert sha256(normal).digest() == sha256(DATA).digest()
                    server.peak = 0
                    job = host.Job(args.aria2.resolve(strict=True), url, str(root), speed + ".bin")
                    begin = time.monotonic()
                    job.start()
                    result = wait(job)
                    aria_seconds = time.monotonic() - begin
                    assert result["state"] == "complete", result
                    assert sha256((root / (speed + ".bin")).read_bytes()).digest() == sha256(DATA).digest()
                    assert 1 <= server.peak <= 4, server.peak
                    print(f"{speed}: browser-like single connection {normal_seconds:.3f}s, "
                          f"aria2 {aria_seconds:.3f}s, peak connections {server.peak}", flush=True)
                job = host.Job(args.aria2.resolve(strict=True),
                               f"http://127.0.0.1:{server.server_port}/redirect-ftp",
                               str(root), "redirect.bin")
                job.start()
                assert wait(job)["state"] == "failed"
                print("FTP redirect connected:", ftp.connected.is_set(), flush=True)
                if args.guarded:
                    assert not ftp.connected.is_set(), "The engine followed an FTP redirect"
                job.stop(cancel=True)
                job = host.Job(args.aria2.resolve(strict=True),
                               f"http://127.0.0.1:{server.server_port}/cookie-redirect",
                               str(root), "cookie.bin", [{"name": "fixture", "value": "synthetic"}])
                job.start()
                assert wait(job)["state"] == "complete"
                assert server.cookies_seen and all(value == "fixture=synthetic" for value in server.cookies_seen)
                print("Cookie forwarded across port redirect:", any(target.cookies_seen), flush=True)
                if args.guarded:
                    assert not any(target.cookies_seen), "Cookie escaped the original origin"
                job = host.Job(args.aria2.resolve(strict=True),
                               f"http://127.0.0.1:{server.server_port}/pause",
                               str(root), "resumed.bin")
                job.start()
                time.sleep(1.5)
                job.stop()
                paused = wait(job)
                assert paused["state"] == "paused"
                assert paused["percent"] > 0, "Progress must be visible while paused"
                job.start()
                assert wait(job)["state"] == "complete"
                assert sha256((root / "resumed.bin").read_bytes()).digest() == sha256(DATA).digest()
                url = f"http://127.0.0.1:{server.server_port}/restart"
                job = host.Job(args.aria2.resolve(strict=True), url, str(root), "restart.bin")
                stopped = subprocess.run([str(args.aria2.resolve(strict=True)), "--no-conf=true",
                                          "--stop=1", "--dir=" + str(job.work), "--out=payload",
                                          "--file-allocation=none", "--enable-rpc=false", url],
                                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=15)
                assert stopped.returncode == 7, stopped.returncode
                assert (job.work / "payload.aria2").is_file(), "No restart checkpoint"
                try:
                    host.Job(args.aria2.resolve(strict=True), url + "?other", str(root), "restart.bin", recover=True)
                except ValueError:
                    pass
                else:
                    raise AssertionError("A different address was accepted for recovery")
                job = host.Job(args.aria2.resolve(strict=True), url, str(root), "restart.bin", recover=True)
                job.start()
                result = wait(job)
                assert result["state"] == "complete", result
                assert sha256((root / "restart.bin").read_bytes()).digest() == sha256(DATA).digest()
                job = host.Job(args.aria2.resolve(strict=True),
                               f"http://127.0.0.1:{server.server_port}/pause",
                               str(root), "cancelled.bin")
                job.start()
                time.sleep(0.2)
                job.stop(cancel=True)
                assert wait(job)["state"] == "cancelled"
                assert not (root / "cancelled.bin").exists()
        finally:
            server.shutdown()
            target.shutdown()
            ftp.shutdown()
            thread.join()
            target_thread.join()
            ftp_thread.join()
    print("Download checks passed")


if __name__ == "__main__":
    main()
