import unittest

from gaps import boundaries, infer


class Gaps(unittest.TestCase):
    def test_gap_and_return_to_left_margin(self):
        boxes = [["A", 5, 1, 10, 11], ["B", 15, 1, 20, 11], ["C", 0, 21, 5, 31]]
        self.assertEqual(infer("ABC", boxes, 0.35), "A B\nC")
        self.assertEqual(infer("A BC", boxes, 0.55), "A B\nC")

    def test_ligature_and_non_latin_text(self):
        glyph = ["f", 1, 1, 4, 11]
        boxes = [glyph, glyph, ["\u672c", 11, 1, 19, 11]]
        self.assertEqual(infer("ff\u672c", boxes, 0.35), "ff\u672c")
        self.assertEqual(infer("", [], 0.35), "")

    def test_cannot_align_text_and_boxes(self):
        with self.assertRaises(ValueError):
            infer("a", [], 0.35)

    def test_count_boundaries_without_leading_or_trailing_gaps(self):
        self.assertEqual(boundaries("  one  two\nthree\n"), {3, 6})
