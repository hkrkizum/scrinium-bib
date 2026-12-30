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


def check_interactive_pages():
    # /S deliberately bypasses every dialog. Check the MUI contract separately.
    root = Path(__file__).resolve().parents[1]
    script = (root / "scripts/windows-installer.nsi").read_text(encoding="utf-8")
    require(
        (root / "LICENSE").read_text(encoding="utf-8").startswith("MIT License"),
        "Expected the project MIT license",
    )
    commands = [line.strip() for line in script.splitlines() if line.startswith("!")]
    pages = [
        "!insertmacro MUI_PAGE_WELCOME",
        "!define MUI_LICENSEPAGE_CHECKBOX",
        '!insertmacro MUI_PAGE_LICENSE "LICENSE"',
        "!insertmacro MUI_PAGE_DIRECTORY",
        "!insertmacro MUI_PAGE_INSTFILES",
    ]
    positions = [commands.index(page) for page in pages]
    require(
        positions == sorted(positions),
        "License acceptance must precede directory selection",
    )


def exercise(setup, package):
    check_interactive_pages()
    require(
        os.name == "nt"
        and os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
        and os.environ.get("RUNNER_ARCH") == "X64",
        "This test requires a disposable GitHub-hosted Windows x64 runner",
    )
    import winreg

    from windows_wizard import check_wizard

    setup = setup.resolve(strict=True)
    default = Path(os.environ["LOCALAPPDATA"]) / "Programs" / NAME
    preferences = Path(os.environ["APPDATA"]) / "Scrinium"
    shortcut = (
        Path(os.environ["APPDATA"])
        / "Microsoft/Windows/Start Menu/Programs"
        / f"{NAME}.lnk"
    )
    source = (package / "scrinium-bib.exe").resolve(strict=True)
    manifest = Path(__file__).resolve().parents[1] / "dist-workspace.toml"
    version = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]["version"]
    require(not os.path.lexists(default), "Refusing to replace an existing folder")
    require(not os.path.lexists(shortcut), "Refusing to replace an existing shortcut")
    require(not os.path.lexists(preferences), "Refusing to change existing settings")
    require(not registered(), "Refusing to modify an existing uninstall key")

    check_wizard(setup, default)
    require(
        not os.path.lexists(default), "Wizard unexpectedly created the install folder"
    )
    require(not os.path.lexists(shortcut), "Wizard unexpectedly created a shortcut")
    require(not registered(), "Wizard unexpectedly registered an installation")

    def run_setup(destination=None, reject=False):
        # The final /D= argument consumes the rest of a Windows command line.
        # NSIS requires an unquoted path, even when it contains spaces.
        command = f'"{setup}" /S'
        if destination:
            command += f" /D={destination}"
        result = subprocess.run(command, check=False, timeout=120)
        if reject:
            require(result.returncode != 0, "Installer accepted a conflicting location")
        else:
            require(result.returncode == 0, "Installation failed")

    def verify(folder):
        app = folder / source.name
        uninstall = folder / "uninstall.exe"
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
                ("InstallLocation", str(folder)),
                ("DisplayIcon", str(app)),
                ("UninstallString", f'"{uninstall}"'),
                ("QuietUninstallString", f'"{uninstall}" /S'),
            ):
                require(
                    winreg.QueryValueEx(key, field)[0] == expected, f"Wrong {field}"
                )

    def remove(folder, settings=False):
        uninstall = folder / "uninstall.exe"
        command = [uninstall, "/S"]
        pending = [folder / source.name, uninstall, shortcut]
        if settings:
            command.append("/SETTINGS=remove")
            pending.extend(optional)
        # NSIS can delegate removal to a temporary copy and return immediately.
        subprocess.run(command, check=True, timeout=60)
        deadline = time.monotonic() + 60
        while any(os.path.lexists(p) for p in pending) or registered():
            require(
                time.monotonic() < deadline, "Uninstall did not remove all components"
            )
            time.sleep(0.2)
        for path in protected + ([] if settings else optional):
            require(path.read_bytes() == original, f"Uninstall changed {path.name}")

    original = b"Unrelated user data"
    preferences.mkdir()
    optional = [
        preferences / name for name in ("config.toml", "state.toml", "shortcuts.toml")
    ]
    protected = [
        preferences / name
        for name in (
            "config.toml.before-theme",
            "library.toml",
            "library.sqlite3",
            "paper.pdf",
            "personal.csl",
            "backup.zip",
            "project.qmd",
        )
    ]
    for path in optional + protected:
        path.write_bytes(original)

    # An unrelated portable installation must survive a failed default install.
    default.mkdir(parents=True)
    portable = default / source.name
    portable.write_bytes(original)
    run_setup(reject=True)
    require(portable.read_bytes() == original, "Conflict changed the existing file")
    require(not registered(), "Failed setup left a registration")
    portable.unlink()
    run_setup()
    verify(default)
    with TemporaryDirectory() as work:
        check_citation_styles(portable, Path(work))
    sentinel = default / "library.sqlite3"
    sentinel.write_bytes(original)
    protected.append(sentinel)
    remove(default)

    # Use a non-ASCII path with spaces. Reject a pre-existing uninstaller.
    with TemporaryDirectory() as work:
        custom = Path(work).resolve() / "My Apps" / "\u6587\u732e Scrinium"
        custom.mkdir(parents=True)
        foreign = custom / "uninstall.exe"
        foreign.write_bytes(original)
        run_setup(custom, reject=True)
        require(
            foreign.read_bytes() == original, "Conflict changed existing uninstaller"
        )
        require(not registered(), "Failed custom setup left a registration")
        require(not (custom / source.name).exists(), "Failed custom setup left an app")
        foreign.unlink()
        run_setup(custom)
        verify(custom)
        other = custom / "paper.pdf"
        other.write_bytes(original)
        protected.append(other)
        run_setup(default, reject=True)
        verify(custom)
        run_setup()
        verify(custom)
        require(
            not portable.exists(), "Reinstall created a duplicate in the default folder"
        )
        require(other.read_bytes() == original, "Reinstall modified user data")
        remove(custom, settings=True)
    print(
        "Default and custom installs, upgrade, conflicts and selective cleanup passed"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("setup", type=Path)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    exercise(args.setup, args.package)
