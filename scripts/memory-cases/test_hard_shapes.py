#!/usr/bin/env python3
"""The recipes of the hard shapes never hold a phrase of a real extract.

    CONSTRUCT_EVAL_REAL_SET=/path/to/set.jsonl python3 -I -m unittest discover -s scripts/memory-cases -p 'test_hard_shapes.py'

The real set is a local file (the format of `project_cases.py`) and is never committed, so the check skips
when the setting is not there. A phrase is any run of `WORDS` words of an extract's prompts.
"""

import json
import os
import re
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import world_plans as wp  # noqa: E402

WORDS = 4
HARD = ("partial-name-project", "passing-name-project", "passing-work-project")
GENERATED = HERE.parents[1] / "agent/tests/eval/generated"


def words(text):
    return re.findall(r"[^\W_]+", text.casefold())


def phrases(text):
    w = words(text)
    return {" ".join(w[i : i + WORDS]) for i in range(len(w) - WORDS + 1)}


def real_phrases(path):
    found = set()
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        if line.strip():
            for prompt in json.loads(line).get("excerpt_user_prompts", []):
                found |= phrases(prompt)
    return found


def recipe_texts():
    """Every text the three recipes hold: the plans' tasks and states, the artifacts, and the committed cases."""
    texts = []
    personas = wp.load_personas()
    for persona in personas.values():
        texts += persona["vocabulary"]["artifacts"]
    for plan in wp.generate(4, 4, personas)[1]:
        if plan["recipe"] in HARD:
            for step in plan["steps"]:
                for message in step["messages"]:
                    texts.append(message["task"])
                    for m in message["mentions"]:
                        texts += m["states"]
    meta = GENERATED / "meta.jsonl"
    if meta.exists():
        recipes = {json.loads(l)["case"]: json.loads(l)["recipe"] for l in meta.read_text().splitlines() if l.strip()}
        for file in GENERATED.glob("*.json"):
            for case in json.loads(file.read_text(encoding="utf-8")):
                if recipes.get(case["name"], "").rsplit("-", 1)[0] in HARD or recipes.get(case["name"]) in HARD:
                    texts += [m for step in case["steps"] for m in step["messages"]]
    return texts


class PhraseTest(unittest.TestCase):
    def test_phrases_are_runs_of_words(self):
        self.assertEqual(phrases("One two, three FOUR five"), {"one two three four", "two three four five"})
        self.assertEqual(phrases("too short"), set())

    def test_the_recipes_have_texts_to_check(self):
        self.assertTrue(recipe_texts())

    @unittest.skipUnless(os.environ.get("CONSTRUCT_EVAL_REAL_SET"), "CONSTRUCT_EVAL_REAL_SET names no local file")
    def test_no_recipe_text_holds_a_phrase_of_a_real_extract(self):
        real = real_phrases(os.environ["CONSTRUCT_EVAL_REAL_SET"])
        self.assertTrue(real)
        hits = sum(1 for text in recipe_texts() if phrases(text) & real)
        # Counts only: the phrase is never printed.
        self.assertEqual(hits, 0, f"{hits} recipe texts hold a phrase of a real extract")


if __name__ == "__main__":
    unittest.main()
