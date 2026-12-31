import math
import unittest

import numpy as np

import compare


class RankingTests(unittest.TestCase):
    def test_same_field_and_other_work_filters_before_truncation(self):
        scores = np.array([8.0, 7.0, 3.0, 4.0, 4.0, 2.0])
        # 0 is the seed, 1 is from outside the candidate pool.
        self.assertEqual(compare.rank(scores, [2, 3, 4, 5], 3), [3, 4, 2])

    def test_l2_prefers_closer_vector_not_high_norm(self):
        vectors = np.array([[1.0, 1.0], [100.0, 0.0], [1.0, 0.1]])
        query = np.array([1.0, 0.0])
        self.assertEqual(
            compare.rank(compare.euclidean(vectors, query), range(3)), [2, 0, 1]
        )

    def test_out_of_vocabulary_never_backfills_random_results(self):
        index = compare.Lexical(["red green", "green blue", "yellow"], dimensions=2)
        for method in ("bm25", "tfidf", "lsa"):
            scores = index.scores(method, "orange")
            self.assertEqual(compare.rank(scores, range(3)), [])
        self.assertEqual(compare.rank(index.scores("bm25", "blue"), range(3)), [1])

    def test_dcg_and_recall_use_all_eligible_relevant_papers(self):
        report = compare.metrics([1, 2], {2, 3})
        self.assertEqual(report["r10"], 0.5)
        self.assertAlmostEqual(report["ndcg10"], 1 / (math.log2(3) + 1))
        self.assertEqual(report["hit1"], 0)
        self.assertEqual(compare.metrics([], {2})["r10"], 0)
        self.assertEqual(
            compare.metrics([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10], {10})["r10"], 0
        )
        with self.assertRaises(ValueError):
            compare.metrics([2], set())

    def test_fusion_preserves_one_valid_ranking(self):
        self.assertEqual(compare.fuse([], [3, 1, 2]), [3, 1, 2])
        self.assertEqual(compare.fuse([3, 2, 4], [4, 2, 1])[0], 4)

    def test_labels_exclude_seed_and_join_overlapping_topics(self):
        self.assertEqual(compare.neighbors([{1, 2, 3}, {3, 4}])[3], {1, 2, 4})

    def test_rejects_changed_source_or_wrong_dimensions(self):
        row = {
            "input_sha256": compare.digest("source"),
            "dimensions": 3,
            "vector": np.ones(3, dtype="<f4").tobytes(),
        }
        self.assertAlmostEqual(sum(compare.vector(row, "source", 3)), 3)
        with self.assertRaises(ValueError):
            compare.vector(row, "edited", 3)
        with self.assertRaises(ValueError):
            compare.vector(row, "source", 4)


class TaskTests(unittest.TestCase):
    def test_descriptor_graph_drops_generic_or_common_terms(self):
        labels = [{"humans", "echo"}, {"humans", "echo"}, {"humans"}, {"humans"}]
        self.assertEqual(compare.descriptor_groups(labels, range(4)), [{0, 1}])
        self.assertEqual(compare.descriptor_groups(labels, [0, 2, 3]), [])

    def test_queries_scope_must_match_label_field(self):
        papers = [{"pmcid": "P", "field": "left"}, {"pmcid": "Q", "field": "right"}]
        topic = {
            "id": "topic",
            "field": "left",
            "relevant": ["P", "Q"],
            "en": "hello",
            "ja": "hey",
        }
        with self.assertRaisesRegex(ValueError, "field"):
            compare.judgments(papers, [topic])

    def test_query_and_candidate_roles_are_different(self):
        dense = {
            ("specter2", "document"): np.array([[2.0, 1.0], [1.0, 2.0]]),
            ("e5-int8", "query"): np.eye(2),
            ("e5-int8", "passage"): np.eye(2)[::-1],
        }
        search = compare.Index(
            ["one", "two"],
            dense,
            {
                ("id", "en", "e5-int8"): np.array([1.0, 0.0]),
                ("id", "en", "specter2"): np.array([2.0, 1.0]),
            },
        )
        self.assertEqual(compare.rank(search.score("e5-int8", 0), range(2))[0], 0)
        self.assertEqual(
            compare.rank(search.score("e5-int8", ("id", "en", "one")), range(2))[0], 1
        )
        self.assertEqual(
            compare.rank(search.score("specter2", ("id", "en", "one")), range(2))[0], 0
        )

    def test_record_all_ranker_costs_and_keep_fusion_separate(self):
        from collections import defaultdict
        from unittest.mock import Mock

        index = compare.Index.__new__(compare.Index)
        index.score = Mock(return_value=np.array([1, 0, 2]))
        timing = defaultdict(list)
        result = index.search(0, {1, 2}, timing)
        self.assertEqual(set(result), set(timing))
        for measures in timing.values():
            wall, cpu = measures[0]
            self.assertGreaterEqual(wall, 0)
            self.assertGreaterEqual(cpu, 0)

    def test_repeated_vectors_must_match_and_be_complete(self):
        rows = [("id", "en", "model", "question", "source", 3, b"values")]
        self.assertEqual(compare.confirm_repeat(rows, list(rows), 1), 1)
        with self.assertRaises(ValueError):
            compare.confirm_repeat(rows, [], 1)
        with self.assertRaises(ValueError):
            compare.confirm_repeat(rows, [(*rows[0][:-1], b"other")], 1)

    def test_extended_rankers_fuse_each_model_without_changing_baseline(self):
        from collections import defaultdict
        from unittest.mock import Mock

        index = compare.Index.__new__(compare.Index)
        index.score = Mock(
            side_effect=lambda model, seed: (
                np.array([0.0, 1.0]) if model == "bm25" else np.array([1.0, 0.0])
            )
        )
        original = index.search(0, range(2), defaultdict(list))
        extended = index.search(0, range(2), defaultdict(list), extended=True)
        self.assertEqual(len(original), 8)
        self.assertEqual(len(extended), 13)
        self.assertEqual(original, {m: extended[m] for m in original})
        for m in ("e5-fp32", "e5-base-int8", "e5-base-fp32"):
            self.assertEqual(
                extended["rrf-" + m], compare.fuse(extended["bm25"], extended[m])
            )

    def test_saved_measurements_preserve_each_baseline_and_question_digest(self):
        import json
        from pathlib import Path

        reference = json.loads(Path(__file__).with_name("results.json").read_text())
        actual = json.loads(Path(__file__).with_name("e5-results.json").read_text())
        self.assertEqual(actual["corpus_sha256"], reference["corpus_sha256"])
        for task, baseline in reference["tasks"].items():
            for method, expected in baseline.items():
                self.assertEqual(actual["tasks"][task][method], expected)
            self.assertEqual(len(actual["tasks"][task]), len(baseline) + 5)
        for run in actual["base_runs"].values():
            self.assertEqual(
                run["short_en"]["topics_sha256"],
                compare.digest(compare.TOPICS.read_text(encoding="utf-8")),
            )
