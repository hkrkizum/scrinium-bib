"""Compare unpadded IDs row by row, without preserving any input texts."""

import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
import tempfile

from tokenizers import Tokenizer

import bench


def check(db, root):
    queries, papers, passages, _ = bench.inputs(db)
    tok = Tokenizer.from_file(str(root / "tokenizer.json"))
    tok.no_padding()
    tok.enable_truncation(max_length=512)
    digest = hashlib.sha256()
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "inputs.jsonl"
        with path.open("wb") as target:
            for text in itertools.chain(queries, papers, *passages):
                ids = tok.encode(text, add_special_tokens=True).ids
                line = json.dumps([text, ids], ensure_ascii=False).encode() + b"\n"
                target.write(line)
                digest.update(line)
        print("Fixture SHA-256", digest.hexdigest(), flush=True)
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--manifest-path",
                bench.HERE.parents[1] / "crates/inference-compare/Cargo.toml",
                "matches_all_python_ids",
                "--",
                "--ignored",
                "--nocapture",
            ],
            env=dict(os.environ, TOKEN_FIXTURE=str(path), E5_DIR=str(root)),
            check=True,
        )


if __name__ == "__main__":
    check(Path(os.environ["OA_DB"]), Path(os.environ["E5_DIR"]).resolve())
