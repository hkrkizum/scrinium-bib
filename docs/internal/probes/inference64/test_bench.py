import subprocess
import sys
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

    def test_never_compare_dynamic_int8_in_a_shared_batch(self):
        with self.assertRaises(ValueError):
            bench.profile("int8", 4)
        self.assertEqual(bench.profile("int8", 1), 1)
        self.assertEqual(bench.profile("fp32", 4), 4)

    def test_order_and_compatibility_gate(self):
        a = bench.np.eye(2)
        self.assertEqual(bench.parity(a, a)["min_cos"], 1.0)
        self.assertLess(bench.parity(a, a[::-1])["min_cos"], 0.9999)
        with self.assertRaises(ValueError):
            bench.parity(a, a[:1])

    def test_stalled_startup_reaps_only_the_probe(self):
        with subprocess.Popen(
            [sys.executable, "-c", "import time;time.sleep(2)"], stdout=subprocess.PIPE
        ) as child:
            with self.assertRaises(TimeoutError):
                bench.response_line(child, 0.01)
            self.assertIsNotNone(child.poll())

    def test_rank_agreement_counts_permutations_not_just_sets(self):
        self.assertEqual(
            bench.agreement([[2, 1], [1, 2]], [[1, 2], [1, 2]]),
            {"order": 1, "set": 2, "first": 1},
        )
        with self.assertRaises(ValueError):
            bench.agreement([[1]], [])

    def test_sweep_is_balanced_and_keeps_the_single_reference(self):
        schedule = list(bench.sweep(16))
        self.assertEqual(schedule[0], (1, 1))
        self.assertEqual(schedule[4:8], [(2, n) for n in (16, 8, 4, 1)])
        for width in [1, 4, 8, 16]:
            self.assertEqual([r for r, w in schedule if w == width], [1, 2, 3])
        self.assertEqual(list(bench.sweep(1)), [(r, 1) for r in (1, 2, 3)])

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
