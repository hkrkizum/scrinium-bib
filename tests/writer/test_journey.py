"""Offline failures must stop the journey before subsequent writes."""

import unittest
from contextlib import contextmanager

from journey import exercise


def fixture():
    cites = [[1, "(1)"], [2, "(2)"], [3, "(1)"]]
    refs = [[1, "1. Atlas."], [2, "2. Birch."]]
    return [{"citations": cites[:n], "bibliography": refs[:n]} for n in (1, 2, 3)]


class Session:
    def __init__(self):
        self.data = {}
        self.writes = []
        self.saved = False
        self.calls = []

    @contextmanager
    def launch(self, path, reopen):
        self.calls.append("reopen" if reopen else "new")
        yield self
        self.calls.append("close")

    def put(self, mark, value):
        self.writes.append(mark)
        self.data[mark] = value

    def read(self):
        return "\n".join(self.data.values()), dict(self.data)

    def save(self):
        self.saved = True

    def inspect(self, path):
        self.calls.append("inspect")
        return self.read()


class Journey(unittest.TestCase):
    def setUp(self):
        self.host = Session()

    def run_fixture(self, plans, inspect=None):
        exercise(
            plans,
            ["Atlas", "Birch"],
            None,
            self.host.launch,
            inspect or self.host.inspect,
            lambda _: None,
        )

    def test_three_insertions_three_bibliography_writes_and_two_sessions(self):
        self.run_fixture(fixture())
        self.assertEqual(
            self.host.calls, ["new", "close", "inspect", "reopen", "close"]
        )
        self.assertEqual(
            self.host.writes,
            [f"scrinium-cite-{i}" for i in (1, 2, 3)] + ["scrinium-bibliography"] * 3,
        )
        self.assertTrue(self.host.saved)
        self.assertEqual(self.host.read()[0], "(1)\n(2)\n(1)\n1. Atlas.\n2. Birch.")

    def test_r3_duplicate_twin_and_bad_identity_block_launch(self):
        for change in ("extra", "wrong-id", "duplicate-title", "swapped", "bad-number"):
            plans = fixture()
            refs = plans[2]["bibliography"]
            if change == "extra":
                refs.append([3, "3. Atlas."])
            elif change == "wrong-id":
                refs[0][0] = 3
            elif change == "duplicate-title":
                refs[1][1] += " Atlas."
            elif change == "swapped":
                plans[2]["citations"].reverse()
            else:
                plans[2]["citations"][2][1] = "(3)"
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.run_fixture(plans)
        self.assertFalse(self.host.calls)

    def test_duplicate_text_outside_marks_on_first_update_stops_writing(self):
        read = self.host.read

        def corrupted():
            text, marks = read()
            return (text + "\n1. Atlas." if len(self.host.writes) == 5 else text), marks

        self.host.read = corrupted
        with self.assertRaisesRegex(ValueError, "B2.update1"):
            self.run_fixture(fixture())
        self.assertEqual(len(self.host.writes), 5)
        self.assertFalse(self.host.saved)

    def test_identical_citation_text_cannot_hide_swapped_odt_marks(self):
        def swapped(path):
            text, marks = self.host.read()
            a, b, c, bib = marks
            return text, {k: marks[k] for k in (c, b, a, bib)}

        with self.assertRaisesRegex(ValueError, "B3.odt"):
            self.run_fixture(fixture(), swapped)
        self.assertNotIn("reopen", self.host.calls)

    def test_lost_anchor_on_reopen_is_a_failure(self):
        read = self.host.read

        def missing():
            text, marks = read()
            if "reopen" in self.host.calls:
                marks.pop("scrinium-cite-3")
            return text, marks

        self.host.read = missing
        with self.assertRaisesRegex(ValueError, "B3.reopen"):
            self.run_fixture(fixture())
