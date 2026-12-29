"""Exercise the trial's Word output checks without Office, COM or private files."""

import tempfile
import unittest
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from word_e2e.saved import check_state, citation_tag, inspect

A = "Aster: A fictional study of blue bookmarks"
B = "Birch: A fictional survey of paper maps"
TAGS = ["SCR1_2", "SCR2", "SCR1_2"]
SOURCES = {"SCR1_2": A, "SCR2": B}


def field(code, text):
    # Word splits instructions and visible titles across runs.
    return f"""<w:sdt><w:sdtContent>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r>
        <w:r><w:instrText>{code[:4]}</w:instrText></w:r>
        <w:r><w:instrText>{code[4:]}</w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r>
        <w:r><w:t>{text[:9]}</w:t></w:r><w:r><w:t>{text[9:]}</w:t></w:r>
        <w:r><w:fldChar w:fldCharType="end"/></w:r>
        </w:sdtContent></w:sdt>"""


def fixture(*, tags=TAGS, sources=SOURCES, bibliography=(A, B)):
    # The citation display itself contains titles. Only count the list result.
    body = "".join(
        field(rf' CITATION "{tag}" \l 1041 ', f"[{SOURCES.get(tag, A)}]")
        for tag in tags
    )
    body += field(r" BIBLIOGRAPHY \* MERGEFORMAT ", ". ".join(bibliography))
    works = "".join(
        f"<b:Source><b:Tag>{tag}</b:Tag><b:Title>{title}</b:Title></b:Source>"
        for tag, title in sources.items()
    )
    return {
        "word/document.xml": f"""<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body><w:p>{body}</w:p></w:body></w:document>""",
        "word/_rels/document.xml.rels": """<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml"
                Target="../customXml/item7.xml"/></Relationships>""",
        "customXml/item7.xml": f"""<b:Sources xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography">
            {works}</b:Sources>""",
    }


class Trial(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "trial.docx"

    def read(self, parts):
        with ZipFile(self.path, "w", ZIP_DEFLATED) as doc:
            for name, xml in parts.items():
                doc.writestr(name, xml)
        before = self.path.read_bytes()
        result = inspect(self.path)
        self.assertEqual(before, self.path.read_bytes())
        return result

    def test_saved_and_live_match_after_split_runs_and_style_changes(self):
        formatted = B.upper().replace(" PAPER", "\u00a0  PAPER")
        saved = self.read(fixture(bibliography=(formatted, A)))
        live = check_state(TAGS, SOURCES, [f"{A}\r{B}"], "ABA", True)
        self.assertEqual(saved, live)
        self.assertEqual(saved["status"], "PASS")
        self.assertEqual(saved["tags"], TAGS)
        self.assertEqual(saved["rendered"], {"Aster": 1, "Birch": 1})

    def test_r3_uncited_duplicate_and_partial_fixes(self):
        for orphan, duplicate in [(True, True), (True, False), (False, True)]:
            with self.subTest(orphan=orphan, duplicate=duplicate):
                sources = {**SOURCES, "SCR1": A} if orphan else SOURCES
                titles = (A, B, A) if duplicate else (A, B)
                report = self.read(fixture(sources=sources, bibliography=titles))
                self.assertEqual(report["status"], "FAIL")
                self.assertEqual(report["uncited"], int(orphan))
                self.assertEqual(report["rendered"]["Aster"], 1 + duplicate)
                self.assertEqual("document_source_set" in report["issues"], orphan)
                self.assertEqual("bibliography_titles" in report["issues"], duplicate)

    def test_live_intermediate_states(self):
        for i in range(4):
            with self.subTest(i=i):
                tags = TAGS[:i]
                sources = {tag: SOURCES[tag] for tag in tags}
                result = check_state(tags, sources, [], "ABA"[:i], False)
                self.assertEqual(result["status"], "PASS")
                self.assertEqual(result["citations"], i)
                self.assertEqual(result["sources"], min(i, 2))

    def test_missing_wrong_order_or_extra_content(self):
        for tags, sources, lists in [
            (TAGS[:2], SOURCES, [A + B]),
            (TAGS[1:] + TAGS[:1], SOURCES, [A + B]),
            (TAGS, {"SCR1_2": B, "SCR2": A}, [A + B]),
            (TAGS, SOURCES, [A]),
            (TAGS, SOURCES, []),
            (TAGS, SOURCES, [A, B]),
            (["SCR1_2", "SCR2", "SCR1"], {**SOURCES, "SCR1": A}, [A + B]),
        ]:
            with self.subTest(tags=tags, sources=sources, lists=lists):
                result = check_state(tags, sources, lists, "ABA", True)
                self.assertEqual(result["status"], "FAIL")
        self.assertEqual(
            check_state(TAGS, SOURCES, [A + B], "ABA", False)["status"], "FAIL"
        )

    def test_invalid_zip_xml_or_unusable_fields_fail_closed(self):
        self.path.write_bytes(b"broken")
        with self.assertRaises(ValueError):
            inspect(self.path)
        for name, old, new in [
            ("customXml/item7.xml", "<b:Sources", "<!DOCTYPE doc><b:Sources"),
            ("customXml/item7.xml", "SCR2", "scr1_2"),
            ("word/_rels/document.xml.rels", "item7.xml", "item1.xml"),
            (
                "word/document.xml",
                'w:fldCharType="begin"',
                'w:fldCharType="begin" w:fldLock="1"',
            ),
            ("word/document.xml", "separate", "begin"),
            ("word/document.xml", "</w:p>", "</w:p><w:ins/>"),
            ("word/document.xml", " CIT", " FOO"),
            ("word/document.xml", "</w:body>", ""),
        ]:
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                parts = fixture()
                self.assertIn(old, parts[name])
                parts[name] = parts[name].replace(old, new, 1)
                self.read(parts)

    def test_simple_field_instructions_only(self):
        self.assertEqual(citation_tag(r" CITATION SCR1_2 "), "SCR1_2")
        self.assertEqual(
            citation_tag(r' citation "SCR2" \l 1041 \* MERGEFORMAT '), "SCR2"
        )
        self.assertIsNone(citation_tag(r" BIBLIOGRAPHY \l 1033 "))
        for code in [
            r"CITATION SCR1 \m SCR2",
            "ADDIN EN.CITE",
            "CITATION",
            'CITATION "SCR1',
            "BIBLIOGRAPHY2",
        ]:
            with self.subTest(code=code), self.assertRaises(ValueError):
                citation_tag(code)


if __name__ == "__main__":
    unittest.main()
