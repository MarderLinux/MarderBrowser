"""Verify temporary installation of the Bau action in a disposable profile."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
import time
from zipfile import ZipFile

from normal import browser

ROOT = Path(__file__).resolve().parents[1]
ADDON_ID = "bau@marderbrowser.org"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("firefox", "driver", "work"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(dir=args.work.resolve()) as temp:
        root = Path(temp)
        profile = root / "profile"
        profile.mkdir()
        addon = root / "bau.xpi"
        with ZipFile(addon, "w") as archive:
            source = ROOT / "settings" / "bau-addon"
            for path in source.rglob("*"):
                if path.is_file():
                    archive.write(path, path.relative_to(source).as_posix())
        with browser(args.driver.resolve(), args.firefox.resolve(), profile) as post:
            assert post("/moz/addon/install", path=str(addon), temporary=True) == ADDON_ID
            post("/moz/context", context="chrome")
            try:
                for _ in range(50):
                    result = post("/execute/async", args=[ADDON_ID], script="""
                        const [id, done] = arguments;
                        const { AddonManager } = ChromeUtils.importESModule(
                          "resource://gre/modules/AddonManager.sys.mjs");
                        AddonManager.getAddonByID(id).then(
                          addon => done(Boolean(addon?.isActive)),
                          () => done(false));
                    """)
                    if result:
                        break
                    time.sleep(0.1)
                assert result, "Bau action was not active"
            finally:
                post("/moz/context", context="content")
    print("Bau action installation check passed")


if __name__ == "__main__":
    main()
