#!/usr/bin/env python3
"""Tests of the calibration and the variants, on an invented two-line sample. No test starts a model.

    python3 -m unittest discover -s scripts/memory-cases
"""

import json
import random
import re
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
        self.lower = pv.lowercase_words(ROWS)
        self.map, self.strict = pv.build_map(ROWS, FOUNDS, random.Random(1))

    def test_every_entity_word_is_mapped_and_ordinary_words_are_not(self):
        for word in ("Maple", "Dana", "Tern", "ZED-77"):
            self.assertIn(word, self.map)
        for word in ("pilot", "launch", "Friday", "Plan", "Ticket"):
            self.assertNotIn(word, self.map)

    def test_no_real_name_survives_and_the_label_is_renamed_the_same_way(self):
        source = ROWS[0]["excerpt_user_prompts"]
        text = pv.rename(source[0], self.map, self.lower, self.strict)
        self.assertEqual(pv.residue(source + ["Maple pilot"], [text], self.map, self.strict, self.lower), set())
        label = pv.rename("Maple pilot", self.map, self.lower, self.strict)
        self.assertEqual(label, f"{self.map['Maple']} pilot")
        self.assertIn(label, text)

    def test_one_name_is_one_new_name_across_lines(self):
        a = pv.rename(ROWS[0]["excerpt_user_prompts"][0], self.map, self.lower, self.strict)
        b = pv.rename(ROWS[1]["excerpt_user_prompts"][0], self.map, self.lower, self.strict)
        self.assertIn(self.map["Tern"], a)
        self.assertIn(self.map["Tern"], b)

    def test_new_names_are_not_words_of_the_set_and_never_repeat(self):
        text = " ".join(p for r in ROWS for p in r["excerpt_user_prompts"]).lower()
        for new in self.map.values():
            self.assertNotIn(new.lower(), text)
        self.assertEqual(len(set(self.map.values())), len(self.map))

    def test_the_words_of_a_label_are_names_even_when_they_read_like_ordinary_words(self):
        rows = [{"pm": "P", "session": "S", "expected_project": "Practice Quiz", "excerpt_user_prompts": ["Open Practice Quiz."]}]
        mapping, strict = pv.build_map(rows, [None], random.Random(2))
        self.assertTrue({"Practice", "Quiz"} <= set(mapping))
        self.assertEqual(strict, {"practice", "quiz"})

    def test_a_label_word_is_renamed_in_lower_case_too(self):
        rows = [{"pm": "P", "session": "S", "expected_project": "Skill Progress",
                 "excerpt_user_prompts": ["Skill Progress is late; track the skill and the progress."]}]
        lower = pv.lowercase_words(rows)
        mapping, strict = pv.build_map(rows, [None], random.Random(2))
        text = pv.rename(rows[0]["excerpt_user_prompts"][0], mapping, lower, strict)
        self.assertNotIn("skill", text.lower())
        self.assertNotIn("progress", text.lower())

    def test_a_name_at_the_start_of_a_sentence_is_found(self):
        rows = [{"pm": "P", "session": "S", "expected_project": None,
                 "excerpt_user_prompts": ["Olivia Brandt wrote it. Brandt's team agrees."]}]
        mapping, _ = pv.build_map(rows, [None], random.Random(2))
        self.assertIn("Olivia", mapping)
        self.assertIn("Brandt", mapping)

    def test_a_name_with_a_letter_beyond_ascii_is_found_and_renamed(self):
        rows = [{"pm": "P", "session": "S", "expected_project": None,
                 "excerpt_user_prompts": ["Ask Zoë Łukasz about it."]}]
        mapping, _ = pv.build_map(rows, [None], random.Random(2))
        self.assertTrue({"Zoë", "Łukasz"} <= set(mapping))
        text = pv.rename(rows[0]["excerpt_user_prompts"][0], mapping, set(), set())
        self.assertNotIn("Zoë", text)
        self.assertNotIn("Łukasz", text)

    def test_the_residue_check_needs_no_detector(self):
        source = ["Ping Ivanov about Kestrel, and Ångström too."]
        empty = {}
        self.assertEqual(pv.residue(source, ["Ping Ivanov now"], empty, set(), set()), {"Ivanov"})
        self.assertEqual(pv.residue(source, ["the ångström unit"], empty, set(), set()), {"ångström"})
        self.assertEqual(pv.residue(source, ["greet someone"], empty, set(), set()), set())

    def test_a_name_inside_a_hyphenated_word_is_renamed(self):
        rows = [{"pm": "P", "session": "S", "expected_project": "Skill Progress",
                 "excerpt_user_prompts": ["See skill-progress insights and Skill-Progress notes."]}]
        mapping, strict = pv.build_map(rows, [None], random.Random(2))
        text = pv.rename(rows[0]["excerpt_user_prompts"][0], mapping, set(), strict)
        self.assertNotIn("skill", text.lower())
        self.assertNotIn("progress", text.lower())
        self.assertEqual(pv.residue(rows[0]["excerpt_user_prompts"], ["a skill-progress note"], mapping, strict, set()),
                         {"skill", "progress"})

    def test_a_lone_name_that_starts_a_sentence_is_a_residue_when_a_model_says_it_is_a_name(self):
        source = ["Dana said she would ship it on Friday. We agreed.", "Priya will do it", "Check it today."]
        text = ["Dana said so", "ask priya", "Check it"]
        self.assertEqual(pv.residue(source, text, {}, set(), set(), {"dana", "priya"}), {"Dana", "priya"})
        self.assertEqual(pv.residue(source, text, {}, set(), set(), set()), set())
        rows = [{"pm": "P", "session": "S", "expected_project": None, "excerpt_user_prompts": source}]
        mapping, _ = pv.build_map(rows, [None], random.Random(2), {"dana", "priya"})
        self.assertTrue({"Dana", "Priya"} <= set(mapping))
        self.assertNotIn("Check", mapping)

    def test_the_starters_a_model_calls_names_are_asked_by_bare_word_and_fail_closed(self):
        rows = [{"pm": "P", "session": "S", "expected_project": None,
                 "excerpt_user_prompts": ["Dubois is out today. Rename it. Dana said so."]}]
        asked = []

        def model(prompt):
            asked.append(prompt)
            return json.dumps({"names": ["Dubois", "Dana"]})

        self.assertEqual(pv.name_words(rows, model), {"dubois", "dana"})
        self.assertIn("Rename", asked[0])
        self.assertNotIn("out today", asked[0])

        def broken(prompt):
            raise pv.wc.CallFailed("down")

        self.assertEqual(pv.name_words(rows, broken), {"dubois", "rename", "dana"})
        self.assertEqual(pv.name_words(rows, lambda p: "no json"), {"dubois", "rename", "dana"})

    def test_a_listed_name_still_in_lower_case_is_a_residue(self):
        self.assertEqual(pv.residue(["Open quiz."], ["open the quiz"], {}, {"quiz"}, {"quiz"}), {"quiz"})


class Variants(unittest.TestCase):
    def make(self, per_extract=6, call=echo):
        return pv.make_variants(ROWS, FOUNDS, per_extract, call, starters=frozenset())

    def test_each_extract_gets_its_variants_with_the_label_kept(self):
        cases, meta, dropped = self.make()
        self.assertEqual((len(cases), dropped), (12, {"leak": 0, "paraphrase": 0}))
        self.assertEqual(len(meta), 12)
        with_project = [c for c in cases if c["name"].startswith("x-001")]
        without = [c for c in cases if c["name"].startswith("x-002")]
        self.assertEqual(len(with_project), 6)
        self.assertEqual(len(without), 6)
        for case in with_project:
            self.assertEqual(len(case["expect"]), 1)
            self.assertEqual(case["expect"][0]["type"], "project")
        self.assertTrue(all(c["expect"] == [] for c in without))
        self.assertEqual(len({c["name"] for c in cases}), 12)

    def test_the_expected_project_stands_in_the_text_unless_the_text_was_said_again(self):
        cases, meta, _ = self.make()
        checked = 0
        for case, m in zip(cases, meta):
            if case["expect"] and "typos" not in m["recipe"]:
                checked += 1
                joined = " ".join(case["steps"][0]["messages"])
                self.assertIn(case["expect"][0]["value"].split()[0], joined)
        self.assertGreater(checked, 0)

    def test_no_variant_holds_a_real_name(self):
        cases, _, _ = self.make()
        blob = json.dumps(cases, ensure_ascii=False)
        for word in REAL:
            self.assertIsNone(re.search(rf"\b{re.escape(word)}\b", blob, re.IGNORECASE), word)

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

    def test_a_variant_that_still_holds_a_lone_starting_name_is_dropped(self):
        rows = [{"id": "y-1", "pm": "P", "session": "S", "expected_project": None,
                 "excerpt_user_prompts": ["Dubois is out today.", "Priya will do it"]}]
        for starters, kept in ((frozenset(), 6), (frozenset({"dubois", "priya"}), 6)):
            cases, _, dropped = pv.make_variants(rows, [None], 6, echo, starters=starters)
            self.assertEqual(len(cases), kept)
            self.assertEqual(dropped["leak"], 0)
            blob = json.dumps(cases)
            if starters:
                self.assertNotIn("Dubois", blob)
                self.assertNotIn("Priya", blob)
        # told nothing, every starter counts as a name: the same text is renamed, and the name leaves
        cases, _, _ = pv.make_variants(rows, [None], 6, echo)
        self.assertNotIn("Dubois", json.dumps(cases))

    def test_a_name_the_set_also_writes_in_lower_case_is_renamed_in_both_forms_when_judged_a_name(self):
        rows = [{"id": "z-1", "pm": "P", "session": "S", "expected_project": None,
                 "excerpt_user_prompts": ["Dana said she would ship it on Friday. We agreed.", "Please ask dana again.",
                                          "Dubois is out today.", "Ivanov called me. Then we met."]}]
        judged = {"dana", "dubois", "ivanov"}
        cases, _, dropped = pv.make_variants(rows, [None], 6, echo, starters=judged)
        self.assertEqual((len(cases), dropped["leak"]), (6, 0))
        blob = json.dumps(cases).lower()
        for word in judged:
            self.assertIsNone(re.search(rf"\b{word}\b", blob), word)
        # an ordinary word that starts a sentence and that nobody judged a name is not renamed
        self.assertIn("said she would ship it", blob)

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
