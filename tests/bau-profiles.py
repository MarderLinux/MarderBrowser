"""Verify simultaneous Bau profile directories and cleanup without starting browsers."""

import argparse
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from settings.bau import session


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(dir=args.work.resolve(strict=True)) as temp:
        root = Path(temp)
        normal = root / "normal"
        normal.mkdir()
        (normal / "marker").write_text("normal", encoding="utf-8")
        with session(root) as (first, first_env):
            (first / "marker").write_text("first", encoding="utf-8")
            with session(root) as (second, second_env):
                assert first != second
                assert first_env["XDG_CACHE_HOME"] != second_env["XDG_CACHE_HOME"]
                assert (first / "user.js").read_bytes() == (second / "user.js").read_bytes()
                assert not (second / "marker").exists()
                (second / "marker").write_text("second", encoding="utf-8")
            assert not second.parent.exists()
            assert (first / "marker").read_text(encoding="utf-8") == "first"
        assert not first.parent.exists()
        try:
            with session(root) as (interrupted, _):
                raise RuntimeError("Simulated launcher error")
        except RuntimeError:
            pass
        assert not interrupted.parent.exists()
        assert (normal / "marker").read_text(encoding="utf-8") == "normal"
    print("Bau profile isolation checks passed")


if __name__ == "__main__":
    main()
