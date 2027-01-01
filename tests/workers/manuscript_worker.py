#!/usr/bin/env python3
"""Serve a single page or PDF for a known, formatted ODT snapshot."""

import io
import struct
import sys
from pathlib import Path
from zipfile import ZipFile


def check(data):
    with ZipFile(io.BytesIO(data)) as archive:
        content = archive.read("content.xml")
    assert b"Paper" in content and b"[[cite:" not in content


source = sys.stdin.buffer
sink = sys.stdout.buffer
assert sys.argv[1] == "--docx-page-worker"
if sys.argv[2] == "stream":
    check(source.read(int.from_bytes(source.read(4), "little")))
    atlas = struct.pack("<IIffI", 1, 0, 100, 120, 0)
    sink.write(len(atlas).to_bytes(4, "little") + atlas)
    sink.flush()
    assert int.from_bytes(source.read(4), "little") & 0xFFFF == 0
    sink.write(struct.pack("<IIIf", 1, 1, 1, 100) + b"test")
else:
    assert sys.argv[2] == "pdf"
    check(source.read())
    root = Path(__file__).parent
    if root.joinpath("replace").exists():
        root.joinpath("Paper.odt").write_bytes(b"new revision")
    sink.write(b"%PDF-1.7\nPaper\n%%EOF")
