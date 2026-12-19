#!/usr/bin/env python3
"""Tests for build_set.py and audit_set.py on made-up cases. Run: python3 -I scripts/memory-cases/test_build_set.py"""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import audit_set  # noqa: E402
import build_set  # noqa: E402

TYPES = ["project", "product", "activity", "team"]
WAYS = ["plain", "short", "context", "plain"]


def make_run(folder, personas=("pm", "dev"), n=40):
    folder.mkdir(parents=True)
    meta, by = [], {p: [] for p in personas}
    for p in personas:
        for i in range(n):
            kind = TYPES[i % 4]
            way = WAYS[i % 4]
            name = f"s1-{p}-w0-{way}-{kind}-{i}"
            expect = [] if i % 10 == 9 else [{"type": kind, "value": f"Val{i}"}]
            case = {"name": name, "folder": "/f", "kinds": [kind], "steps": [{"messages": ["a"]}] * (1 + i % 3 // 2),
                    "expect": expect, "forbid": []}
            by[p].append(case)
            meta.append({"case": name, "persona": p, "recipe": f"{way}-{kind}", "ways": [way], "steps": len(case["steps"]),
                         "mentions": [{"type": kind, "value": f"Val{i}", "ways": [way]}] if expect else [],
                         "verdict": "agree" if i % 7 else "disagree", "reader": [], "problems": []})
    for p, cases in by.items():
        (folder / f"{p}.json").write_text(json.dumps(cases))
    (folder / "meta.jsonl").write_text("\n".join(json.dumps(m) for m in meta) + "\n")


class BuildSet(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        make_run(self.root / "run")

    def tearDown(self):
        self.tmp.cleanup()

    def test_only_agreed_cases_are_taken_and_the_pick_is_stratified_and_repeatable(self):
        chosen, meta, smoke = build_set.build([self.root / "run"], per_persona=20, smoke=6, total_type=8)
        again = build_set.build([self.root / "run"], per_persona=20, smoke=6, total_type=8)
        self.assertEqual([c["name"] for c in chosen["pm"]], [c["name"] for c in again[0]["pm"]])
        self.assertEqual(smoke, again[2])
        for persona, cases in chosen.items():
            self.assertEqual(len(cases), 20)
            self.assertTrue(all(meta[c["name"]]["verdict"] == "agree" for c in cases))
            kinds = {t for c in cases for t in build_set.types_of(c)}
            self.assertEqual(kinds, set(TYPES))
            interesting = sum(build_set.is_interesting(meta[c["name"]]) for c in cases)
            self.assertGreaterEqual(interesting, 8)
            self.assertTrue(any(len(c["steps"]) > 1 for c in cases))
            self.assertTrue(any(not c["expect"] for c in cases))
        self.assertEqual(len(smoke), 12)
        self.assertTrue(set(smoke) <= {c["name"] for cs in chosen.values() for c in cs})

    def test_files_and_the_audit(self):
        chosen, meta, smoke = build_set.build([self.root / "run"], per_persona=20, smoke=6, total_type=8)
        out = self.root / "set"
        build_set.write(out, chosen, meta, smoke)
        version = json.loads((out / "VERSION").read_text())
        self.assertEqual((version["cases"], version["smoke"]), (40, 12))
        self.assertEqual(len((out / "smoke.txt").read_text().split()), 12)
        report = self.root / "audit.md"
        self.assertEqual(audit_set.main(["x", str(out), str(report), "--cases", "10"]), 0)
        text = report.read_text()
        self.assertEqual(text.count("\n## "), 10)
        self.assertIn("Blind reader said", text)
        cases, _ = audit_set.load(out)
        picked = audit_set.pick(cases, 10, 1)
        self.assertEqual(len(picked), 10)
        self.assertGreaterEqual(sum(c["name"].startswith("s1-pm") for c in picked), 2)


if __name__ == "__main__":
    unittest.main()
