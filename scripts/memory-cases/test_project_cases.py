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
    def test_a_pm_is_one_case_with_its_extracts_in_file_order(self):
        cases = pc.convert(SAMPLE)
        self.assertEqual([c["name"] for c in cases], ["pm-z"])
        case = cases[0]
        self.assertEqual(case["expect"], [{"type": "project", "value": "Maple pilot"}])
        self.assertEqual(
            case["steps"],
            [
                {"messages": ["Plan the Maple pilot launch.", "Привет, продолжим."]},
                {"messages": ["Update the wiki page."]},
            ],
        )
        self.assertEqual(case["kinds"], ["project"])
        self.assertNotIn("Maple", case["folder"])

    def test_pms_keep_apart_and_a_project_is_expected_once(self):
        a = json.loads(SAMPLE[0])
        other = dict(a, pm="PM-Y", expected_project=None)
        again = dict(a, session="S03")
        cases = pc.convert([json.dumps(a), json.dumps(other), json.dumps(again)])
        self.assertEqual([c["name"] for c in cases], ["pm-z", "pm-y"])
        self.assertEqual(cases[0]["expect"], [{"type": "project", "value": "Maple pilot"}])
        self.assertEqual(len(cases[0]["steps"]), 2)
        self.assertEqual(cases[1]["expect"], [])
        self.assertEqual(cases[1]["kinds"], ["project"])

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
            self.assertEqual(len(written), 1)


if __name__ == "__main__":
    unittest.main()
