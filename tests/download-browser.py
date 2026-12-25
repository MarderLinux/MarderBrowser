"""Check the download extension in a disposable Firefox profile."""

import argparse
import json
from pathlib import Path
import tempfile
import time
from zipfile import ZipFile

from normal import browser

ROOT = Path(__file__).resolve().parents[1]
ADDON_ID = "downloads@marderbrowser.org"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("firefox", "driver", "work"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as temp:
        root = Path(temp)
        profile = root / "profile"
        profile.mkdir()
        addon = root / "downloads.xpi"
        with ZipFile(addon, "w") as archive:
            for path in (ROOT / "downloads" / "extension").iterdir():
                if path.is_file():
                    archive.write(path, path.name)
        with browser(args.driver.resolve(), args.firefox.resolve(), profile) as post:
            assert post("/moz/addon/install", path=str(addon), temporary=True) == ADDON_ID
            uuid = None
            for _ in range(50):
                post("/moz/context", context="chrome")
                try:
                    mapping = post("/execute/sync", args=[], script="""
                        return Services.prefs.getStringPref("extensions.webextensions.uuids", "{}")
                    """)
                finally:
                    post("/moz/context", context="content")
                uuid = json.loads(mapping).get(ADDON_ID)
                if uuid:
                    break
                time.sleep(0.1)
            assert uuid, "Extension UUID missing"
            post("/url", url="moz-extension://" + uuid + "/download.html#expired")
            result = post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                (async () => {
                  for (let i = 0; i < 50; i++) {
                    if (document.querySelector("#start").disabled) return done({
                      disabled: true, cookies: document.querySelector("#cookies").checked,
                      recover: document.querySelector("#recover").checked,
                      manifest: browser.runtime.getManifest().optional_permissions.includes("cookies")
                    });
                    await new Promise(resolve => setTimeout(resolve, 100));
                  }
                  done({disabled: false});
                })();
            """)
            assert result == {"disabled": True, "cookies": False, "recover": False, "manifest": True}, result
    print("Download browser checks passed")


if __name__ == "__main__":
    main()
