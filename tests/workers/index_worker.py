#!/usr/bin/env python3
"""Exercise process selection and both wire protocols without model weights."""

import json
import sys
import time
from pathlib import Path


def frame():
    data = sys.stdin.buffer
    size = int.from_bytes(data.read(4), "little")
    return json.loads(data.read(size))


def respond(value):
    data = json.dumps(value).encode()
    sys.stdout.buffer.write(len(data).to_bytes(4, "little") + data)
    sys.stdout.buffer.flush()


def wait_for_release(root):
    root.joinpath("reading").touch()
    deadline = time.monotonic() + 20
    while root.joinpath("blocked").exists():
        if time.monotonic() >= deadline:
            raise TimeoutError("worker was not released")
        time.sleep(0.02)


root = Path(__file__).parent
if sys.argv[1:] == ["--pdf-render-worker"]:
    assert sys.stdin.buffer.read(frame()).decode() == f"%PDF-1.7\n{root.name}\n%%EOF"
    wait_for_release(root)
    respond({"Ready": 1})
    assert frame() == {"Extract": {"index": 0}}
    respond({"Text": {"index": 0, "text": f"Document {root.name}"}})
else:
    assert sys.argv[1:] == ["--candle-worker"]
    model = json.loads(input())
    assert Path(model["model"]).parent == root
    print(json.dumps({"ready": True, "backend": "candle"}), flush=True)
    if root.name == "stall":
        # A real pipe may fill before the client gets to its response loop.
        sys.stdin.buffer.read(1)
        wait_for_release(root)
        sys.exit(0)
    vector = [1] + [0] * (model["dimension"] - 1)
    for line in sys.stdin:
        texts = json.loads(line)["texts"]
        print(json.dumps({"vectors": [vector] * len(texts)}), flush=True)
