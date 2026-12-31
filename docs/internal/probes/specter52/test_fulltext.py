import unittest

from compare import Lexical, rank
from fulltext import Index, anchor_metrics, check_pages, group


class PdfBaselineTests(unittest.TestCase):
    def test_posting_list_math_matches_abstract_index(self):
        texts = ["red green red", "green green green blue", "blue", "white"]
        dense = Lexical(texts, 2)
        sparse = Index(texts)
        for q in ("green red red", "blue", "orange"):
            scores = dense.scores("bm25", q)
            expected = rank(scores, range(len(texts)))
            actual = sparse.scores(q)
            self.assertEqual(set(expected), set(actual))
            for i in expected:
                self.assertAlmostEqual(scores[i], actual[i])

    def test_scope_and_group_before_limit(self):
        pages = [(0, 1), (0, 2), (1, 1), (2, 1)]
        self.assertEqual(
            group({0: 8, 1: 9, 2: 6, 3: 10}, pages, {0, 1}, 2), [(0, 2), (1, 1)]
        )
        self.assertEqual(group({0: 8, 1: 8}, pages, {0}), [(0, 1)])

    def test_missing_or_duplicated_page_is_fatal(self):
        counts = {7: 2, 9: 1}
        check_pages(counts, [(7, 1), (7, 2), (9, 1)])
        for pages in ([(7, 1), (9, 1)], [(7, 1), (7, 1), (9, 1)]):
            with self.assertRaises(ValueError):
                check_pages(counts, pages)

    def test_literal_page_recall_separate_from_paper_recall(self):
        hits = [(0, 1), (1, 2)]
        relevant = {0: {2}, 1: {1, 2}}
        result = anchor_metrics(hits, relevant)
        self.assertEqual(result["r10"], 1)
        self.assertEqual(result["located10"], 0.5)
