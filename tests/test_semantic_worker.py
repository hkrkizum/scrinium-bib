"""Test the embedded, isolated model worker without requiring a download."""

import hashlib
import json
import math
import os
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

WORKER = Path(__file__).resolve().parents[1] / "crates/reference-runtime/embedding.py"


def run_worker(*lines, isolated=False):
    flags = ["-S"] if isolated else []
    command = [sys.executable, "-I", *flags, "-c", WORKER.read_text("utf-8")]
    result = subprocess.run(
        command,
        input="".join(json.dumps(item) + "\n" for item in lines),
        text=True,
        capture_output=True,
        timeout=60,
        check=True,
    )
    return [json.loads(line) for line in result.stdout.splitlines()]


def field(tag, data):
    # The tests need only single-byte tags and short messages.
    if isinstance(data, int):
        return bytes([tag * 8, data])
    return bytes([tag * 8 + 2, len(data)]) + data


def graph(operator=b"MatMul", dtype=1, extra=b"", initializer=b""):
    node = field(4, operator) + extra
    tensor = field(2, dtype) + initializer
    return field(7, field(1, node) + field(5, tensor))


class WorkerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.worker = SimpleNamespace(**runpy.run_path(str(WORKER)))

    def test_precision_is_checked_on_graph_and_weights_not_metadata(self):
        note = field(6, b"MatMulInteger")
        self.worker.check_graph(note + graph(), "fp32")
        self.worker.check_graph(graph(b"MatMulInteger", 3), "int8")
        with self.assertRaises(ValueError):
            self.worker.check_graph(note + graph(), "int8")
        with self.assertRaises(ValueError):
            self.worker.check_graph(graph(b"MatMulInteger", 3), "fp32")
        with self.assertRaises(ValueError):
            self.worker.check_graph(graph(dtype=10), "fp32")

    def test_rejects_external_tensors_graphs_and_extensions(self):
        external = field(13, field(1, b"location") + field(2, b"outside"))
        for model in [
            graph(initializer=external),
            graph(4),
            graph(initializer=field(14, 1)),
            graph(extra=field(7, b"plugins")),
            graph(extra=field(5, field(6, b"subgraph"))),
            graph(extra=field(5, field(5, external))),
            graph()[:-1],
            b"\xff" * 40,
            b"",
        ]:
            with self.subTest(model=model), self.assertRaises(ValueError):
                self.worker.check_graph(model, "fp32")

    def test_rejects_non_finite_missing_and_invalid_vectors(self):
        for vector in [[0, 0], [0, math.nan], [math.inf, 1], [0, 0, 1]]:
            with self.subTest(vector=vector), self.assertRaises(ValueError):
                self.worker.normalize(vector, 2)
        self.assertEqual(self.worker.normalize([3, 4], 2), [0.6, 0.8])

    def test_digest_is_bound_to_the_bytes_used_for_inference(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "weights.onnx"
            blob = b"data"
            digest = hashlib.sha256(blob).hexdigest()
            path.write_bytes(blob)
            self.assertEqual(self.worker.verified(path, digest), blob)
            path.write_bytes(b"mismatch")
            with self.assertRaises(ValueError):
                self.worker.verified(path, digest)

    def test_bad_requests_do_not_echo_paths_or_paper_text(self):
        response = run_worker(
            {"model": "/sensitive"}, {"texts": ["sensitive"]}, isolated=True
        )
        self.assertEqual(len(response), 1)
        self.assertIn("error", response[0])
        self.assertNotIn("sensitive", response[0]["error"])

    @unittest.skipUnless(os.getenv("SCRINIUM_TEST_ONNX_DIR"), "requires local E5 files")
    def test_offline_int8_session_handles_repeated_queries_and_different_lengths(self):
        folder = Path(os.environ["SCRINIUM_TEST_ONNX_DIR"])
        options = {
            "model": str(folder / "model.onnx"),
            "tokenizer": str(folder / "tokenizer.json"),
            "dimension": 384,
            "max_length": 512,
            "pooling": "mean",
            "threads": 1,
            "batch": 2,
            "precision": "int8",
            "model_sha256": "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
            "tokenizer_sha256": "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
        }
        texts = [
            "query: \u7761\u7720\u3068\u8a18\u61b6",
            "passage: effects of sleep quality on memory consolidation",
        ]
        first, a, b, error = run_worker(
            options, {"texts": texts}, {"texts": texts}, {"texts": []}
        )
        self.assertTrue(first["ready"])
        self.assertIn("peak_mib", first)
        self.assertEqual(a, b)
        self.assertEqual(len(a["vectors"]), 2)
        for vector in a["vectors"]:
            self.assertEqual(len(vector), 384)
            self.assertAlmostEqual(math.hypot(*vector), 1)
        self.assertIn("error", error)


if __name__ == "__main__":
    unittest.main()
