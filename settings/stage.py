"""Prepare the normal-mode files in a clean browser package tree."""

import argparse
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from urllib.parse import urlsplit
from zipfile import ZipFile

SETTINGS = Path(__file__).parent
BRANDING = SETTINGS.parent / "branding"
ADDON = "uBlock0@raymondhill.net"
VERSION = "1.78.2"
SHA256 = "8e2ab7a53250b3543318fe5bf98c5017333296b5d24d6070add67142818d10fe"


def stage(root, xpi, prefix=None):
    data = xpi.read_bytes()
    if sha256(data).hexdigest() != SHA256:
        raise ValueError("Unexpected uBlock Origin SHA-256")
    with ZipFile(BytesIO(data)) as archive:
        manifest = json.loads(archive.read("manifest.json"))
        if (manifest["browser_specific_settings"]["gecko"]["id"] != ADDON
                or manifest["version"] != VERSION):
            raise ValueError("Unexpected add-on ID or version")

    config = json.loads((SETTINGS / "policies.json").read_text(encoding="utf-8"))
    installs = config["policies"]["Extensions"]["Install"]
    name = Path(urlsplit(installs[0]).path).name
    if name != f"ublock_origin-{VERSION}.xpi":
        raise ValueError("Policy and package version differ")
    if prefix is not None:
        installs[0] = (prefix / "distribution" / name).as_uri()
        config["policies"]["Homepage"]["URL"] = (prefix / "distribution" / "start.html").as_uri()

    distribution = root / "distribution"
    defaults = root / "defaults" / "pref"
    files = {
        distribution / name: data,
        distribution / "start.html": (BRANDING / "start.html").read_bytes(),
        distribution / "marder.svg": (BRANDING / "marder.svg").read_bytes(),
        defaults / "marder.js": (SETTINGS / "marder.js").read_bytes(),
        distribution / "policies.json": (json.dumps(config, indent=2) + "\n").encode(),
    }
    for path in files:
        if path.exists():
            raise FileExistsError(path)
    for path, content in files.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as target:
            target.write(content)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="directory containing the browser binary")
    parser.add_argument("xpi", type=Path, help="verified version from Mozilla Add-ons")
    parser.add_argument("--prefix", type=Path, help="absolute runtime directory")
    args = parser.parse_args()
    stage(args.root, args.xpi, args.prefix)
