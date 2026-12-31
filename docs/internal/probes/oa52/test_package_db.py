"""Reject mixtures of corpora and mislabeled matrices before publishing."""

import unittest

from package_db import index_labels, verify_embedding


class EvaluationTests(unittest.TestCase):
    def test_model_dimension_role_and_length(self):
        source = {5: "PMC11"}
        data = bytes(4 * 384)
        verify_embedding(source, 5, "PMC11", "e5-int8", "query", 384, data)
        for changed in [
            (4, "PMC11", "e5-int8", "query", 384, data),
            (5, "PMC12", "e5-int8", "query", 384, data),
            (5, "PMC11", "specter2", "query", 384, data),
            (5, "PMC11", "e5-fp32", "passage", 384, data[:-1]),
        ]:
            with self.assertRaises(ValueError):
                verify_embedding(source, *changed)

    def test_labels_are_scoped_and_distinct(self):
        papers = {"PMC5": (5, "A"), "PMC10": (8, "B")}
        topic = {"id": "topic", "field": "A", "relevant": ["PMC5"]}
        self.assertEqual(index_labels(papers, topic), [("topic", 5)])
        for ids in [[], ["PMC10"], ["PMC99"], ["PMC5", "PMC5"]]:
            with self.assertRaises(ValueError):
                index_labels(papers, topic | {"relevant": ids})
