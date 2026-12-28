"""Local one-shot Scrinium process. No remote listener or document arguments."""

import json
import os
import subprocess
from pathlib import Path


class Failure(Exception):
    """A short local error code that is safe to show through a translated label."""


def binary():
    override = os.getenv("SCRINIUM_WRITER_BIN")
    paths = (
        [Path(override)]
        if override
        else [
            Path.home() / ".local/bin/scrinium-bib",
            Path("/usr/local/bin/scrinium-bib"),
            Path("/usr/bin/scrinium-bib"),
        ]
    )
    for path in paths:
        if path.is_absolute() and path.is_file() and os.access(path, os.X_OK):
            return str(path)
    raise Failure("binary")


def call(request):
    env = {
        k: v
        for k, v in os.environ.items()
        if k
        not in {
            "LD_LIBRARY_PATH",
            "LD_PRELOAD",
            "PYTHONPATH",
            "UNO_PATH",
            "URE_BOOTSTRAP",
        }
    }
    payload = json.dumps(request, ensure_ascii=False).encode()
    try:
        result = subprocess.run(
            [binary(), "--writer"],
            input=payload,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=env,
            check=True,
            timeout=30,
        )
        response = json.loads(result.stdout)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        raise Failure("binary") from exc
    if not isinstance(response, dict):
        raise Failure("binary")
    if "error" in response:
        raise Failure(response["error"])
    return response
