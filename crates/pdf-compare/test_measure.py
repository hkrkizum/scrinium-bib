import unittest

from measure import summarize


class Timing(unittest.TestCase):
    def test_open_and_first_are_paired_before_median(self):
        runs = [
            {"open_us": a, "render_us": [b, 500, 1500], "text_us": 100, "rss_kib": 2048}
            for a, b in [(2000, 1000), (4000, 5000), (500, 8000)]
        ]
        result = summarize(runs)
        self.assertEqual(result["open_ms"], 2)
        self.assertEqual(result["first_ms"], 5)
        self.assertEqual(result["open_first_ms"], 8.5)
        self.assertEqual(result["warm_ms"], 1)
        self.assertEqual(result["peak_mib"], 2)

    def test_no_warm_renders(self):
        with self.assertRaises(ValueError):
            summarize([{"open_us": 0, "render_us": [42], "text_us": 3, "rss_kib": 10}])
