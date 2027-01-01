"""Private ONNX parser and vector contracts of the optional Python backend."""

import hashlib
import math
import runpy
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

WORKER = Path(__file__).resolve().parents[2] / "crates/reference-runtime/embedding.py"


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


if __name__ == "__main__":
    unittest.main()
