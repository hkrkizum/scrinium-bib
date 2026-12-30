"""Verify user-supplied public examples and create Poppler comparison data."""

import hashlib
import json
import subprocess
import sys
from pathlib import Path


def prepare(pdf, checksum, queries):
    if hashlib.sha256(pdf.read_bytes()).hexdigest() != checksum:
        raise ValueError(f"Unexpected input: {pdf}")
    text = subprocess.check_output(
        ["pdftotext", "-enc", "UTF-8", "-raw", "-f", "1", "-l", "1", pdf, "-"]
    )
    pdf.with_suffix(".txt").write_bytes(text)
    pdf.with_suffix(".json").write_text(
        json.dumps({"queries": queries}), encoding="ascii"
    )


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    prepare(
        folder / "joss.pdf",
        "0569cd3d34fd1dcab25b8e39a6c1052280dfc2e71c51b9ae9d80724426fbe5aa",
        [
            "This Python module uses matplotlib",
            "Markov Chain Monte Carlo",
            "scatterplot matrix",
            "10.21105/joss.00024",
            "corner.py",
        ],
    )
    prepare(
        folder / "stat.pdf",
        "05c59a2a1a3ac9778c0ce4f7d62eb28594826bafaebfee7776e10ab3bc539952",
        [
            "\u4eba\u53e3\u63a8\u8a08",
            "12359",
            "\u524d\u5e74\u540c\u6708\u306b\u6bd4\u3079\u6e1b\u5c11",
            "\u65e5\u672c\u4eba\u4eba\u53e3",
        ],
    )
