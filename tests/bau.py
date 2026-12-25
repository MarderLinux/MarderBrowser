"""Verify isolated private sessions and compare coarse, non-identifying signals."""

import argparse
from http.server import HTTPServer
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from threading import Thread
import time

from normal import Fixture, browser, read_settings
from settings.bau import session
from settings.stage import stage


class ComparisonFixture(Fixture):
    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_GET(self):
        if self.path != "/fingerprint":
            return super().do_GET()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(Path(__file__).with_name("fingerprint.html").read_bytes())


def signals(post, url):
    post("/moz/context", context="chrome")
    try:
        private = post("/execute/sync", args=[], script="""
            const { PrivateBrowsingUtils } = ChromeUtils.importESModule(
              "resource://gre/modules/PrivateBrowsingUtils.sys.mjs");
            const prefs = Services.prefs;
            return {
              private: PrivateBrowsingUtils.isWindowPrivate(window),
              resistance: prefs.getBoolPref("privacy.resistFingerprinting"),
              letterbox: prefs.getBoolPref("privacy.resistFingerprinting.letterboxing", false),
              remember: prefs.getBoolPref("signon.rememberSignons"),
              diskCache: prefs.getBoolPref("browser.cache.disk.enable", true),
            };
        """)
    finally:
        post("/moz/context", context="content")
    post("/url", url=url + "fingerprint")
    values = post("/execute/sync", args=[], script="""
        return Object.fromEntries([...document.querySelectorAll("td")].map(cell =>
            [cell.id, cell.textContent === "Yes"]));
    """)
    assert len(values) == 4
    return {**private, **values}


def stored(post):
    return post("/execute/sync", args=[], script="""
        return [document.cookie, localStorage.getItem('marker')];
    """)


def mark(post, label):
    post("/execute/sync", args=[label], script="""
        document.cookie = 'session=' + arguments[0] + '; Max-Age=3600; Path=/';
        localStorage.setItem('marker', arguments[0]);
    """)
    assert stored(post) == [f"session={label}", label]


def check(driver, binary, root, server):
    url = f"http://127.0.0.1:{server.server_port}/"
    normal = root / "normal"
    normal.mkdir()
    with browser(driver, binary, normal) as post:
        post("/url", url=url)
        mark(post, "normal")
        baseline = signals(post, url)
        print("Normal", baseline, flush=True)
        assert not baseline["private"] and not baseline["resistance"]

    for label in ("first", "second"):
        with session(root) as (profile, env):
            with browser(driver, binary, profile, env) as post:
                server.requests.clear()
                post("/url", url=url)
                assert stored(post) == ["", None]
                mark(post, label)
                values = signals(post, url)
                print("Bau", label, values, flush=True)
                assert values["private"] and values["resistance"] and values["letterbox"]
                assert not values["remember"] and not values["diskCache"]
                assert "/control.png" in server.requests
                if "/ads/banners/check.png" in server.requests:
                    settings = read_settings(post)
                    probes = []
                    for delay in (0.5, 2, 5):
                        time.sleep(delay)
                        post("/url", url="about:blank")
                        server.requests.clear()
                        post("/url", url=url)
                        probes.append("/ads/banners/check.png" in server.requests)
                    raise AssertionError(f"Banner reached fixture; add-on active now: {settings.get('active')}; "
                                         f"later requests: {probes}")
        assert not profile.parent.exists()

    with browser(driver, binary, normal) as post:
        post("/url", url=url)
        assert stored(post) == ["session=normal", "normal"]
        assert signals(post, url) == baseline


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("firefox", "driver", "xpi", "work"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = Path(tmp)
        app = root / "browser"
        shutil.copytree(args.firefox.resolve().parent, app)
        stage(app, args.xpi, app)
        with HTTPServer(("127.0.0.1", 0), ComparisonFixture) as server:
            server.requests = []
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                check(args.driver.resolve(), app / args.firefox.name, root, server)
            finally:
                server.shutdown()
                thread.join()
    print("Bau session checks passed")


if __name__ == "__main__":
    main()
