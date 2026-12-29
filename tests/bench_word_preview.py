"""Measure WordCraft's page worker on synthetic drafts; excludes UI and CSL."""

import argparse
import json
import struct
import subprocess
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from time import perf_counter

from test_odt_drafts import odt
from test_word_drafts import write_draft


def draft(path, count):
    # Keep the text per page fixed across machines. Page markers allow a
    # comparison with the full layout even when fonts wrap differently.
    native_odt = path.suffix == ".odt"
    paragraphs = []
    for page in range(1, count + 1):
        if page > 1:
            paragraphs.append(
                f'<text:p text:style-name="Next">Section {page}</text:p>'
                if native_odt
                else f"<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>"
                f"Section {page}</w:t></w:r></w:p>"
            )
        for n in range(6):
            line = (
                f"Example paragraph {page}.{n + 1}. "
                "Repeat the experiment at different scales. "
                f"&#21407;&#31295;&#12398;&#30906;&#35469; ({page})."
            )
            paragraphs.append(
                f"<text:p>{line}</text:p>"
                if native_odt
                else f"<w:p><w:r><w:t>{line}</w:t></w:r></w:p>"
            )
    if native_odt:
        return odt(extra="".join(paragraphs))
    write_draft(path, extra="".join(paragraphs))
    return path.read_bytes()


def memory(pid):
    """Linux process RSS, including executable mappings. RssAnon excludes them."""
    fields = {
        "VmHWM:": "worker_peak_mib",
        "VmRSS:": "worker_rss_mib",
        "RssAnon:": "worker_anon_mib",
    }
    result = dict.fromkeys(fields.values())
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            name, *rest = line.split()
            if name in fields:
                result[fields[name]] = round(int(rest[0]) / 1024, 2)
    except OSError:
        pass
    return result


def measure(binary, source, compact):
    start = perf_counter()
    with subprocess.Popen(
        [binary, "--docx-page-worker", "stream"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as worker:
        try:
            worker.stdin.write(struct.pack("<I", len(source)))
            worker.stdin.write(source)
            worker.stdin.flush()
            (size,) = struct.unpack("<I", worker.stdout.read(4))
            if not 0 < size <= 32 * 1024 * 1024:
                raise ValueError("Unsafe map size")
            (count,) = struct.unpack_from("<I", worker.stdout.read(size))
            layout = perf_counter() - start
            samples = []
            for index in [0, 1, count - 1, count // 2, 0]:
                before = perf_counter()
                worker.stdin.write(struct.pack("<I", index | (int(compact) << 31)))
                worker.stdin.flush()
                total, width, height, _ = struct.unpack("<IIIf", worker.stdout.read(16))
                if total != count or not (0 < width <= 3072 and 0 < height <= 3072):
                    raise ValueError("Mismatched page")
                length = width * height * 4
                if len(worker.stdout.read(length)) != length:
                    raise ValueError("Short raster")
                samples.append(perf_counter() - before)
            rss = memory(worker.pid)
            worker.stdin.close()
            if worker.wait(timeout=5) != 0:
                raise RuntimeError("WordCraft exited abnormally")
        finally:
            if worker.poll() is None:
                worker.kill()
    return {
        "pages": count,
        "compact": compact,
        "layout_map_ms": round(layout * 1000, 1),
        "first_page_ms": round((layout + samples[0]) * 1000, 1),
        "page_turn_median_ms": round(median(samples[1:]) * 1000, 1),
        "map_bytes": size,
        **rss,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--full-resolution", action="store_true")
    parser.add_argument("--odt", action="store_true", help="Measure ODT pages")
    args = parser.parse_args()
    suffix = "odt" if args.odt else "docx"
    with TemporaryDirectory() as temp:
        for count in [10, 100]:
            source = draft(Path(temp) / f"bench-{count}.{suffix}", count)
            result = measure(
                args.binary.resolve(strict=True), source, not args.full_resolution
            )
            if count != result["pages"]:
                raise ValueError("The test fixture overflowed the requested page count")
            print(json.dumps({"format": suffix, **result}), flush=True)


if __name__ == "__main__":
    main()
