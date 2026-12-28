"""Writer planning tests. No running office process is needed."""

import json
from types import SimpleNamespace
from unittest import TestCase

from office.writer.editor import BIB, Editor

A = {"id": 1, "title": "One"}
B = {"id": 2, "title": "Two"}


def render(request):
    sites = request["sites"]
    ids = list(dict.fromkeys(item["id"] for site in sites for item in site["items"]))
    numbers = {key: i + 1 for i, key in enumerate(ids)}
    return {
        "citations": [
            [{"text": str(numbers[site["items"][0]["id"]])}] for site in sites
        ],
        "bibliography": [{"text": "\n".join(str(i) for i in ids)}],
    }


class Page:
    def __init__(self):
        self.data = ""
        self.texts = {}

    def edit(self, target=None, index=None, backend=render):
        return Editor(
            SimpleNamespace(
                names=list(self.texts),
                texts=self.texts,
                data=self.data,
                index=len(self.texts) if index is None else index,
                selection=target,
                apply=self.apply,
            ),
            backend,
        )

    def apply(self, ranges, data):
        self.data = data
        self.texts = {k: "".join(r["text"] for r in v) for k, v in ranges.items()}


class Editing(TestCase):
    def setUp(self):
        self.page = Page()
        for source in [A, B, A]:
            self.page.edit().cite([(source, "")], "lib")

    def test_edit_remove_recite_before_list_renumbers_and_never_reuses_marks(self):
        page = self.page
        page.edit().bibliography()
        page.edit().bibliography()
        a, b, c, bib = page.texts
        self.assertEqual((bib, page.texts[bib]), (BIB, "1\n2"))
        page.edit(b).delete()
        self.assertEqual(page.texts, {a: "1", c: "1", bib: "1"})
        page.edit(index=1).cite([(A, "")], "lib")
        self.assertEqual(list(page.texts), [a, "scrinium-cite-4", c, BIB])
        page.edit(a).cite([(B, "")], "lib", edit=True)
        self.assertEqual(list(page.texts.values()), ["1", "2", "2", "2\n1"])
        page.edit(bib).delete()
        self.assertNotIn(BIB, page.texts)

    def test_final_citation_removes_empty_list(self):
        self.page.edit().bibliography()
        for name in list(self.page.texts)[:3]:
            self.page.edit(name).delete()
        self.assertFalse(self.page.texts)
        self.assertFalse(json.loads(self.page.data)["sources"])

    def test_foreign_library_edited_or_missing_text_or_mark_cannot_be_overwritten(self):
        page = self.page
        before = page.data
        with self.assertRaises(ValueError):
            page.edit().cite([(B, "")], "other")
        with self.assertRaises(ValueError):
            page.edit().cite([(dict(A, title="Changed"), "")], "lib")
        with self.assertRaises(ValueError):
            page.edit().cite([(A, ""), (A, "")], "lib")
        page.texts["scrinium-cite-1"] = "tampered"
        with self.assertRaises(ValueError):
            page.edit().refresh()
        del page.texts["scrinium-cite-1"]
        with self.assertRaises(ValueError):
            page.edit().refresh()
        self.assertEqual(page.data, before)

    def test_reordering_existing_marks_and_renderer_failure(self):
        page = self.page
        first = next(iter(page.texts))
        page.texts[first] = page.texts.pop(first)
        page.edit().refresh()
        self.assertEqual(list(page.texts.values()), ["1", "2", "2"])
        before = page.data
        with self.assertRaises(ValueError):
            page.edit(backend=lambda _: {"citations": [], "bibliography": []}).refresh()
        self.assertEqual(page.data, before)

    def test_reconcile_only_after_confirming_the_same_public_records(self):
        page = self.page
        before = page.data
        changed = dict(A, title="Revised")
        review = {"changed": [changed], "projects": [{"name": "Paper"}], "missing": [2]}
        next_report = {**review, "changed": [dict(changed, title="Revised again")]}
        editor = page.edit(backend=lambda _: next_report)
        with self.assertRaises(ValueError):
            editor.reconcile("Paper", review)
        self.assertEqual(page.data, before)
        editor = page.edit(
            backend=lambda req: review if req["op"] == "compare" else render(req)
        )
        editor.reconcile("Paper", review)
        data = json.loads(page.data)
        self.assertEqual(data["sources"], {"1": changed, "2": B})
        self.assertEqual(data["project"], "Paper")
