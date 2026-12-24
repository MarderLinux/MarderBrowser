"""Print the Linux native messaging manifest for an installed bridge."""

import argparse
import json
from pathlib import PurePosixPath


def manifest(path):
    executable = PurePosixPath(path)
    if not executable.is_absolute() or ".." in executable.parts:
        raise ValueError("Use an absolute installed Linux path without parent components.")
    return {
        "name": "org.marderbrowser.keyring",
        "description": "Marder Browser provider keyring",
        "path": str(executable),
        "type": "stdio",
        "allowed_extensions": ["helper@marderbrowser.org"],
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", help="absolute installed path to keyring.py")
    args = parser.parse_args()
    try:
        print(json.dumps(manifest(args.executable), indent=2))
    except ValueError as error:
        parser.error(str(error))
