"""Serial Linux probes with a fresh child process per sample."""

import argparse
import csv
import json
import os
import subprocess
import sys
from pathlib import Path
from statistics import median
from tempfile import TemporaryFile


def summarize(runs):
    def ms(values):
        return round(median(values) / 1000, 3)

    return {
        "open_ms": ms(r["open_us"] for r in runs),
        "first_ms": ms(r["render_us"][0] for r in runs),
        "open_first_ms": ms(r["open_us"] + r["render_us"][0] for r in runs),
        "warm_ms": ms(value for r in runs for value in r["render_us"][1:]),
        "text_ms": ms(r["text_us"] for r in runs),
        "peak_mib": round(median(r["rss_kib"] for r in runs) / 1024, 2),
    }


def sample(binary, source, width, folder):
    folder.mkdir(parents=True, exist_ok=True)
    with TemporaryFile() as report:
        with subprocess.Popen(
            [binary, source, str(width), "5", folder], stdout=report
        ) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, child.args)
        report.seek(0)
        result = json.load(report)
    result["rss_kib"] = usage.ru_maxrss
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--release", type=Path, default=Path(__file__).parent / "target/release"
    )
    args = parser.parse_args()
    pdfs = sorted(args.corpus.glob("*.pdf"))
    if not pdfs or not sys.platform.startswith("linux"):
        parser.error("Linux and PDF fixtures required")
    writer = None
    for width in (1200, 2400):
        for source in pdfs:
            folder = args.output / str(width) / source.stem
            runs = {"pdfium": [], "hayro": []}
            for repeat in range(6):
                for engine in runs if repeat % 2 == 0 else reversed(runs):
                    binary = args.release / ("probe-" + engine)
                    runs[engine].append(sample(binary, source, width, folder / engine))
            (folder / "runs.json").write_text(json.dumps(runs))
            for engine, results in runs.items():
                row = dict(
                    width=width, case=source.stem, engine=engine, **summarize(results)
                )
                if writer is None:
                    writer = csv.DictWriter(
                        sys.stdout, fieldnames=row, lineterminator="\n"
                    )
                    writer.writeheader()
                writer.writerow(row)
                sys.stdout.flush()


if __name__ == "__main__":
    main()
