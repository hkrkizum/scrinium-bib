"""Compile the offline attribution catalog. Never execute crate-supplied code."""

import json
import os
import subprocess
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
SUPPLEMENT = json.loads((HERE / "supplemental.json").read_text(encoding="utf-8"))


# These embedded data files have separate licenses from their parent crates.
ASSETS = {
    "hayro-font": ("Foxit standard fonts", "LICENSE_FOXIT"),
    "hayro-cmap": ("Adobe CMaps", "LICENSE.txt"),
    "hayro-interpret": ("ICC profiles", "CGATS_LICENSE.txt"),
    "hayro-jpeg2000": ("ICC profiles", "LICENSE.txt"),
}
PORTS = {
    "hayro-syntax": ("PDF.js", "Apache PDFBox"),
    "hayro-jpeg2000": ("OpenJPEG",),
}


def asset_notices(pkg):
    if pkg["name"] not in ASSETS:
        return
    title, license_file = ASSETS[pkg["name"]]
    assets = Path(pkg["manifest_path"]).parent / "assets"
    texts = []
    for name in ("README.md", license_file):
        text = (assets / name).read_text(encoding="utf-8")
        if not text.strip():
            raise ValueError(f"Empty attribution: {assets / name}")
        texts.append(text)
    yield f"{pkg['name']} {pkg['version']} - {title}", "\n\n".join(texts)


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
        if pkg["source"] or pkg["name"] == "zbus":
            yield pkg
        for dep in nodes[key]["deps"]:
            if any(edge["kind"] is None for edge in dep["dep_kinds"]):
                pending.append(dep["pkg"])


def mpl_source(pkg, root):
    # MPL 2.0 section 3.2(a). Keep the complete source and an upstream
    # download location available to someone with just the executable.
    if (pkg["name"], pkg["version"]) != ("option-ext", "0.2.0"):
        raise ValueError(
            f"Review MPL source distribution for {pkg['name']} {pkg['version']}"
        )
    yield (
        "Original source code under MPL-2.0, included below.\n"
        "Source archive: https://crates.io/api/v1/crates/option-ext/0.2.0/download"
    )
    for filename in ["Cargo.toml.orig", "src/lib.rs", "src/impl.rs"]:
        source = (root / filename).read_text(encoding="utf-8")
        if not source.strip():
            raise ValueError(f"Empty MPL source file: {filename}")
        yield f"--- {filename} ---\n{source}"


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
    if pkg.get("license") == "MPL-2.0":
        if not texts:
            raise ValueError(f"Missing MPL terms for {pkg['name']}")
        texts = [*mpl_source(pkg, root), *texts]
    if texts:
        if pkg["name"] == "hayro-syntax":
            # The transformation code has its own attribution in the source.
            header = (
                (root / "src/transform.rs")
                .read_text(encoding="utf-8")
                .split("\n\n", 1)[0]
            )
            if "Copyright" not in header or "SPDX-License-Identifier:" not in header:
                raise ValueError("Review the hayro-syntax transform attribution")
            texts.insert(0, "src/transform.rs\n" + header)
        return "\n\n".join(texts)
    return supplemental(f"{pkg['name']} {pkg['version']}")


def supplemental(key):
    if key not in SUPPLEMENT:
        raise ValueError(
            f"Review missing license for {key} and update supplemental.json"
        )
    record = SUPPLEMENT[key]
    return record["url"] + "\n\n" + record["text"]


def port_notices(pkg):
    for project in PORTS.get(pkg["name"], ()):
        title = f"{pkg['name']} {pkg['version']} - {project}"
        text = supplemental(title)
        if pkg["name"] == "hayro-syntax":
            # Both ports use the same Apache 2.0 terms shipped with this crate.
            path = Path(pkg["manifest_path"]).parent / "LICENSE-APACHE"
            apache = path.read_text(encoding="utf-8")
            if "END OF TERMS AND CONDITIONS" not in apache:
                raise ValueError(f"Review Apache license: {path}")
            text += "\n\n" + apache
        yield title, text


def bundled():
    root = HERE.parents[1]
    yield "Scrinium Bib", (root / "LICENSE").read_text(encoding="utf-8")
    yield (
        "CSL - styles and locales",
        (root / "crates/reference-citation/assets/NOTICE.txt").read_text(
            encoding="utf-8"
        ),
    )


def combined(*graphs):
    return {pkg["id"]: pkg for graph in graphs for pkg in dependencies(graph)}.values()


def entries(*graphs):
    yield from bundled()
    for pkg in sorted(combined(*graphs), key=lambda p: (p["name"], p["version"])):
        yield (
            f"{pkg['name']} {pkg['version']} - {pkg['license'] or 'see license'}",
            crate_text(pkg),
        )
        yield from asset_notices(pkg)
        yield from port_notices(pkg)


def encode(items):
    titles = set()
    rows = []
    for title, text in items:
        if title in titles or not text.strip():
            raise ValueError("Invalid license record: " + title)
        titles.add(title)
        rows.append({"title": title, "text": text})
    return zlib.compress(json.dumps(rows, ensure_ascii=False).encode("utf-8"), 9)


def metadata(*args):
    return json.loads(
        subprocess.check_output(
            [
                os.environ["CARGO"],
                "metadata",
                "--locked",
                "--offline",
                "--format-version=1",
                *args,
                "--filter-platform",
                os.environ["TARGET"],
            ],
            cwd=HERE,
        )
    )


def generate():
    word = "CARGO_FEATURE_WORD" in os.environ and "windows" in os.environ["TARGET"]
    graphs = [metadata("--features", "word" if word else "library")]
    if word:
        graphs.append(
            metadata("--manifest-path", "../../crates/reference-word-ffi/Cargo.toml")
        )
    output = Path(os.environ["OUT_DIR"]) / "licenses.z"
    output.write_bytes(encode(entries(*graphs)))


if __name__ == "__main__":
    generate()
