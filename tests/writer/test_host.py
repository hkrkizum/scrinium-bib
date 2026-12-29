"""An ambiguous UNO reply is a hard failure. No replay is allowed."""

import unittest
from io import StringIO
from types import SimpleNamespace

from host import Host


def bridge(reply):
    return Host(SimpleNamespace(stdin=StringIO(), stdout=StringIO(reply)))


class Protocol(unittest.TestCase):
    def test_blank_body_and_non_ascii_text_round_trip(self):
        self.assertEqual(bridge("STATE\t\n").read(), ("", {}))
        value = "\u5c71\n\u7530"
        wire = "5bGxCueUsA=="
        mark = "scrinium-bibliography"
        host = bridge(f"OK\nSTATE\t{wire}\t{mark}\t{wire}\n")
        host.put(mark, value)
        self.assertEqual(host.read(), (value, {mark: value}))
        self.assertEqual(host.process.stdin.getvalue(), f"PUT\t{mark}\t{wire}\nREAD\n")

    def test_invalid_or_ambiguous_state_stops(self):
        for reply in (
            "",
            "OK\n",
            "STATE\n",
            "STATE\t!!\n",
            "STATE\t\ta\n",
            "STATE\t\ta\tMQ==\ta\tMg==\n",
            "STATE\tMQ==",
        ):
            with self.subTest(reply=reply), self.assertRaises(ValueError):
                bridge(reply).read()

    def test_no_retry_of_an_uncertain_write(self):
        host = bridge("UNKNOWN\nOK\n")
        with self.assertRaises(ValueError):
            host.save()
        self.assertEqual(host.process.stdin.getvalue(), "SAVE\n")
