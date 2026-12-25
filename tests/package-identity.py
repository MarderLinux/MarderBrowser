"""Exercise package identity validation with synthetic package trees."""

import importlib.util
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location(
    "check_identity", Path(__file__).resolve().parents[1] / "settings" / "check-identity.py"
)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def main():
    with TemporaryDirectory() as temp:
        root = Path(temp)
        (root / "marder-browser").touch()
        metadata = root / "application.ini"
        metadata.write_text("[App]\nName=MarderBrowser\nRemotingName=marder-browser\n", encoding="utf-8")
        assert module.check(root, "marder-browser")["name"] == "MarderBrowser"
        for content in (
            "[App]\nName=Firefox\n",
            "[App]\nName=MarderBrowser\n",
            "[App]\nName=MarderBrowser\nRemotingName=firefox\n",
            "[App]\nName=MarderFirefox\n",
            "[App]\nName=\n",
        ):
            metadata.write_text(content, encoding="utf-8")
            try:
                module.check(root, "marder-browser")
            except ValueError:
                continue
            raise AssertionError(f"Accepted invalid identity: {content}")
        for binary in ("../marder-browser", "missing-marder"):
            try:
                module.check(root, binary)
            except ValueError:
                continue
            raise AssertionError(f"Accepted invalid executable: {binary}")
    print("Package identity checks passed")


if __name__ == "__main__":
    main()
