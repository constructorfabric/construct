#!/usr/bin/env python3
"""Tests of the calibration and the variants, on an invented two-line sample. No test starts a model.

    python3 -m unittest discover -s scripts/memory-cases
"""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project_variants as pv  # noqa: E402

ROWS = [
    {
        "id": "x-001", "pm": "PM-Z", "session": "S01", "expected_project": "Maple pilot", "note": "",
        "excerpt_user_prompts": [
            "Plan the Maple pilot launch with Dana Quill at Tern College.",
            "Ticket ZED-77 is blocked, and the pilot needs a review before Friday.",
        ],
    },
    {
        "id": "x-002", "pm": "PM-Z", "session": "S02", "expected_project": None, "note": "",
        "excerpt_user_prompts": ["Tell me how Tern College reports its numbers, and how a launch checklist works."],
    },
]
REAL = ["Maple", "Dana", "Tern", "ZED-77"]
FOUNDS = [
    [{"type": "project", "value": "Maple pilot", "sentence": "", "cited": True},
     {"type": "customer", "value": "Tern College", "sentence": "", "cited": True}],
    [{"type": "customer", "value": "Tern College", "sentence": "", "cited": True}],
]


def echo(prompt):
    """A scripted model that says the messages again with a word in front."""
    messages = json.loads(prompt.split("\n\n")[-1])
    return json.dumps({"messages": ["Again: " + m for m in messages]})


class Renaming(unittest.TestCase):
    def setUp(self):
        import random
        self.lower = pv.lowercase_words(ROWS)
        self.map = pv.build_map(ROWS, FOUNDS, random.Random(1))

    def test_every_entity_word_is_mapped_and_ordinary_words_are_not(self):
        for word in ("Maple", "Dana", "Tern", "ZED-77"):
            self.assertIn(word, self.map)
        for word in ("pilot", "College", "launch", "Friday", "Plan"):
            self.assertNotIn(word, self.map)

    def test_no_real_name_survives_and_the_label_is_renamed_the_same_way(self):
        text = pv.rename(ROWS[0]["excerpt_user_prompts"][0], self.map, self.lower)
        self.assertEqual(pv.leaks([text], self.map, self.lower), set())
        label = pv.rename("Maple pilot", self.map, self.lower)
        self.assertEqual(label, f"{self.map['Maple']} pilot")
        self.assertIn(label, text)
        self.assertNotEqual(label, "Maple pilot")

    def test_one_name_is_one_new_name_across_lines(self):
        a = pv.rename(ROWS[0]["excerpt_user_prompts"][0], self.map, self.lower)
        b = pv.rename(ROWS[1]["excerpt_user_prompts"][0], self.map, self.lower)
        self.assertIn(self.map["Tern"], a)
        self.assertIn(self.map["Tern"], b)

    def test_new_names_are_not_words_of_the_set(self):
        text = " ".join(p for r in ROWS for p in r["excerpt_user_prompts"]).lower()
        for new in self.map.values():
            self.assertNotIn(new.lower(), text)

    def test_the_words_of_a_label_are_names_even_when_they_read_like_ordinary_words(self):
        import random
        rows = [{"pm": "P", "session": "S", "expected_project": "Practice Quiz", "excerpt_user_prompts": ["Open Practice Quiz."]}]
        mapping = pv.build_map(rows, [None], random.Random(2))
        self.assertEqual(set(mapping), {"Practice", "Quiz"})

    def test_a_leak_is_seen(self):
        self.assertEqual(pv.leaks(["the Maple plan"], self.map, self.lower), {"Maple"})
        self.assertEqual(pv.leaks(["MAPLE's plan"], self.map, self.lower), {"Maple"})

    def test_a_word_the_set_also_writes_in_lower_case_is_not_a_name_in_lower_case(self):
        rows = [{"pm": "P", "session": "S", "expected_project": "Skill Progress",
                 "excerpt_user_prompts": ["Skill Progress is late; track the skill and the progress."]}]
        import random
        lower = pv.lowercase_words(rows)
        mapping = pv.build_map(rows, [None], random.Random(2))
        text = pv.rename(rows[0]["excerpt_user_prompts"][0], mapping, lower)
        self.assertIn("track the skill and the progress", text)
        self.assertNotIn("Skill", text)
        self.assertEqual(pv.leaks([text], mapping, lower), set())


class Variants(unittest.TestCase):
    def make(self, per_extract=6, call=echo):
        return pv.make_variants(ROWS, FOUNDS, per_extract, call)

    def test_each_extract_gets_its_variants_with_the_label_kept(self):
        cases, meta, dropped = self.make()
        self.assertEqual((len(cases), dropped), (12, {"leak": 0, "paraphrase": 0}))
        self.assertEqual(len(meta), 12)
        with_project = [c for c in cases if c["name"].startswith("x-001")]
        without = [c for c in cases if c["name"].startswith("x-002")]
        for case in with_project:
            self.assertEqual(len(case["expect"]), 1)
            self.assertEqual(case["expect"][0]["type"], "project")
        self.assertTrue(all(c["expect"] == [] for c in without))
        self.assertEqual(len({c["name"] for c in cases}), 12)

    def test_the_expected_project_stands_in_the_text_unless_the_text_was_said_again(self):
        cases, meta, _ = self.make()
        for case, m in zip(cases, meta):
            if case["expect"] and "typos" not in m["recipe"]:
                joined = " ".join(case["steps"][0]["messages"])
                self.assertIn(case["expect"][0]["value"].split()[0], joined)

    def test_no_variant_holds_a_real_name(self):
        cases, _, _ = self.make()
        blob = json.dumps(cases, ensure_ascii=False)
        for word in REAL:
            self.assertNotIn(word, blob)
            self.assertNotIn(word.lower(), blob.lower())

    def test_the_distractor_is_never_the_expected_project(self):
        cases, meta, _ = self.make()
        seen = 0
        for case, m in zip(cases, meta):
            if "distractor" in m["recipe"] and "typos" not in m["recipe"]:
                seen += 1
                last = case["steps"][0]["messages"][-1]
                self.assertTrue("nothing to do with this" in last or "usual" in last or "Tuesday" in last or "Monday" in last, last)
                for e in case["expect"]:
                    self.assertEqual(len(e["value"].split()), 2)  # the invented name plus "pilot", not "<name> Hub"
        self.assertGreater(seen, 0)

    def test_typos_change_ordinary_words_and_never_a_name(self):
        import random
        text = "Please summarise the quarterly numbers for Orchid today."
        changed = pv.add_typos(text, {"Orchid"}, random.Random(3))
        self.assertNotEqual(changed, text)
        self.assertIn("Orchid", changed)

    def test_a_paraphrase_that_loses_a_name_is_dropped(self):
        def forgetful(prompt):
            messages = json.loads(prompt.split("\n\n")[-1])
            return json.dumps({"messages": ["Something else entirely." for _ in messages]})
        cases, meta, dropped = self.make(call=forgetful)
        self.assertGreater(dropped["paraphrase"], 0)
        self.assertTrue(all("paraphrase" not in m["recipe"] for m in meta))
        # a paraphrase that says it again with the names kept stays
        _, again, _ = self.make()
        self.assertTrue(any("paraphrase" in m["recipe"] for m in again))

    def test_the_same_seed_gives_the_same_variants(self):
        self.assertEqual(self.make()[0], self.make()[0])

    def test_cases_are_in_the_format_of_the_memory_check(self):
        cases, _, _ = self.make()
        for case in cases:
            self.assertEqual(set(case), {"name", "folder", "kinds", "steps", "expect"})
            self.assertEqual(case["kinds"], ["project"])
            self.assertEqual(len(case["steps"]), 1)


class Calibration(unittest.TestCase):
    def test_counts_by_label(self):
        found = [
            [{"type": "project", "value": "Maple pilot", "sentence": "", "cited": True}],
            [{"type": "project", "value": "Other thing", "sentence": "", "cited": True}],
        ]
        table = pv.calibration_table(ROWS, found)
        self.assertIn("| with project | 1 | 1 | 1 | - |", table)
        self.assertIn("| no project | 1 |", table)
        self.assertIn("listed a project", table)

    def test_no_verdict_is_counted_and_never_an_agreement(self):
        table = pv.calibration_table(ROWS, [None, []])
        self.assertIn("no reader verdict", table)
        self.assertEqual(table.count("| with project | 1 |"), 1)


if __name__ == "__main__":
    unittest.main()
