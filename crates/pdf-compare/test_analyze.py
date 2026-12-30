import unittest

import analyze


class AccuracyTests(unittest.TestCase):
    def test_line_breaks_matter_for_search_and_copy(self):
        metrics = analyze.text_metrics(
            "One two\nThree", "One  \t twoThree", ["oNE two", "two Three"]
        )
        self.assertEqual(metrics["hits"], 1)
        self.assertEqual(metrics["queries"], 2)
        self.assertTrue(metrics["chars_match"])
        self.assertFalse(metrics["text_match"])
        self.assertEqual(metrics["lines"], 1)

    def test_realign_after_a_missing_box(self):
        first = ["a", 0, 0, 2, 2]
        second = ["b", 1, 2, 5, 4]
        moved = ["b", 5, 6, 7, 8]
        metrics = analyze.box_metrics("a b", [moved], [first, second])
        self.assertEqual(metrics["missing_boxes"], 1)
        self.assertEqual(metrics["compared_boxes"], 1)
        self.assertEqual(metrics["mean_center_px"], 5)

    def test_scan_has_no_positions(self):
        metrics = analyze.box_metrics("", [], [])
        self.assertEqual(metrics["missing_boxes"], 0)
        self.assertIsNone(metrics["mean_center_px"])

    def test_common_foreground_includes_faint_color_and_omissions(self):
        reference = bytes([255, 255, 255, 0, 0, 0, 245, 255, 255])
        frames = [bytes([255, 244, 255, 255, 255, 255, 255, 255, 255]), reference]
        pixels, errors = analyze.raster_metrics(reference, frames)
        self.assertEqual(pixels, 2)
        self.assertAlmostEqual(errors[0], (11 + 255 * 3) / 6)
        self.assertEqual(errors[1], 0)

    def test_incomplete_frame_is_rejected(self):
        with self.assertRaises(ValueError):
            analyze.raster_metrics(bytes(6), [bytes(3)])


if __name__ == "__main__":
    unittest.main()
