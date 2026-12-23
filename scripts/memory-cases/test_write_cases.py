#!/usr/bin/env python3
"""Tests of the writer, the check of its messages, the blind reader and the comparison.

    python3 -I -m unittest discover -s scripts/memory-cases

A scripted writer and a scripted reader stand in for the models: no test starts `claude` or `codex`.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import write_cases as wc  # noqa: E402
import world_plans as wp  # noqa: E402

PERSONAS = wp.load_personas()


def plans_of(persona="developer", worlds=1):
    return wp.generate(1, worlds, {persona: PERSONAS[persona]})[1]


def good_answer(plan, mutate=None):
    """What a faithful writer returns: each message holds the surfaces of its mentions."""
    steps = []
    for si, step in enumerate(plan["steps"]):
        messages = []
        for mi, message in enumerate(step["messages"]):
            sentences, support = [], []
            for m in message["mentions"]:
                sentence = f"Please look at {m['surface'] or m['value']} today."
                sentences.append(sentence)
                support.append({"entity": m["entity"], "sentence": sentence})
            messages.append({"text": " ".join(sentences), "support": support})
        steps.append({"messages": messages})
    answer = {"steps": steps}
    if mutate:
        mutate(answer)
    return json.dumps(answer)


def reader_for(plan, texts_of_plan=None):
    """A reader that lists exactly the plan's nameable entities."""
    return json.dumps({"entities": [
        {"type": e["type"], "value": e["value"], "sentence": "x"} for e in plan["expect"]
    ]})


class Writer:
    def __init__(self, plans, mutate=None, fail_first=0):
        self.by_prompt = {wc.writer_prompt(p): p for p in plans}
        self.mutate, self.calls, self.fail_first = mutate, 0, fail_first

    def __call__(self, prompt):
        self.calls += 1
        if self.calls <= self.fail_first:
            raise wc.CallFailed("down")
        return "```json\n" + good_answer(self.by_prompt[prompt], self.mutate) + "\n```"


class CheckWritten(unittest.TestCase):
    def setUp(self):
        self.plan = next(p for p in plans_of() if p["recipe"] == "plain-project")

    def test_faithful_answer_passes(self):
        texts, problems = wc.check_written(self.plan, json.loads(good_answer(self.plan)))
        self.assertEqual(problems, [])
        self.assertIn(self.plan["expect"][0]["value"], texts[0][0])

    def test_sentence_that_is_not_verbatim_fails(self):
        def bend(a):
            a["steps"][0]["messages"][0]["support"][0]["sentence"] += " (changed)"
        _, problems = wc.check_written(self.plan, json.loads(good_answer(self.plan, bend)))
        self.assertTrue(any("not in the message" in p for p in problems))

    def test_unsupported_mention_fails(self):
        def drop(a):
            a["steps"][0]["messages"][0]["support"] = []
        texts, problems = wc.check_written(self.plan, json.loads(good_answer(self.plan, drop)))
        self.assertIsNone(texts)
        self.assertTrue(any("no supporting sentence" in p for p in problems))

    def test_sentence_without_the_surface_fails(self):
        def swap(a):
            m = a["steps"][0]["messages"][0]
            m["text"] = "Something else. " + m["text"]
            m["support"][0]["sentence"] = "Something else."
        _, problems = wc.check_written(self.plan, json.loads(good_answer(self.plan, swap)))
        self.assertTrue(any("holds" in p for p in problems))

    def test_avoided_name_fails(self):
        plan = next(p for p in plans_of() if p["recipe"].startswith("context-part"))
        avoid = plan["steps"][0]["messages"][0]["mentions"][0]["avoid"][0]

        def leak(a):
            m = a["steps"][0]["messages"][0]
            m["text"] += f" It is the {avoid} one."
        _, problems = wc.check_written(plan, json.loads(good_answer(plan, leak)))
        self.assertTrue(any("the message holds" in p for p in problems))

    def test_wrong_shape_fails(self):
        for answer in (None, {}, {"steps": []}, {"steps": [{"messages": []}]}):
            texts, problems = wc.check_written(self.plan, answer)
            self.assertIsNone(texts)
            self.assertTrue(problems)


class WritePlan(unittest.TestCase):
    def setUp(self):
        self.plan = plans_of()[0]

    def test_writes_once(self):
        writer = Writer([self.plan])
        texts, note = wc.write_plan(self.plan, writer)
        self.assertEqual((writer.calls, note), (1, ""))
        self.assertTrue(texts)

    def test_tries_once_more_then_drops(self):
        writer = Writer([self.plan], mutate=lambda a: a["steps"][0]["messages"][0].update(support=[]))
        texts, note = wc.write_plan(self.plan, writer)
        self.assertIsNone(texts)
        self.assertEqual(writer.calls, 2)
        self.assertIn("no supporting sentence", note)

    def test_second_try_can_pass(self):
        writer = Writer([self.plan], fail_first=1)
        texts, _ = wc.write_plan(self.plan, writer)
        self.assertEqual(writer.calls, 2)
        self.assertTrue(texts)


class Reader(unittest.TestCase):
    def test_reader_prompt_holds_the_messages_only(self):
        plan = next(p for p in plans_of() if p["recipe"] == "plain-project")
        texts = [["Look at Zorkan Launch."]]
        prompt = wc.reader_prompt(texts)
        self.assertIn("Zorkan Launch", prompt)
        for secret in (plan["id"], plan["tool"]["name"], plan["folder"], plan["role"]):
            self.assertNotIn(secret, prompt)
        self.assertNotIn("expect", prompt)

    def test_failed_call_twice_is_no_answer(self):
        calls = []

        def down(prompt):
            calls.append(1)
            raise wc.CallFailed("x")
        self.assertIsNone(wc.read_case([["a"]], down))
        self.assertEqual(len(calls), 2)

    def test_garbage_is_no_answer(self):
        self.assertIsNone(wc.read_case([["a"]], lambda p: "I cannot do that"))
        self.assertIsNone(wc.read_case([["a"]], lambda p: '{"entities": "none"}'))

    def test_parse_keeps_known_types_only(self):
        answer = json.dumps({"entities": [
            {"type": "project", "value": "A B", "sentence": "see A B"},
            {"type": "weather", "value": "rain", "sentence": ""}, {"type": "team", "value": " "},
        ]})
        found = wc.parse_reader(answer, [["see A B"]])
        self.assertEqual([(f["type"], f["value"], f["cited"]) for f in found], [("project", "A B", True)])


class Compare(unittest.TestCase):
    def plan(self, recipe):
        return next(p for p in plans_of(worlds=2) if p["recipe"] == recipe)

    def listing(self, plan, drop=(), add=()):
        found = [{"type": e["type"], "value": e["value"], "sentence": "", "cited": True}
                 for e in plan["expect"] if e["type"] not in drop]
        return found + [{"type": t, "value": v, "sentence": "", "cited": True} for t, v in add]

    def test_agreement(self):
        plan = self.plan("plain-project")
        self.assertEqual(wc.compare(plan, self.listing(plan))["verdict"], "agree")

    def test_short_form_of_a_name_is_the_name(self):
        plan = self.plan("plain-project")
        found = [{"type": "project", "value": plan["expect"][0]["value"].split()[0], "sentence": "", "cited": True}]
        self.assertEqual(wc.compare(plan, found)["verdict"], "agree")

    def test_planned_project_not_found_is_ambiguous(self):
        plan = self.plan("plain-project")
        result = wc.compare(plan, self.listing(plan, drop=("project",)))
        self.assertEqual(result["verdict"], "ambiguous")
        self.assertEqual(result["types"]["project"], "disagree")

    def test_project_found_not_planned_is_ambiguous(self):
        plan = self.plan("plain-person")
        plan = dict(plan, kinds=sorted({*plan["kinds"], "project"}))
        result = wc.compare(plan, self.listing(plan, add=[("project", "Invented Thing")]))
        self.assertEqual(result["verdict"], "ambiguous")

    def test_other_type_disagreement_is_counted_not_ambiguous(self):
        plan = self.plan("plain-person")
        result = wc.compare(plan, self.listing(plan, drop=("person",)))
        self.assertEqual(result["verdict"], "disagree")

    def test_reworded_promise_is_the_promise(self):
        plan = self.plan("plain-commitment")
        fact = plan["entities"][0]["facts"]
        said = f"I still owe {fact['team']} the thing, due {fact['due']}"
        words = [w for w in plan["expect"][0]["value"].split() if w not in (fact["team"], fact["due"], "by", "to")]
        said = f"{' '.join(words[1:])} for {fact['team']} by {fact['due']}"
        found = [{"type": "commitment", "value": said, "sentence": said, "cited": True}]
        self.assertEqual(wc.compare(plan, found)["verdict"], "agree")
        other = [{"type": "commitment", "value": "water the plants", "sentence": "water the plants", "cited": True}]
        self.assertEqual(wc.compare(plan, other)["verdict"], "disagree")

    def test_no_answer_is_never_agreement(self):
        plan = self.plan("plain-project")
        self.assertEqual(wc.compare(plan, None)["verdict"], "none")

    def test_implied_entities_are_not_asked_of_a_blind_reader(self):
        plan = self.plan("context-part")
        result = wc.compare(plan, [])
        self.assertEqual(result["verdict"], "agree")

    def test_forbidden_entity_listed_disagrees(self):
        plan = self.plan("request-project") if any(p["recipe"] == "request-project" for p in plans_of(worlds=2)) else None
        if plan is None:
            self.skipTest("no such plan")
        bad = plan["forbid"][0]
        result = wc.compare(plan, [{"type": bad["type"], "value": bad["value"], "sentence": "", "cited": True}])
        self.assertNotEqual(result["verdict"], "agree")


class Run(unittest.TestCase):
    def test_run_outputs_and_report(self):
        plans = [p for persona in PERSONAS for p in plans_of(persona)][:40]
        by_prompt = {wc.writer_prompt(p): p for p in plans}
        failing = plans[3]["id"]
        lone_down = plans[5]["id"]
        live, peak = [0], [0]
        lock = threading.Lock()

        def writer(prompt):
            plan = by_prompt[prompt]
            if plan["id"] == failing:
                return "no json at all"
            return good_answer(plan)

        def texts_of(plan):
            return [[m["text"] for m in s["messages"]] for s in json.loads(good_answer(plan))["steps"]]

        by_reader_prompt = {wc.reader_prompt(texts_of(p)): p for p in plans}

        def reader(prompt):
            with lock:
                live[0] += 1
                peak[0] = max(peak[0], live[0])
            try:
                plan = by_reader_prompt[prompt]
                if plan["id"] == lone_down:
                    raise wc.CallFailed("down")
                return reader_for(plan)
            finally:
                with lock:
                    live[0] -= 1

        outcomes = wc.run(plans, writer, reader, writer_jobs=3, reader_jobs=2)
        self.assertLessEqual(peak[0], 2)
        self.assertEqual([o["plan"]["id"] for o in outcomes], [p["id"] for p in plans])
        by_id = {o["plan"]["id"]: o for o in outcomes}
        self.assertIsNone(by_id[failing]["case"])
        self.assertEqual(by_id[lone_down]["result"]["verdict"], "none")
        self.assertIsNotNone(by_id[lone_down]["case"])
        with tempfile.TemporaryDirectory() as out:
            wc.write_outputs(outcomes, out)
            out = Path(out)
            names = set()
            for path in out.glob("*.json"):
                persona = path.stem
                for case in json.loads(path.read_text()):
                    self.assertTrue(case["name"].split("-")[1] == persona)
                    self.assertEqual(set(case) - {"profile"}, {"name", "folder", "kinds", "steps", "expect", "forbid"})
                    names.add(case["name"])
            meta = [json.loads(line) for line in (out / "meta.jsonl").read_text().splitlines()]
            self.assertEqual(len(meta), len(plans))
            self.assertNotIn(failing, names)
            # A case with no verdict is not an agreed case: it sits in unread/, never in the persona file.
            lone_name = by_id[lone_down]["case"]["name"]
            self.assertNotIn(lone_name, names)
            unread = [c["name"] for f in (out / "unread").glob("*.json") for c in json.loads(f.read_text())]
            self.assertEqual(unread, [lone_name])
            self.assertIn("| developer |", (out / "report.md").read_text())
            self.assertIn("How the personas read", (out / "report.md").read_text())


@unittest.skipUnless(shutil.which("bwrap"), "bwrap is not installed")
class ReaderGuardTest(unittest.TestCase):
    """The reader's shell must not see the disk: a known file outside its folder cannot be read."""

    def run_guarded(self, script):
        with tempfile.TemporaryDirectory() as work:
            (Path(work) / "inside.txt").write_text("INSIDE", encoding="utf-8")
            done = subprocess.run(
                wc.sandboxed(["/usr/bin/sh", "-c", script], work), capture_output=True, text=True, timeout=60, check=False
            )
        return done

    def test_a_file_outside_the_folder_cannot_be_read(self):
        # The canary sits in /tmp and in $HOME: the two places an extract or a session could be.
        for base in (Path(tempfile.gettempdir()), Path.home()):
            with tempfile.TemporaryDirectory(dir=base) as outside:
                canary = Path(outside) / "canary.txt"
                canary.write_text("SECRET-CANARY", encoding="utf-8")
                done = self.run_guarded(f"cat {canary}")
                self.assertNotEqual(done.returncode, 0)
                self.assertNotIn("SECRET-CANARY", done.stdout + done.stderr)
        done = self.run_guarded("ls -A /home /mnt /root 2>/dev/null; ls -A /tmp")
        self.assertEqual(done.stdout.split(), [])

    def test_the_environment_of_the_host_is_not_readable(self):
        with mock.patch.dict(os.environ, {"READER_TEST_CANARY_TOKEN": "SECRET-ENV-CANARY"}):
            with tempfile.TemporaryDirectory() as folder:
                with mock.patch.object(wc.subprocess, "run", wraps=subprocess.run) as run:
                    # run_codex's own environment argument is what is checked, then a shell is run the same way.
                    with mock.patch.object(wc.shutil, "which", side_effect=lambda n: "/usr/bin/true"):
                        try:
                            wc.run_codex("x")
                        except wc.CallFailed:
                            pass
                    given = run.call_args.kwargs["env"]
                self.assertEqual(given, {"PATH": "/usr/bin:/bin"})
                done = subprocess.run(
                    wc.sandboxed(["/usr/bin/sh", "-c", "cat /proc/1/environ /proc/self/environ"], folder),
                    capture_output=True, text=True, timeout=60, check=False, env=given,
                )
        self.assertNotIn("SECRET-ENV-CANARY", done.stdout + done.stderr)
        self.assertNotIn("READER_TEST_CANARY_TOKEN", done.stdout + done.stderr)

    def test_the_working_folder_is_there_and_can_be_written(self):
        done = self.run_guarded("cat /work/inside.txt && echo x > /work/new.txt")
        self.assertEqual((done.returncode, done.stdout), (0, "INSIDE"))

    def test_the_reader_never_runs_without_the_guard(self):
        with mock.patch.object(wc.shutil, "which", return_value=None):
            with self.assertRaises(wc.CallFailed):
                wc.run_codex("hello")


class KeepLoginTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        d = Path(self.dir.name)
        self.real, self.a, self.b = d / "real.json", d / "a.json", d / "b.json"
        self.old = b'{"token": "old", "id": 1}'
        for f in (self.real, self.a, self.b):
            f.write_bytes(self.old)

    def test_an_unchanged_copy_leaves_the_login(self):
        wc.keep_refreshed_login(self.real, self.a, self.old)
        self.assertEqual(self.real.read_bytes(), self.old)

    def test_a_refreshed_copy_goes_back(self):
        self.a.write_bytes(b'{"token": "new", "id": 1}')
        wc.keep_refreshed_login(self.real, self.a, self.old)
        self.assertEqual(self.real.read_bytes(), b'{"token": "new", "id": 1}')
        self.assertEqual(oct(self.real.stat().st_mode & 0o777), "0o600")
        self.assertEqual(sorted(p.name for p in Path(self.dir.name).glob("real.json*")), ["real.json"])

    def test_a_stale_copy_never_overwrites_a_newer_login(self):
        self.a.write_bytes(b'{"token": "new", "id": 1}')
        wc.keep_refreshed_login(self.real, self.a, self.old)  # reader A finishes first
        wc.keep_refreshed_login(self.real, self.b, self.old)  # reader B never refreshed
        self.assertEqual(self.real.read_bytes(), b'{"token": "new", "id": 1}')

    def test_a_copy_of_another_shape_is_not_kept(self):
        self.a.write_bytes(b"{}")
        wc.keep_refreshed_login(self.real, self.a, self.old)
        self.assertEqual(self.real.read_bytes(), self.old)
        self.a.write_bytes(b"not json")
        wc.keep_refreshed_login(self.real, self.a, self.old)
        self.assertEqual(self.real.read_bytes(), self.old)


class StartingProfile(unittest.TestCase):
    def test_a_plan_with_a_link_gives_its_case_a_profile_that_states_the_link(self):
        plan = next(p for p in plans_of() if p["recipe"] == "context-tracker-ticket")
        case = wc.to_case(plan, [["text"]])
        self.assertEqual(case["profile"][0]["property"], "product")
        key = plan["profile"]["links"][0]["from"]["value"]
        self.assertEqual(case["profile"][1], {
            "property": "ticket", "value": {"id": f"{key}-1"}, "links": [{"kind": "belongs_to", "to": 0}],
        })

    def test_a_ticket_of_a_project_is_seeded_with_a_link_to_the_project(self):
        facts = wc.profile_facts(
            [{"type": "project", "value": "Atlas"}],
            [{"from": {"kind": "ticket", "value": "ATL-7"}, "to": {"type": "project", "value": "Atlas"}}],
        )
        self.assertEqual(facts[0], {"property": "project", "value": {"name": "Atlas"}})
        self.assertEqual(facts[1]["links"], [{"kind": "belongs_to", "to": 0}])
        self.assertEqual(facts[1]["value"], {"id": "ATL-7"})

    def test_a_plan_without_a_link_gives_its_case_no_profile(self):
        plan = next(p for p in plans_of() if p["recipe"].startswith("plain-"))
        self.assertNotIn("profile", wc.to_case(plan, [["text"]]))

    def test_a_commitment_is_seeded_under_an_activity_that_holds_the_link_in_its_summary(self):
        facts = wc.profile_facts(
            [{"type": "commitment", "value": "Finish the test by Friday"}],
            [{"from": {"kind": "part", "value": "maths course"}, "to": {"type": "commitment", "value": "Finish the test by Friday"}}],
        )
        self.assertEqual(facts[0]["property"], "activity")
        self.assertEqual(facts[0]["value"]["name"], "Finish the test by Friday")
        self.assertIn("maths course", facts[0]["value"]["summary"])
        self.assertEqual(facts[1]["property"], "commitment")
        self.assertEqual(facts[1]["value"]["text"], "Finish the test by Friday")
        self.assertEqual(facts[1]["owner"], facts[0]["value"]["name"])

    def test_the_committed_cases_of_the_implied_ways_have_a_profile_and_no_other_does(self):
        directory = Path(__file__).resolve().parents[2] / "agent/tests/eval/generated"
        recipes = {}
        for line in (directory / "meta.jsonl").read_text().splitlines():
            meta = json.loads(line)
            recipes[meta["case"]] = meta["recipe"]
        for persona in ("designer", "developer", "pm", "learner"):
            for case in json.loads((directory / f"{persona}.json").read_text()):
                implied = recipes[case["name"]].startswith(("context-", "ticket-id-", "request-", "passing-work-"))
                self.assertEqual("profile" in case, implied, case["name"])


if __name__ == "__main__":
    unittest.main()
