#!/usr/bin/python3
"""Local native messaging host for explicit aria2 downloads."""

import json
import hashlib
import os
from pathlib import Path
import re
import signal
import stat
import struct
import subprocess
import sys
import tempfile
import threading
from urllib.parse import urlsplit

LIMIT = 32768
ARIA2 = Path("/usr/lib/marder-browser/aria2c")
CA_BUNDLE = Path("/etc/ssl/cert.pem")
RESERVED = re.compile(r"^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)", re.I)


def validate_url(value):
    if (not isinstance(value, str) or not 1 <= len(value) <= 8192
            or any(ord(char) < 33 or ord(char) > 126 for char in value)
            or "\\" in value):
        raise ValueError("Invalid address")
    url = urlsplit(value)
    if (url.scheme not in ("http", "https") or not url.hostname or url.username
            or url.password or url.fragment):
        raise ValueError("Use an HTTP or HTTPS address without credentials")
    _ = url.port
    return value


def validate_name(value):
    if (not isinstance(value, str) or not 1 <= len(value) <= 180
            or value in (".", "..") or value[-1] in ". "
            or any(ord(char) < 32 or char in '<>:"/\\|?*' for char in value)
            or RESERVED.match(value)):
        raise ValueError("Invalid file name")
    return value


def destination(directory, name):
    if not isinstance(directory, str) or not Path(directory).is_absolute():
        raise ValueError("Choose an absolute destination directory")
    root = Path(directory).resolve(strict=True)
    if not root.is_dir():
        raise ValueError("Destination is not a directory")
    target = root / validate_name(name)
    if target.exists() or target.is_symlink():
        raise ValueError("The destination already exists")
    return root, target


def acquire_lock():
    if os.name != "posix":
        return None
    import fcntl
    base = os.environ.get("XDG_RUNTIME_DIR", "")
    if not base or not Path(base).is_absolute():
        raise ValueError("A private runtime directory is required")
    info = Path(base).lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("Invalid runtime directory")
    fd = os.open(Path(base) / "marder-fast-download.lock",
                 os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
            raise ValueError("Invalid lock file")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return fd
    except BaseException:
        os.close(fd)
        raise


def verified_engine(path):
    try:
        manifest = json.loads(path.with_name("aria2-http-only.json").read_text(encoding="utf-8"))
        with path.open("rb") as source:
            digest = hashlib.file_digest(source, "sha256").hexdigest()
        return (manifest["profile"] == "marder-http-only-v2"
                and manifest["sha256"] == digest and os.access(path, os.X_OK))
    except (OSError, ValueError, KeyError, TypeError):
        return False


def certificate_options(platform):
    if platform.startswith("linux"):
        if not CA_BUNDLE.is_file() or not os.access(CA_BUNDLE, os.R_OK):
            raise ValueError("The system certificate bundle is unavailable")
        return ["--ca-certificate=" + str(CA_BUNDLE)]
    return []


def ready_engine(path):
    try:
        certificate_options(sys.platform)
    except ValueError:
        return False
    return verified_engine(path)


def cookie_header(cookies):
    if cookies is None:
        return ""
    if not isinstance(cookies, list) or len(cookies) > 100:
        raise ValueError("Invalid cookies")
    values = []
    for cookie in cookies:
        if not isinstance(cookie, dict):
            raise ValueError("Invalid cookies")
        name, value = cookie.get("name"), cookie.get("value")
        if (not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.-]+", name)
                or not isinstance(value, str) or len(value) > 4096 or any(
                    ord(c) < 33 or ord(c) > 126 or ord(c) in (34, 44, 59, 92) for c in value)):
            raise ValueError("Invalid cookies")
        values.append(name + "=" + value)
    header = "; ".join(values)
    if len(header) > 8192:
        raise ValueError("Cookies are too large")
    return header


def download_identity(url, name):
    return {"url_sha256": hashlib.sha256(url.encode("ascii")).hexdigest(), "name": name}


def recover_work(root, identity):
    matches = []
    for folder in root.glob(".marder-fast-*"):
        try:
            info = folder.lstat()
            if not stat.S_ISDIR(info.st_mode) or (os.name == "posix" and
                    (info.st_uid != os.getuid() or info.st_mode & 0o077)):
                continue
            files = [folder / part for part in ("identity.json", "payload", "payload.aria2")]
            infos = [path.lstat() for path in files]
            if any(not stat.S_ISREG(item.st_mode) or item.st_nlink != 1 for item in infos):
                continue
            if infos[0].st_size > 1024:
                continue
            if json.loads(files[0].read_text(encoding="utf-8")) == identity:
                matches.append(folder)
        except (OSError, ValueError, UnicodeError):
            continue
    if len(matches) != 1:
        raise ValueError("No unique resumable download was found")
    return matches[0]


def suspend_process(process, suspend):
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
        handle = kernel.OpenProcess(0x0800, False, process.pid)
        if not handle:
            raise OSError("Cannot access the download process")
        try:
            api = ctypes.WinDLL("ntdll")
            operation = api.NtSuspendProcess if suspend else api.NtResumeProcess
            operation.argtypes = (wintypes.HANDLE,)
            operation.restype = ctypes.c_long
            if operation(handle) != 0:
                raise OSError("Cannot change download process state")
        finally:
            kernel.CloseHandle(handle)
    else:
        os.kill(process.pid, signal.SIGSTOP if suspend else signal.SIGCONT)


class Job:
    def __init__(self, aria2, url, directory, name, cookies=None, recover=False):
        self.aria2 = aria2
        self.url = validate_url(url)
        self.cookie = cookie_header(cookies)
        self.root, self.target = destination(directory, name)
        identity = download_identity(self.url, self.target.name)
        if recover is True:
            self.work = recover_work(self.root, identity)
        else:
            self.work = Path(tempfile.mkdtemp(prefix=".marder-fast-", dir=self.root))
            try:
                (self.work / "identity.json").write_text(json.dumps(identity), encoding="utf-8")
            except OSError:
                self.work.rmdir()
                raise
        self.payload = self.work / "payload"
        self.lock = threading.RLock()
        self.process = None
        self.state = "paused"
        self.percent = 0
        self.error = ""

    def start(self):
        with self.lock:
            if self.state != "paused":
                raise ValueError("Download is not paused")
            if self.process and self.process.poll() is None:
                suspend_process(self.process, False)
                self.state = "running"
                return
            if self.payload.exists() and not (self.work / "payload.aria2").is_file():
                raise ValueError("The server did not provide resumable data")
            command = [
                str(self.aria2), "--no-conf=true", "--no-netrc=true", "--enable-rpc=false",
                "--follow-torrent=false", "--follow-metalink=false", "--check-certificate=true",
                "--max-connection-per-server=4", "--split=4", "--max-concurrent-downloads=1",
                "--min-split-size=1M", "--file-allocation=none", "--continue=true",
                "--always-resume=true", "--auto-file-renaming=false", "--allow-overwrite=false",
                "--auto-save-interval=1", "--summary-interval=1", "--enable-color=false",
                "--console-log-level=error", "--download-result=hide", "--max-tries=1",
                "--stop-with-process=" + str(os.getpid()),
                "--dir=" + str(self.work),
                "--input-file=-",
            ]
            command.extend(certificate_options(sys.platform))
            try:
                process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                           stderr=subprocess.DEVNULL, shell=False,
                                           creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0)
            except OSError:
                self.state = "failed"
                self.clean()
                raise
            self.process = process
            self.state = "running"
            self.error = ""
            try:
                options = self.url + "\n  out=payload\n"
                if self.cookie:
                    options += "  header=Cookie: " + self.cookie + "\n"
                process.stdin.write(options.encode("ascii"))
                process.stdin.close()
                self.cookie = ""
            except OSError:
                self.state = "failed"
                process.kill()
                process.wait()
                process.stdout.close()
                self.clean()
                raise
            threading.Thread(target=self.monitor, args=(process,), daemon=True).start()

    def monitor(self, process):
        try:
            while chunk := process.stdout.read1(4096):
                matches = re.findall(rb"\((\d{1,3})%\)", chunk)
                if matches:
                    with self.lock:
                        self.percent = min(100, int(matches[-1]))
            code = process.wait()
        except OSError:
            code = -1
        finally:
            process.stdout.close()
        with self.lock:
            if self.state == "stopping":
                self.state = "paused"
            elif self.state == "cancelling":
                self.state = "cancelled"
                self.clean()
            elif code == 0:
                try:
                    if not self.payload.is_file() or self.payload.is_symlink():
                        raise OSError()
                    # A hard link publishes without replacing any existing file.
                    os.link(self.payload, self.target)
                    self.state = "complete"
                    self.percent = 100
                    self.clean()
                except OSError:
                    self.state = "failed"
                    self.error = "Could not publish the file without overwriting."
            else:
                self.state = "failed"
                self.error = "aria2 could not finish. Try the normal browser download."

    def clean(self):
        # Only remove files created by this job.
        for name in ("payload", "payload.aria2", "identity.json"):
            path = self.work / name
            try:
                path.unlink(missing_ok=True)
            except OSError:
                return
        try:
            self.work.rmdir()
        except OSError:
            pass

    def stop(self, cancel=False):
        with self.lock:
            if not cancel and self.state == "running":
                suspend_process(self.process, True)
                self.state = "paused"
            elif cancel and self.state in ("running", "paused") and self.process and self.process.poll() is None:
                if self.state == "paused":
                    suspend_process(self.process, False)
                self.state = "cancelling"
                try:
                    if os.name == "nt":
                        self.process.terminate()
                    else:
                        self.process.send_signal(signal.SIGINT)
                except OSError:
                    self.process.terminate()
            elif cancel and self.state in ("paused", "failed"):
                self.state = "cancelled"
                self.clean()

    def shutdown(self):
        with self.lock:
            process = self.process
            if not process or process.poll() is not None:
                return
            if self.state == "paused":
                suspend_process(process, False)
            self.state = "stopping"
            if os.name == "nt":
                process.terminate()
            else:
                process.send_signal(signal.SIGINT)
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()

    def status(self):
        with self.lock:
            return {"state": self.state, "percent": self.percent, "error": self.error}


class Host:
    def __init__(self, aria2=ARIA2):
        self.aria2 = Path(aria2)
        self.job = None
        self.lock = None

    def release(self):
        if self.lock is not None:
            os.close(self.lock)
            self.lock = None

    def handle(self, message):
        if not isinstance(message, dict):
            raise ValueError("Invalid message")
        action = message.get("action")
        if action == "probe":
            folder = Path.home() / "Downloads"
            return {"available": ready_engine(self.aria2),
                    "directory": str(folder) if folder.is_dir() else ""}
        if action == "start":
            if not ready_engine(self.aria2):
                raise ValueError("aria2 is unavailable")
            if self.job and self.job.state not in ("complete", "cancelled"):
                raise ValueError("Finish or cancel the current download first")
            self.release()
            self.lock = acquire_lock()
            try:
                self.job = Job(self.aria2, message.get("url"), message.get("directory"),
                               message.get("name"), message.get("cookies"), message.get("recover") is True)
                self.job.start()
            except BaseException:
                self.release()
                raise
        elif action == "pause" and self.job:
            self.job.stop()
        elif action == "resume" and self.job:
            self.job.start()
        elif action == "cancel" and self.job:
            self.job.stop(cancel=True)
        elif action != "status" or not self.job:
            raise ValueError("Unknown action")
        result = self.job.status()
        if result["state"] in ("complete", "cancelled"):
            self.release()
        return result


def terminate_host(_signum, _frame):
    raise SystemExit(0)


def main():
    if os.name == "posix":
        signal.signal(signal.SIGTERM, terminate_host)
    host = Host()
    source, target = sys.stdin.buffer, sys.stdout.buffer
    try:
        while header := source.read(4):
            if len(header) != 4:
                break
            size = struct.unpack("=I", header)[0]
            if size > LIMIT:
                break
            data = source.read(size)
            if len(data) != size:
                break
            try:
                response = host.handle(json.loads(data))
            except (ValueError, OSError, TypeError):
                response = {"error": "The download request was rejected."}
            encoded = json.dumps(response).encode()
            target.write(struct.pack("=I", len(encoded)) + encoded)
            target.flush()
    finally:
        if host.job:
            host.job.shutdown()
        host.release()


if __name__ == "__main__":
    main()
