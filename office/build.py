"""Assemble the reproducible LibreOffice extension using the standard library."""

import argparse
from pathlib import Path
from tempfile import NamedTemporaryFile
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parent


def contents():
    yield "LICENSE", (ROOT.parent / "LICENSE").read_bytes()
    yield "entry.py", (ROOT / "entry.py").read_bytes()
    for name in (
        "description.xml",
        "Addons.xcu",
        "ProtocolHandler.xcu",
        "manifest.xml",
    ):
        path = "META-INF/" + name if name == "manifest.xml" else name
        yield path, (ROOT / "manifest" / name).read_bytes()
    package = "pythonpath/scrinium_writer/"
    modules = {path.name: path.read_bytes() for path in (ROOT / "writer").glob("*.py")}
    modules.setdefault("__init__.py", b"")
    for name, source in sorted(modules.items()):
        yield package + name, source


def build(destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(dir=destination.parent, delete=False) as temp:
        path = Path(temp.name)
    try:
        with ZipFile(path, "w") as archive:
            for name, data in contents():
                # Fixed metadata keeps local paths, mtimes and permissions out.
                member = ZipInfo(name)
                member.create_system = 3
                member.external_attr = 0o100644 << 16
                archive.writestr(member, data, compress_type=ZIP_DEFLATED)
        path.replace(destination)
    finally:
        path.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    build(parser.parse_args().destination)
