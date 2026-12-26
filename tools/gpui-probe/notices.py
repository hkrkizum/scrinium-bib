"""Compile the offline attribution catalog. Never execute crate-supplied code."""

import json
import os
import subprocess
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
PIN = HERE / "pdfium-8179.json"
SUPPLEMENT = json.loads((HERE / "supplemental.json").read_text(encoding="utf-8"))


def pdfium(folder):
    paths = [folder / "LICENSE", *sorted((folder / "licenses").iterdir())]
    return {
        path.relative_to(folder).as_posix(): path.read_text(
            encoding="latin1" if path.name == "freetype.txt" else "utf-8"
        )
        for path in paths
    }


def pinned():
    return json.loads(PIN.read_text(encoding="utf-8"))


def dependencies(graph):
    nodes = {node["id"]: node for node in graph["resolve"]["nodes"]}
    packages = {pkg["id"]: pkg for pkg in graph["packages"]}
    pending = [graph["resolve"]["root"]]
    seen = set()
    while pending:
        key = pending.pop()
        if key in seen:
            continue
        seen.add(key)
        pkg = packages[key]
        if any("proc-macro" in target["kind"] for target in pkg["targets"]):
            continue
        if pkg["source"]:
            yield pkg
        for dep in nodes[key]["deps"]:
            if any(edge["kind"] is None for edge in dep["dep_kinds"]):
                pending.append(dep["pkg"])


def crate_text(pkg):
    root = Path(pkg["manifest_path"]).parent
    paths = {
        path
        for path in root.iterdir()
        if path.name.upper().startswith(
            ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")
        )
        and path.is_file()
    }
    if pkg["license_file"]:
        paths.add(root / pkg["license_file"])
    texts = []
    for path in sorted(paths):
        if path.is_file():
            try:
                text = path.read_text(encoding="utf-8")
            except UnicodeDecodeError:
                text = path.read_text(encoding="latin1")
            if text.strip() and text not in texts:
                texts.append(text)
    if texts:
        return "\n\n".join(texts)
    key = f"{pkg['name']} {pkg['version']}"
    if key not in SUPPLEMENT:
        raise ValueError(
            f"Review missing license for {key} and update supplemental.json"
        )
    record = SUPPLEMENT[key]
    return record["url"] + "\n\n" + record["text"]


def bundled():
    root = HERE.parents[1]
    yield "Scrinium Bib", (root / "LICENSE").read_text(encoding="utf-8")
    yield (
        "CSL - styles and locales",
        (root / "crates/reference-citation/assets/NOTICE.txt").read_text(
            encoding="utf-8"
        ),
    )
    data = pinned()
    yield "PDFium", data.pop("licenses/pdfium.txt")
    yield (
        "PDFium - acknowledgments",
        (
            "PDFium 8179 - https://pdfium.googlesource.com/pdfium/\n"
            "https://github.com/bblanchon/pdfium-binaries\n"
            "This software is based in part on the work of the Independent JPEG Group.\n"
            "This product includes software developed by the FreeType Project (https://www.freetype.org/).\n"
        ),
    )
    for name, text in data.items():
        yield "PDFium - " + name, text


def document():
    header = (
        "Scrinium Bib - redistribution notices\n"
        "For additional Rust dependencies see the in-app OSS licenses or run "
        "scrinium-bib --licenses-json.\n"
        "Documentation: https://github.com/hkrkizum/scrinium-bib/tree/main/docs\n"
    )
    return (
        header + "".join(f"\n=== {title} ===\n\n{text}\n" for title, text in bundled())
    ).encode()


def entries(graph):
    yield from bundled()
    for pkg in sorted(dependencies(graph), key=lambda p: (p["name"], p["version"])):
        yield (
            f"{pkg['name']} {pkg['version']} - {pkg['license'] or 'see license'}",
            crate_text(pkg),
        )


def encode(items):
    titles = set()
    rows = []
    for title, text in items:
        if title in titles or not text.strip():
            raise ValueError("Invalid license record: " + title)
        titles.add(title)
        rows.append({"title": title, "text": text})
    return zlib.compress(json.dumps(rows, ensure_ascii=False).encode("utf-8"), 9)


def generate():
    graph = json.loads(
        subprocess.check_output(
            [
                os.environ["CARGO"],
                "metadata",
                "--locked",
                "--offline",
                "--format-version=1",
                "--features",
                "library",
                "--filter-platform",
                os.environ["TARGET"],
            ],
            cwd=HERE,
        )
    )
    output = Path(os.environ["OUT_DIR"]) / "licenses.z"
    output.write_bytes(encode(entries(graph)))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--document"]:
        Path(sys.argv[2]).write_bytes(document())
    elif sys.argv[1:2] == ["--verify-pdfium"]:
        if pdfium(Path(sys.argv[2])) != pinned():
            sys.exit("Embedded PDFium licenses do not match the verified archive")
    elif sys.argv[1:2] == ["--pin-pdfium"]:
        PIN.write_text(
            json.dumps(pdfium(Path(sys.argv[2])), indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
    else:
        generate()
