"""Verify package staging with a local, pinned uBlock Origin XPI."""

import argparse
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from settings.stage import ADDON, VERSION, stage


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("xpi", type=Path)
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(dir=args.work.resolve()) as temp:
        root = Path(temp)
        runtime = root / "runtime"
        stage(runtime, args.xpi, runtime)
        distribution = runtime / "distribution"
        policy = json.loads((distribution / "policies.json").read_text(encoding="utf-8"))
        installs = policy["policies"]["Extensions"]["Install"]
        assert installs == [(distribution / f"ublock_origin-{VERSION}.xpi").as_uri()]
        assert policy["policies"]["Homepage"]["URL"] == (distribution / "start.html").as_uri()
        assert (distribution / "start.html").is_file() and (distribution / "marder.svg").is_file()
        assert "Locked" not in policy["policies"]["Extensions"]
        assert "installation_mode" not in policy["policies"]["ExtensionSettings"][ADDON]
        assert (runtime / "defaults" / "pref" / "marder.js").is_file()
        try:
            stage(runtime, args.xpi, runtime)
        except FileExistsError:
            pass
        else:
            raise AssertionError("Existing staging files were overwritten")
        bad = root / "invalid.xpi"
        bad.write_bytes(b"invalid")
        try:
            stage(root / "bad-runtime", bad)
        except ValueError:
            pass
        else:
            raise AssertionError("Invalid XPI was accepted")
        assert not (root / "bad-runtime").exists()
    print("Package staging checks passed")


if __name__ == "__main__":
    main()
