"""Launch a separate Bau session with private profile and cache directories."""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import stat
import subprocess
from tempfile import TemporaryDirectory


@contextmanager
def session(runtime):
    with TemporaryDirectory(prefix="marder-bau-", dir=runtime) as temporary:
        root = Path(temporary)
        profile = root / "profile"
        profile.mkdir(mode=0o700)
        shutil.copyfile(Path(__file__).with_suffix(".js"), profile / "user.js")
        env = dict(os.environ, XDG_CACHE_HOME=str(root / "cache"),
                   MOZ_CRASHREPORTER_DISABLE="1", MOZ_NO_REMOTE="1")
        yield profile, env


def run(binary, runtime):
    with session(runtime) as (profile, env):
        command = [binary, "-no-remote", "-profile", str(profile), "-private-window", "about:blank"]
        with subprocess.Popen(command, env=env) as browser:
            try:
                return browser.wait()
            except KeyboardInterrupt:
                browser.terminate()
                return browser.wait()


def runtime_directory():
    base = os.environ.get("XDG_RUNTIME_DIR")
    if not base or not Path(base).is_absolute():
        raise ValueError("Set a private XDG_RUNTIME_DIR")
    runtime = Path(base)
    info = runtime.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("Expected a private runtime directory owned by this user")
    return runtime


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("browser", type=Path)
    args = parser.parse_args()
    try:
        runtime = runtime_directory()
    except (ValueError, OSError) as error:
        parser.error(str(error))
    return run(args.browser.resolve(strict=True), runtime)


if __name__ == "__main__":
    raise SystemExit(main())
