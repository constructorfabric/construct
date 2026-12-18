#!/usr/bin/env python3
"""Tests of the project set converter, on an invented two-line sample.

    python3 -m unittest discover -s scripts/memory-cases
"""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project_cases as pc  # noqa: E402

SAMPLE = [
    json.dumps(
        {
            "id": "x-001",
            "pm": "PM-Z",
            "session": "S01",
            "expected_project": "Maple pilot",
            "note": "",
            "excerpt_user_prompts": ["Plan the Maple pilot launch.", "Привет, продолжим."],
        },
        ensure_ascii=False,
    ),
    json.dumps(
        {
            "id": "x-002",
            "pm": "PM-Z",
            "session": "S02",
            "expected_project": None,
            "note": "routine",
            "excerpt_user_prompts": ["Update the wiki page."],
        }
    ),
]


class Convert(unittest.TestCase):
    def test_two_lines_become_two_cases(self):
        cases = pc.convert(SAMPLE)
        self.assertEqual([c["name"] for c in cases], ["pm-z-s01-found", "pm-z-s02-none"])
        found, none = cases
        self.assertEqual(found["expect"], [{"type": "project", "value": "Maple pilot"}])
        self.assertEqual(found["steps"], [{"messages": ["Plan the Maple pilot launch.", "Привет, продолжим."]}])
        self.assertEqual(none["expect"], [])
        self.assertEqual(none["kinds"], ["project"])
        self.assertEqual(found["folder"], none["folder"])
        self.assertNotIn("Maple", found["folder"])

    def test_two_extracts_of_one_session_keep_apart(self):
        a = json.loads(SAMPLE[0])
        b = dict(a, expected_project=None)
        names = [c["name"] for c in pc.convert([json.dumps(a), json.dumps(b)])]
        self.assertEqual(names, ["pm-z-s01-found", "pm-z-s01-none"])
        twice = [c["name"] for c in pc.convert([SAMPLE[0], SAMPLE[0]])]
        self.assertEqual(twice, ["pm-z-s01-found", "pm-z-s01-found-2"])

    def test_a_bad_line_names_its_number(self):
        with self.assertRaisesRegex(ValueError, "line 2"):
            pc.convert([SAMPLE[0], '{"pm": "PM-Z"}'])
        with self.assertRaisesRegex(ValueError, "line 1: no prompts"):
            pc.convert([json.dumps({"pm": "a", "session": "b", "excerpt_user_prompts": []})])

    def test_main_writes_the_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            src, out = Path(tmp) / "set.jsonl", Path(tmp) / "out" / "cases"
            src.write_text("\n".join(SAMPLE) + "\n", encoding="utf-8")
            self.assertEqual(pc.main(["x", str(src), str(out)]), 0)
            written = json.loads((out / "projects.json").read_text(encoding="utf-8"))
            self.assertEqual(len(written), 2)


if __name__ == "__main__":
    unittest.main()
