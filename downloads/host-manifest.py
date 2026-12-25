#!/usr/bin/python3
"""Print the Linux native messaging manifest for fast downloads."""

import argparse
import json
from pathlib import PurePosixPath


def manifest(path):
    executable = PurePosixPath(path)
    if not executable.is_absolute() or ".." in executable.parts:
        raise ValueError("Use an absolute installed Linux path")
    return {
        "name": "org.marderbrowser.downloads",
        "description": "Marder Browser fast downloads",
        "path": str(executable),
        "type": "stdio",
        "allowed_extensions": ["downloads@marderbrowser.org"],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable")
    args = parser.parse_args()
    try:
        print(json.dumps(manifest(args.executable), indent=2))
    except ValueError as error:
        parser.error(str(error))
