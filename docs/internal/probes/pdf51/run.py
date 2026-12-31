"""Run the PDF measurement test on a temporary, locked copy of reference-pdf."""

import shutil
import subprocess
import tempfile
from pathlib import Path


def main():
    here = Path(__file__).resolve().parent
    source = here.parents[3] / "crates" / "reference-pdf"
    with tempfile.TemporaryDirectory(prefix="research-pdf-") as folder:
        work = Path(folder)
        for path in ("Cargo.toml", "Cargo.lock"):
            shutil.copyfile(source / path, work / path)
        shutil.copytree(source / "src", work / "src")
        shutil.copyfile(here / "probe.rs.in", work / "src" / "probe.rs")
        with (work / "src" / "tests.rs").open("a", encoding="utf-8") as tests:
            tests.write('\ninclude!("probe.rs");\n')
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--lib",
                "--manifest-path",
                work / "Cargo.toml",
                "--",
                "--exact",
                "tests::measure_page_text",
                "--nocapture",
            ],
            check=True,
        )


if __name__ == "__main__":
    main()
