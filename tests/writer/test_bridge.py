"""The extension must never execute document input or replay failed requests."""

import subprocess
from unittest import TestCase
from unittest.mock import patch

from office.writer.bridge import Failure, call


class Bridge(TestCase):
    @patch.dict("os.environ", SCRINIUM_WRITER_BIN="relative")
    @patch("subprocess.run")
    def test_relative_command_cannot_be_resolved_against_document(self, run):
        with self.assertRaises(Failure):
            call({"op": "search", "query": "anything"})
        run.assert_not_called()

    @patch.dict("os.environ", SCRINIUM_WRITER_BIN="/usr/bin/false")
    @patch("subprocess.run")
    def test_timeout_and_hidden_page_do_not_retry(self, run):
        run.side_effect = subprocess.TimeoutExpired("test", 1)
        with self.assertRaises(Failure):
            call({"op": "verify"})
        self.assertEqual(run.call_count, 1)
        run.side_effect = None
        run.return_value.stdout = b'{"error":"hidden-page"}'
        with self.assertRaisesRegex(Failure, "hidden-page"):
            call({"op": "render"})
        self.assertEqual(run.call_args.args[0], ["/usr/bin/false", "--writer"])
