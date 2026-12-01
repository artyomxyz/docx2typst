# /// script
# dependencies = ["typst==0.15.2"]
# ///
"""Compile the complete outputs checked by the Rust integration tests."""

import json
import unittest
from pathlib import Path

import typst


FIXTURES = Path(__file__).with_name("fixtures")


class GeneratedTypstTests(unittest.TestCase):
    def test_complete_sources_compile(self):
        for source in sorted(FIXTURES.glob("*.typ")):
            with self.subTest(source=source.name):
                self.assertTrue(typst.compile(source).startswith(b"%PDF-"))

    def test_literal_list_markers_remain_prose(self):
        report = FIXTURES / "report.typ"
        self.assertEqual(json.loads(typst.query(report, "enum")), [])
        self.assertEqual(json.loads(typst.query(report, "list")), [])
        self.assertEqual(json.loads(typst.query(report, "heading", field="level")), [1])

    def test_custom_contents_entries_follow_headings_after_reflow(self):
        source = (FIXTURES / "custom-contents.typ").read_bytes()
        observe = b"""#show outline.entry: entry => {
          [#metadata((title: repr(entry.element.body), level: entry.level,
            page: counter(page).at(entry.element.location()).first())) <toc-record>]
          entry
        }
        """
        for front, page in [(b"", 1), (b"Inserted front matter.\n\n#pagebreak()\n\n", 2)]:
            with self.subTest(page=page):
                entries = json.loads(typst.query(observe + front + source, "<toc-record>", field="value"))
                self.assertEqual(len(entries), 2)
                for entry, title, level in zip(entries, ["Main chapter", "Included subsection"], [2, 3]):
                    self.assertIn(title, entry["title"])
                    self.assertEqual((entry["level"], entry["page"]), (level, page))


if __name__ == "__main__":
    unittest.main()
