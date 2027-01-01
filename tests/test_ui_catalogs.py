"""Keep desktop translations complete, including metadata and pattern tokens."""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCALE = ROOT / "crates/reference-runtime/src/locale"


def strings(path):
    rows = [
        row.split("\t", 1)
        for row in path.read_text(encoding="utf-8").splitlines()
        if row
    ]
    data = dict(rows)
    if len(rows) != len(data) or not all(k and v.strip() for k, v in rows):
        raise AssertionError(f"Duplicate key or empty translation in {path.name}")
    return data


class CatalogTests(unittest.TestCase):
    def test_catalogs(self):
        sources = {
            p: p.with_name(p.name[:-6] + "en.tsv") for p in LOCALE.rglob("*ja.tsv")
        }
        sources[ROOT / "crates/reference-domain/src/fields-ja.tsv"] = (
            LOCALE / "fields-en.tsv"
        )
        self.assertEqual(set(sources.values()), set(LOCALE.rglob("*en.tsv")))
        for source, target in sources.items():
            with self.subTest(path=target.relative_to(LOCALE)):
                original = strings(source)
                english = strings(target)
                self.assertEqual(list(original), list(english))
                for key, value in original.items():
                    if key != "prefs-lang-ja":
                        self.assertNotRegex(
                            english[key], r"[\u3040-\u30ff\u4e00-\u9fff]", key
                        )
                    self.assertCountEqual(
                        re.findall(r"\{[a-z]+\}", value),
                        re.findall(r"\{[a-z]+\}", english[key]),
                        key,
                    )


if __name__ == "__main__":
    unittest.main()
