import unittest

import bench


class Workload(unittest.TestCase):
    def test_reject_unrequested_engine(self):
        for ready in [{}, {"ready": True}, {"ready": True, "backend": "other"}]:
            with self.assertRaises(ValueError):
                bench.handshake(ready, "candle")
        bench.handshake({"ready": True, "backend": "candle"}, "candle")

    def test_column_boundaries_and_offsets(self):
        self.assertEqual(list(bench.fragments(" a  b\x0c c")), ["a  b", "c"])
        self.assertEqual([len(s) for s in bench.fragments("a" * 505)], [504, 64])

    def test_scope_and_tail(self):
        self.assertEqual(list(bench.chunks([1, 2, 3], 2)), [[1, 2], [3]])
        with self.assertRaises(ValueError):
            list(bench.chunks([0], 0))

    def test_reject_nan_missing_and_wrong_shape(self):
        for rows in [[], [[float("nan")] * 384], [[1.0]], [[0.0] * 384]]:
            with self.assertRaises(ValueError):
                bench.validate(rows, 1)
        bench.validate([[1.0] + [0.0] * 383], 1)


if __name__ == "__main__":
    unittest.main()
