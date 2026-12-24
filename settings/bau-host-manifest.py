"""Print the Linux native messaging manifest for the Bau launcher."""

import argparse
import json
from pathlib import PurePosixPath


def manifest(path):
    executable = PurePosixPath(path)
    if not executable.is_absolute() or ".." in executable.parts:
        raise ValueError("Use an absolute installed Linux path without parent components.")
    return {
        "name": "org.marderbrowser.bau",
        "description": "Marder Browser Bau launcher",
        "path": str(executable),
        "type": "stdio",
        "allowed_extensions": ["bau@marderbrowser.org"],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", help="absolute installed path to bau-host.py")
    args = parser.parse_args()
    try:
        print(json.dumps(manifest(args.executable), indent=2))
    except ValueError as error:
        parser.error(str(error))
