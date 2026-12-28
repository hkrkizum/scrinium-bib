"""Run B1-B3 against deterministic observations, never an installed copy of Office."""

import unittest
from pathlib import Path
from unittest.mock import MagicMock, Mock

from word_e2e.journey import exercise


def state(tags, **overrides):
    return {"status": "PASS", "tags": list(tags), **overrides}


def session(pid):
    word = MagicMock()
    word.__enter__.return_value = word
    word.info.return_value = {"pid": pid, "started": pid + 10}
    word.read.side_effect = lambda expected, _: state(expected)
    return word


class Journey(unittest.TestCase):
    def setUp(self):
        self.first, self.second = session(28), session(32)
        self.launch = Mock(side_effect=[self.first, self.second])
        self.inspect = Mock(return_value=state("ABA"))
        self.path = Path("synthetic.docx")
        self.events = []

    def run_case(self):
        exercise(self.path, self.launch, self.inspect, self.events.append)

    def test_orders_real_actions_and_closes_before_inspecting(self):
        calls = Mock()
        for obj, name in [
            (self.first, "first"),
            (self.second, "second"),
            (self.inspect, "inspect"),
        ]:
            calls.attach_mock(obj, name)
        self.run_case()
        self.assertEqual(
            [c.args for c in self.launch.call_args_list],
            [(self.path, False), (self.path, True)],
        )
        self.assertEqual(
            [c.args for c in self.first.act.call_args_list],
            [("A", 1), ("B", 2), ("A", 3), ("insert", 4), ("update", 1), ("update", 1)],
        )
        self.assertEqual(
            [c.args for c in self.first.read.call_args_list],
            [
                ("", False),
                ("A", False),
                ("AB", False),
                ("ABA", False),
                ("ABA", True),
                ("ABA", True),
                ("ABA", True),
            ],
        )
        self.second.act.assert_not_called()
        self.second.read.assert_called_once_with("ABA", True)
        self.inspect.assert_called_once_with(self.path)
        names = [c[0] for c in calls.mock_calls]
        self.assertLess(names.index("first.save"), names.index("first.__exit__"))
        self.assertLess(names.index("first.__exit__"), names.index("inspect"))
        self.assertLess(names.index("inspect"), names.index("second.__enter__"))
        self.assertEqual(self.events[-1]["stage"], "B3.reopened")
        self.assertEqual(self.events[-1]["result"]["tags"], list("ABA"))

    def test_duplicate_at_first_update_stops_before_second_update(self):
        self.first.read.side_effect = [
            state(tags) for tags in ("", "A", "AB", "ABA", "ABA")
        ] + [state("ABA", status="FAIL")]
        with self.assertRaisesRegex(RuntimeError, "B2.update1"):
            self.run_case()
        self.assertEqual(self.first.act.call_count, 5)
        self.first.__exit__.assert_called_once()
        self.first.save.assert_not_called()
        self.assertEqual(self.events[-1]["result"]["status"], "FAIL")

    def test_lost_write_ack_never_replays(self):
        self.first.act.side_effect = TimeoutError("W09")
        with self.assertRaises(TimeoutError):
            self.run_case()
        self.first.act.assert_called_once_with("A", 1)
        self.first.__exit__.assert_called_once()
        self.assertEqual(self.events[-1], {"stage": "B1.cite1"})

    def test_same_titles_with_different_source_tags_cannot_pass(self):
        for bad_stage in ("B1.cite2", "B2.update2", "B3.saved", "B3.reopened"):
            with self.subTest(bad_stage):

                def read(expected, _, bad_stage=bad_stage):
                    return state(
                        expected.replace("A", "X")
                        if self.events[-1]["stage"] == bad_stage
                        else expected
                    )

                self.setUp()
                self.first.read.side_effect = self.second.read.side_effect = read
                self.inspect.side_effect = lambda _: read("ABA", True)
                with self.assertRaisesRegex(RuntimeError, bad_stage):
                    self.run_case()

    def test_saved_failure_is_fatal_and_same_word_process_is_not_a_restart(self):
        self.inspect.return_value = state("ABA", status="FAIL")
        with self.assertRaisesRegex(RuntimeError, "B3.saved"):
            self.run_case()
        self.second.__enter__.assert_not_called()
        self.setUp()
        self.second.info.return_value = self.first.info.return_value
        with self.assertRaisesRegex(RuntimeError, "restart"):
            self.run_case()
        self.second.__exit__.assert_called_once()


if __name__ == "__main__":
    unittest.main()
