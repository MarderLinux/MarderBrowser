"""Run against a disposable copy of upstream ESR and a loopback-only fixture."""

import argparse
from contextlib import contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
from threading import Thread
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from settings.stage import ADDON, VERSION, stage


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        if self.path == "/":
            self.wfile.write(b'<img src="/control.png"><img src="/ads/banners/check.png">')

    def log_message(self, *args):
        pass


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def request(port, method, path, body=None):
    connection = HTTPConnection("127.0.0.1", port, timeout=180)
    try:
        connection.request(method, path, None if body is None else json.dumps(body),
                           {"Content-Type": "application/json"})
        response = connection.getresponse()
        value = json.load(response)["value"]
        if response.status >= 400:
            raise RuntimeError(value["message"])
        return value
    finally:
        connection.close()


@contextmanager
def browser(driver, binary, profile, environment=None):
    port = free_port()
    command = [driver, "--port", str(port), "--marionette-port", str(free_port()),
               "--allow-system-access", "--log", "error"]
    env = dict(environment or os.environ, MOZ_CRASHREPORTER_DISABLE="1", MOZ_NO_REMOTE="1")
    process = subprocess.Popen(command, env=env)
    try:
        for _ in range(100):
            if process.poll() is not None:
                raise RuntimeError("Driver exited")
            try:
                request(port, "GET", "/status")
                break
            except ConnectionRefusedError:
                time.sleep(0.1)
        options = {
            "binary": str(binary),
            "args": ["-headless", "-profile", str(profile)],
            "prefs": {
                "extensions.installDistroAddons": True,
                "network.proxy.type": 1,
                "network.proxy.http": "127.0.0.1",
                "network.proxy.http_port": 1,
                "network.proxy.ssl": "127.0.0.1",
                "network.proxy.ssl_port": 1,
                "network.proxy.no_proxies_on": "127.0.0.1",
                "network.trr.mode": 5,
                "app.update.auto": False,
            },
        }
        session = request(port, "POST", "/session", {
            "capabilities": {"alwaysMatch": {"moz:firefoxOptions": options}}
        })
        base = "/session/" + session["sessionId"]

        def post(endpoint, **body):
            return request(port, "POST", base + endpoint, body)

        try:
            yield post
        finally:
            request(port, "DELETE", base)
    finally:
        process.terminate()
        process.wait(timeout=10)


def read_settings(post):
    post("/moz/context", context="chrome")
    try:
        return post("/execute/async", args=[ADDON], script="""
            const [id, done] = arguments;
            const { AddonManager } = ChromeUtils.importESModule(
              "resource://gre/modules/AddonManager.sys.mjs");
            const { SearchService } = ChromeUtils.importESModule(
              "moz-src:///toolkit/components/search/SearchService.sys.mjs");
            const prefs = Services.prefs;
            AddonManager.getAddonByID(id).then(addon => done({
              active: addon?.isActive ?? false,
              removable: Boolean(addon?.permissions & AddonManager.PERM_CAN_UNINSTALL),
              disableable: Boolean(addon?.permissions & AddonManager.PERM_CAN_DISABLE),
              version: addon?.version,
              search: SearchService.defaultEngine?.name,
              telemetry: prefs.getBoolPref("datareporting.healthreport.uploadEnabled"),
              unified: prefs.getDefaultBranch("").getBoolPref("toolkit.telemetry.unified"),
              submission: prefs.getBoolPref("datareporting.policy.dataSubmissionEnabled"),
              usage: prefs.getBoolPref("datareporting.usage.uploadEnabled"),
              tracking: prefs.getBoolPref("privacy.trackingprotection.enabled"),
              sponsored: prefs.getBoolPref("browser.newtabpage.activity-stream.showSponsored"),
              shortcuts: prefs.getBoolPref("browser.newtabpage.activity-stream.showSponsoredTopSites"),
              chat: prefs.getStringPref("browser.ai.control.sidebarChatbot", ""),
              home: prefs.getDefaultBranch("").getStringPref("browser.startup.homepage"),
              discovery: prefs.getDefaultBranch("").getBoolPref("browser.discovery.enabled")
            })).catch(err => done({error: String(err)}));
        """)
    finally:
        post("/moz/context", context="content")


def check(driver, binary, profile, server):
    url = f"http://127.0.0.1:{server.server_port}/"
    for restart in (False, True):
        with browser(driver, binary, profile) as post:
            for _ in range(50):
                settings = read_settings(post)
                if "error" in settings:
                    raise RuntimeError(settings["error"])
                if settings.get("active") and settings.get("search") == "DuckDuckGo":
                    break
                time.sleep(0.2)
            print(settings, flush=True)
            assert settings["active"] and settings["search"] == "DuckDuckGo"
            assert settings["removable"] and settings["disableable"]
            assert settings["version"] == VERSION
            assert settings["tracking"] and settings["home"].endswith("/distribution/start.html")
            post("/url", url=settings["home"])
            assert post("/execute/sync", args=[], script="return document.title") == "Marder Browser"
            assert post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                const icon = document.querySelector('link[rel="icon"]');
                const image = new Image();
                if (!icon || !icon.href.endsWith("/marder.svg")) return done(false);
                image.onload = () => done(image.naturalWidth > 0);
                image.onerror = () => done(false);
                image.src = icon.href;
            """)
            assert settings["chat"] == "blocked"
            for key in ("telemetry", "unified", "usage", "submission", "sponsored", "shortcuts", "discovery"):
                assert settings[key] is False, key
            server.requests.clear()
            post("/url", url=url)
            assert "/control.png" in server.requests, server.requests
            assert "/ads/banners/check.png" not in server.requests, server.requests
            if restart:
                cookie = post("/execute/sync", script="return document.cookie", args=[])
                assert "fixture=retained" in cookie
            else:
                post("/cookie", cookie={"name": "fixture", "value": "retained",
                                        "expiry": int(time.time()) + 3600})

    with browser(driver, binary, profile) as post:
        post("/moz/context", context="chrome")
        try:
            disabled = post("/execute/async", args=[ADDON], script="""
                const [id, done] = arguments;
                const { AddonManager } = ChromeUtils.importESModule(
                  "resource://gre/modules/AddonManager.sys.mjs");
                AddonManager.getAddonByID(id).then(async addon => {
                  await addon.disable();
                  done(!addon.isActive);
                }).catch(() => done(false));
            """)
            assert disabled, "The default extension could not be disabled"
        finally:
            post("/moz/context", context="content")
    with browser(driver, binary, profile) as post:
        assert not read_settings(post)["active"], "Disabled extension was re-enabled"
        post("/moz/context", context="chrome")
        try:
            enabled = post("/execute/async", args=[ADDON], script="""
                const [id, done] = arguments;
                const { AddonManager } = ChromeUtils.importESModule(
                  "resource://gre/modules/AddonManager.sys.mjs");
                AddonManager.getAddonByID(id).then(async addon => {
                  await addon.enable();
                  done(addon.isActive);
                }).catch(() => done(false));
            """)
            assert enabled, "The default extension could not be enabled"
        finally:
            post("/moz/context", context="content")

    with browser(driver, binary, profile) as post:
        post("/moz/context", context="chrome")
        try:
            removed = post("/execute/async", args=[ADDON], script="""
                const [id, done] = arguments;
                const { AddonManager } = ChromeUtils.importESModule(
                  "resource://gre/modules/AddonManager.sys.mjs");
                AddonManager.getAddonByID(id).then(async addon => {
                  await addon.uninstall();
                  done(!(await AddonManager.getAddonByID(id)));
                }).catch(() => done(false));
            """)
            assert removed, "The default extension could not be removed"
        finally:
            post("/moz/context", context="content")
    with browser(driver, binary, profile) as post:
        assert not read_settings(post)["active"], "Removed extension was reinstalled"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("firefox", "driver", "xpi", "work"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = Path(tmp) / "browser"
        profile = Path(tmp) / "test-profile"
        profile.mkdir()
        shutil.copytree(args.firefox.resolve().parent, root)
        stage(root, args.xpi, root)
        with HTTPServer(("127.0.0.1", 0), Fixture) as server:
            server.requests = []
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                check(args.driver.resolve(), root / args.firefox.name, profile, server)
            finally:
                server.shutdown()
                thread.join()
    print("Normal mode checks passed")


if __name__ == "__main__":
    main()
