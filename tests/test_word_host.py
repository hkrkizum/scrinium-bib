"""Exercise the COM-facing adapter with small, strict, one-based Office doubles."""

import unittest
from types import SimpleNamespace as Obj
from unittest.mock import Mock, patch

from word_e2e import host
from word_e2e.saved import TITLES, B


def items(*values):
    def item(i):
        if i < 1:
            raise IndexError
        return values[i - 1]

    return Obj(Count=len(values), Item=item)


def source(tag, title):
    return Obj(
        XML=f'<Source xmlns="{B[1:-1]}"><Tag>{tag}</Tag><Title>{title}</Title></Source>'
    )


def field(code, text):
    return Obj(
        Type=96 if "CITATION" in code else 97,
        Code=Obj(Text=code),
        Result=Obj(Text=text),
        Locked=False,
    )


def document():
    a, b = TITLES.values()
    return Obj(
        Fields=items(
            field(" CITATION SCR1 ", "(Kiri, 2024)"),
            field(" CITATION SCR2 ", "(Kiri, 2024)"),
            field(" CITATION SCR1 ", "(Kiri, 2024)"),
            field(" BIBLIOGRAPHY ", f"1. {a}\r2. {b}\r"),
        ),
        Bibliography=Obj(Sources=items(source("SCR1", a), source("SCR2", b))),
    )


class LiveState(unittest.TestCase):
    def test_reads_only_document_fields_and_source_xml_without_source_cited(self):
        doc = document()
        self.assertEqual(host.observe(doc, "ABA", True)["status"], "PASS")
        doc.Fields.Item(4).Result.Text += TITLES["Aster"]
        self.assertEqual(
            host.observe(doc, "ABA", True)["issues"], ["bibliography_titles"]
        )

    def test_ambiguous_source_locked_missing_or_mistyped_field_fails(self):
        doc = document()
        a, b = doc.Bibliography.Sources.Item(1), doc.Bibliography.Sources.Item(2)
        doc.Bibliography.Sources = items(a, b, a)
        with self.assertRaises(ValueError):
            host.observe(doc, "ABA", True)
        for prop, value in [("Type", 97), ("Locked", True), ("Result", Obj(Text=" "))]:
            doc = document()
            setattr(doc.Fields.Item(1), prop, value)
            with self.assertRaises(ValueError):
                host.observe(doc, "ABA", True)

    def test_refresh_must_regenerate_trial_text_not_just_leave_an_old_list(self):
        doc = document()
        result = doc.Fields.Item(4).Result
        result.Start = 100

        class Slice:
            def __init__(self, first, last):
                self.bounds = slice(first - 100, last - 100)

            @property
            def Text(self):
                return result.Text[self.bounds]

            @Text.setter
            def Text(self, value):
                result.Text = (
                    result.Text[: self.bounds.start]
                    + value
                    + result.Text[self.bounds.stop :]
                )

        doc.Range = Slice
        before = result.Text
        host.mark_refresh(doc)
        self.assertEqual(host.observe(doc, "ABA", True)["status"], "FAIL")
        result.Text = before
        self.assertEqual(host.observe(doc, "ABA", True)["status"], "PASS")
        doc.Range = lambda a, b: Obj(Text="Aster")
        with self.assertRaises(RuntimeError):
            host.mark_refresh(doc)

    def test_read_settles_on_two_passes_but_never_retries_writes(self):
        read = Mock(
            side_effect=[{"status": "FAIL"}, {"status": "PASS"}, {"status": "PASS"}]
        )
        with patch("time.sleep"):
            self.assertEqual(host.settle(read, 2), {"status": "PASS"})
        self.assertEqual(read.call_count, 3)
        self.assertEqual(host.settle(lambda: {"status": "FAIL"}, 0), {"status": "FAIL"})
        with self.assertRaisesRegex(RuntimeError, "modal"):
            host.settle(Mock(side_effect=RuntimeError("modal")), 1)

    def test_foreign_document_or_window_prevents_save_or_close(self):
        doc = Obj(_oleobj_=object(), Windows=items(Obj(Hwnd=21)))
        app = Obj(
            Documents=items(doc),
            ActiveDocument=doc,
            ActiveWindow=Obj(Hwnd=21),
            Windows=items(1),
        )
        host.guard(app, doc, 21)
        with self.assertRaises(RuntimeError):
            host.guard(app, doc, 22)
        app.ActiveDocument = Obj(_oleobj_=object())
        with self.assertRaises(RuntimeError):
            host.guard(app, doc, 21)
        app.ActiveDocument = doc
        app.Documents = items(doc, Obj())
        with self.assertRaises(RuntimeError):
            host.guard(app, doc, 21)


if __name__ == "__main__":
    unittest.main()
