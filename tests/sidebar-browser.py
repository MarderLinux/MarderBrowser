"""Check the development sidebar in a disposable Firefox profile."""

import argparse
import json
from pathlib import Path
import tempfile
import time
from zipfile import ZipFile

from normal import browser

ROOT = Path(__file__).resolve().parents[1]
ADDON_ID = "helper@marderbrowser.org"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("firefox", "driver", "work"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as temp:
        root = Path(temp)
        profile = root / "profile"
        profile.mkdir()
        addon = root / "helper.xpi"
        source = ROOT / "ai" / "sidebar"
        with ZipFile(addon, "w") as archive:
            for path in source.iterdir():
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
            base = "moz-extension://" + uuid + "/"
            post("/url", url=base + "sidebar.html")
            empty = post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                (async () => {
                  for (let i = 0; i < 50; i++) {
                    if (document.querySelector("main a")) return done(true);
                    await new Promise(resolve => setTimeout(resolve, 100));
                  }
                  done(false);
                })();
            """)
            assert empty, "Empty sidebar must link to settings"
            refreshed = post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                (async () => {
                  const preview = document.getElementById("preview");
                  await browser.storage.local.set({ providerConfigs: [{
                    name: "Fixture", endpoint: "http://localhost:11434/v1/chat/completions", model: "fixture"
                  }] });
                  for (let i = 0; i < 50 && preview.disabled; i++)
                    await new Promise(resolve => setTimeout(resolve, 100));
                  const enabled = !preview.disabled;
                  await browser.storage.local.remove("providerConfigs");
                  for (let i = 0; i < 50 && !preview.disabled; i++)
                    await new Promise(resolve => setTimeout(resolve, 100));
                  done(enabled && preview.disabled);
                })().catch(() => done(false));
            """)
            assert refreshed, "Open sidebar must refresh when providers change"
            post("/url", url=base + "settings.html")
            saved = post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                document.getElementById("name").value = "Fixture";
                document.getElementById("endpoint").value = "http://localhost:11434/v1/chat/completions";
                document.getElementById("model").value = "fixture";
                document.getElementById("settings").requestSubmit();
                (async () => {
                  for (let i = 0; i < 50; i++) {
                        const status = document.getElementById("status");
                        if (status.dataset.state) return done(status.dataset.state);
                    await new Promise(resolve => setTimeout(resolve, 100));
                  }
                  done("");
                })();
            """)
            assert saved == "saved", saved
            post("/url", url=base + "sidebar.html")
            result = post("/execute/async", args=[], script="""
                const done = arguments[arguments.length - 1];
                (async () => {
                  for (let i = 0; i < 50; i++) {
                    const provider = document.querySelector("#provider").value;
                    if (provider.includes("chat/completions")) break;
                    await new Promise(resolve => setTimeout(resolve, 100));
                  }
                  done({provider: document.querySelector("#provider").value,
                        review: document.querySelector("#review").hidden,
                        manage: document.querySelector("#manage").getAttribute("href"),
                        tasks: document.querySelector("#task").options.length});
                })();
            """)
            assert result["provider"] == "http://localhost:11434/v1/chat/completions", result
            assert result["review"] and result["tasks"] == 3 and result["manage"] == "settings.html", result
    print("Sidebar browser checks passed")


if __name__ == "__main__":
    main()
