"""Exercise the per-user NSIS installer on a fresh GitHub-hosted Windows runner."""

import argparse
import filecmp
import os
import subprocess
import time
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory

from test_distribution import check_citation_styles, require

NAME = "Scrinium Bib"
KEY = rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{NAME}"


def registered():
    import winreg

    for view in (winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
        try:
            with winreg.OpenKey(
                winreg.HKEY_CURRENT_USER, KEY, 0, winreg.KEY_READ | view
            ):
                return True
        except FileNotFoundError:
            pass
    return False


def exercise(setup, package):
    require(
        os.name == "nt"
        and os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and os.environ.get("RUNNER_ARCH") == "X64",
        "This test requires a disposable GitHub-hosted Windows x64 runner",
    )
    import winreg

    setup = setup.resolve(strict=True)
    folder = Path(os.environ["LOCALAPPDATA"]) / "Programs" / NAME
    shortcut = (
        Path(os.environ["APPDATA"])
        / "Microsoft/Windows/Start Menu/Programs"
        / f"{NAME}.lnk"
    )
    app = folder / "scrinium-bib.exe"
    uninstall = folder / "uninstall.exe"
    source = (package / app.name).resolve(strict=True)
    manifest = Path(__file__).resolve().parents[1] / "dist-workspace.toml"
    version = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]["version"]
    require(not os.path.lexists(folder), "Refusing to replace an existing folder")
    require(not os.path.lexists(shortcut), "Refusing to replace an existing shortcut")
    require(not registered(), "Refusing to modify an existing uninstall key")

    def install():
        subprocess.run([setup, "/S"], check=True, timeout=120)
        filecmp.clear_cache()
        require(
            filecmp.cmp(source, app, shallow=False), "Installed app differs from ZIP"
        )
        require(shortcut.is_file() and shortcut.stat().st_size, "Missing shortcut")
        require(uninstall.is_file(), "Missing uninstaller")
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as key:
            for field, expected in (
                ("DisplayName", NAME),
                ("DisplayVersion", version),
                ("NumericVersion", version.split("-")[0] + ".0"),
                ("UninstallString", f'"{uninstall}"'),
            ):
                require(
                    winreg.QueryValueEx(key, field)[0] == expected, f"Wrong {field}"
                )

    # Refuse a colliding portable installation and allow a clean retry.
    folder.mkdir(parents=True)
    app.write_bytes(b"unrelated")
    rejected = subprocess.run([setup, "/S"], check=False, timeout=60)
    require(rejected.returncode != 0, "Installer overwrote a portable copy")
    require(app.read_bytes() == b"unrelated", "Conflict changed the existing file")
    require(not registered(), "Failed setup left a registration")
    app.unlink()
    install()
    with TemporaryDirectory() as work:
        check_citation_styles(app, Path(work))
    sentinel = folder / "library.sqlite3"
    original = b"Unrelated library data"
    with sentinel.open("xb") as stream:
        stream.write(original)
    install()
    require(sentinel.read_bytes() == original, "Reinstall modified user data")

    # NSIS can delegate removal to a temporary copy and return immediately.
    subprocess.run([uninstall, "/S"], check=True, timeout=60)
    deadline = time.monotonic() + 60
    while any(os.path.lexists(p) for p in (app, uninstall, shortcut)) or registered():
        require(time.monotonic() < deadline, "Uninstall did not remove all components")
        time.sleep(0.2)
    require(sentinel.read_bytes() == original, "Uninstall modified user data")
    print("Windows install, reinstall, launch, uninstall and data retention passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("setup", type=Path)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    exercise(args.setup, args.package)
