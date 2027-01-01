"""Checks for the standalone search evaluation. No real library is used."""

import importlib.util
import math
import unittest

from probe import Index, corpus, evaluate, load_cases, tokens, top


class Retrieval(unittest.TestCase):
    def test_nfkc_bigram_and_case(self):
        self.assertEqual(
            tokens("\u7761\u7720\u6642 \uff36O2Max 120"),
            ["\u7761\u7720", "\u7720\u6642", "vo2max", "120"],
        )

    def test_distinct_eligible_works_and_page_ties(self):
        # An out-of-scope document and duplicate pages must not consume slots.
        rows = [(4, 6, 1), (3, 2, 2), (3, 2, 1), (1, 7, 1), (0, 1, 1)]
        self.assertEqual(top(rows, {2, 7}, 2), [(2, 1), (7, 1)])
        self.assertEqual(top(rows, set(), 2), [])
        self.assertEqual(top([(1, 3, 0), (1, 1, 1)], None, 1), [(1, 1)])

    def test_bm25_and_cosine(self):
        index = Index([(1, 0, "sleep"), (2, 0, "sleep sleep nap"), (3, 0, "nap")])
        # Length normalization and TF saturation make "sleep" outrank
        # the longer fragment here. Cosine prefers the exact one too.
        for method in ("bm25", "tfidf"):
            self.assertEqual(index.search("sleep", method), [(1, 0), (2, 0)])
            self.assertEqual(index.search("absent", method), [])
            self.assertEqual(index.search("sleep", method, {2}), [(2, 0)])

    def test_measures_credit_the_right_page_in_the_right_work(self):
        truth = {1: (2, 2), 3: (1, 1)}
        self.assertEqual(evaluate([], truth), (0, 0, 0))
        self.assertEqual(evaluate([(1, 2), (3, 1)], truth), (1, 1, 1))
        self.assertEqual(
            evaluate([(1, 1)], truth), (0.5, 3 / (3 + 1 / math.log2(3)), 0)
        )
        self.assertAlmostEqual(
            evaluate([(3, 1), (1, 2)], truth)[1],
            (1 + 3 / math.log2(3)) / (3 + 1 / math.log2(3)),
        )
        self.assertEqual(
            evaluate([(n, 0) for n in range(10, 20)] + [(1, 2)], truth), (0, 0, 0)
        )

    @unittest.skipUnless(importlib.util.find_spec("sklearn"), "optional LSA")
    def test_projection_does_not_invent_unseen_terms_or_leak_works(self):
        from probe import Lsa

        index = Lsa(list(corpus(100)))
        self.assertEqual(index.search("zzzzunknown"), [])
        self.assertEqual(index.search("memory", set()), [])
        hits = index.search("walking memory", {10, 2})
        self.assertTrue(hits)
        self.assertTrue(all(w in (2, 10) for w, _ in hits))

    def test_report(self):
        from probe import bench

        summary = bench(100, "tfidf")
        self.assertEqual(summary["fragments"], 300)
        self.assertEqual(summary["queries"], 12)
        self.assertEqual(summary["timed_runs"], 120)
        self.assertGreaterEqual(summary["p95_ms"], summary["median_ms"])
        self.assertEqual(summary["groups"]["body"][0], 1)
        self.assertEqual(summary["groups"]["cross"][0], 0)

    def test_same_judgments_at_all_sizes(self):
        small = list(corpus(100))
        large = list(corpus(10000))
        self.assertEqual(len(small), 300)
        self.assertEqual(large[:300], small)
        self.assertEqual(len(large), 30000)
        metadata = Index([row for row in small if row[1] == 0])
        combined = Index(small)
        cases = list(load_cases())
        self.assertEqual(len(cases), 12)
        for group, query, truth in cases:
            self.assertEqual({g for g, _ in truth.values()}, {1, 2})
            for work, (_, page) in truth.items():
                self.assertIn((work, page), {(w, p) for w, p, _ in small})
            if group == "body":
                self.assertTrue(
                    set(truth).isdisjoint(w for w, _ in metadata.search(query, "bm25"))
                )
                self.assertEqual(evaluate(combined.search(query, "bm25"), truth)[2], 1)


if __name__ == "__main__":
    unittest.main()
