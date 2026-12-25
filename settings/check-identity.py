"""Check the public identity of an unpacked browser package."""

import argparse
import configparser
from pathlib import Path
import sys


def check(runtime, binary):
    if Path(binary).name != binary or not binary:
        raise ValueError("The executable must be a file name")
    if not (runtime / binary).is_file():
        raise ValueError(f"Missing executable: {binary}")
    metadata = configparser.ConfigParser(interpolation=None)
    with (runtime / "application.ini").open(encoding="utf-8") as source:
        metadata.read_file(source)
    name = metadata.get("App", "Name", fallback="").strip()
    if not name:
        raise ValueError("Missing application name")
    identity = {"executable": binary, "name": name}
    remoting = metadata.get("App", "RemotingName", fallback="").strip()
    if not remoting:
        raise ValueError("Missing remoting name")
    identity["remoting name"] = remoting
    for field, value in identity.items():
        if "marder" not in value.casefold() or any(
            brand in value.casefold() for brand in ("firefox", "brave", "mullvad", "tor browser")
        ):
            raise ValueError(f"Unexpected {field}: {value}")
    return identity


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", type=Path)
    parser.add_argument("binary", help="Installed executable file name")
    args = parser.parse_args()
    try:
        identity = check(args.runtime, args.binary)
    except (OSError, ValueError, configparser.Error) as error:
        print(error, file=sys.stderr)
        return 1
    for field, value in identity.items():
        print(f"{field}: {value}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
