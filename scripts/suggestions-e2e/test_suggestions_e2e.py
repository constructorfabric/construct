#!/usr/bin/env python3
"""Tests of the suggestions script; they run on any machine, with no window and no agent touched.

    python3 -m unittest discover -s scripts/suggestions-e2e
"""

import contextlib
import dataclasses
import datetime
import io
import json
import random
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import suggestions_e2e as e2e  # noqa: E402
from reference_session import FakeClock, FakeMac  # noqa: E402

HERE = Path(__file__).resolve().parent
WINDOW = "colleague-request-in-window"
IDEA = "own-idea-in-claude-chat"


def settings_file(folder: Path, **change) -> Path:
    """The example settings in `folder`, with one run a scenario unless `change` says else. The
    chat is any command on the PATH, in a folder that exists."""
    raw = json.loads((HERE / "settings.example.json").read_text())
    raw["work_dir"] = str(folder / "work")
    raw["socket"] = str(folder / "agent.sock")
    raw["chat"] = [sys.executable]
    raw["chat_dir"] = str(folder / "chat")
    (folder / "chat").mkdir(exist_ok=True)
    raw.update(runs=1, passes=1)
    raw.update(change)
    path = folder / "settings.json"
    path.write_text(json.dumps(raw))
    return path


def agent_time(at: float) -> str:
    """A time as the agent writes it: UTC, nine digits after the second, and Z."""
    t = datetime.datetime.fromtimestamp(at, datetime.UTC)
    return f"{t:%Y-%m-%dT%H:%M:%S}.{t.microsecond:06d}000Z"


class FakeAgent(e2e.Agent):
    """An agent behind the real client: it answers the socket lines with the JSON the agent sends.
    It keeps the text of the note `read_after` seconds after it comes to the front (never when
    `read_after` is None), and nothing from the other place, whose text it has seen before; with
    `stray_read`, it keeps the text of the window before that many seconds after the note was
    opened. It lists the planted request `after` looks after it read it, or after it was typed
    into a chat, and ends a run with `run`, or refuses it with `run_error`. `card` changes the
    suggestion it lists."""

    def __init__(
        self,
        desk,
        after=3,
        run=None,
        run_error="",
        card=None,
        others=(),
        old_quote="an earlier request",
        screen=None,
        read_after=5.0,
        stray_read=None,
    ):
        super().__init__(Path("/nonexistent/agent.sock"))
        self.desk = desk
        self.screen = screen if screen is not None else {"text": {"state": "collecting"}}
        self.read_after = read_after
        self.stray_read = stray_read
        # A text it kept before the run.
        self.read_at = desk.clock.now() - 30
        # The planted text it has read, the one it is listing a card for, and how many cards.
        self.read_planted: str | None = None
        self.looking_at: str | None = None
        self.looks_now = 0
        self.cards = 0
        self.after = after
        self.listed: list[dict] = [{"id": "old", "quote": old_quote, "choices": [{"id": "do_it"}]}]
        self.others = list(others)
        self.card = card or {}
        self.answer = run if run is not None else {"status": "done", "message": "ok", "skills": ["search-history"]}
        self.run_error = run_error
        self.asked: list[str] = []

    def exchange(self, line, timeout):
        command, _, argument = line.partition(" ")
        if command == "suggestions-all":
            self.asked.append("suggestions-all")
            return json.dumps({"suggestions": self.look()}).encode()
        if command == "status":
            self.asked.append("status")
            return json.dumps({"screen": self.read_screen()}).encode()
        if command == "suggestion-run":
            request = json.loads(argument)
            self.asked.append(f"run {request['id']} {request['option']}")
            if self.run_error:
                return json.dumps({"error": self.run_error}).encode()
            card = next(s for s in self.listed if s["id"] == request["id"])
            return json.dumps({"suggestion": {**card, "run": self.answer}}).encode()
        if command == "suggestion-dismiss":
            self.asked.append(f"dismiss {argument}")
            return json.dumps({"id": argument, "state": "dismissed"}).encode()
        return json.dumps({"error": f"unknown command {command}"}).encode()

    def read_screen(self):
        if "text" not in self.screen:
            return self.screen
        now = self.desk.clock.now()
        if self.stray_read is not None and self.desk.planted is not None:
            stray = self.desk.opened_at + self.stray_read
            if now >= stray > self.read_at:
                self.read_at = stray
        if self.read_after is not None and self.desk.in_front() == e2e.TEXTEDIT_BUNDLE:
            due = self.desk.fronted_at + self.read_after
            if now >= due:
                self.read_at = max(self.read_at, due)
                self.read_planted = self.desk.planted
        return {**self.screen, "text": {**self.screen["text"], "last_read": agent_time(self.read_at)}}

    def look(self):
        planted = self.desk.planted
        if planted is not None and planted in (self.read_planted, self.desk.typed):
            if planted != self.looking_at:
                self.looking_at, self.looks_now = planted, 0
                self.cards += 1
            self.looks_now += 1
            if self.looks_now == self.after:
                if self.cards == 1:
                    self.listed.extend(self.others)
                self.listed.append(
                    {
                        "id": "new" if self.cards == 1 else f"new{self.cards}",
                        "quote": planted.split("?")[0],
                        "choices": [{"id": "do_it"}, {"id": "dismiss"}],
                        **self.card,
                    }
                )
        return list(self.listed)


PASS = '{"verdict": "pass", "reason": "it names the day, the count and the report"}'
FAIL = '{"verdict": "fail", "reason": "the report number is missing"}'


class FakeJudge(e2e.Judge):
    """The judge command, answering `answers` in turn (the last one again once they run out);
    an exception in the list is raised instead, as a failed command."""

    def __init__(self, command, timeout, folder, answers=(PASS,)):
        super().__init__(command, timeout, folder)
        self.answers = list(answers)
        self.questions: list[str] = []

    def check(self):
        pass

    def ask(self, question):
        self.questions.append(question)
        answer = self.answers.pop(0) if len(self.answers) > 1 else self.answers[0]
        if isinstance(answer, Exception):
            raise answer
        return answer


class FakeDesk:
    """The windows: a note opened comes to the front `front_after` seconds later (never when
    None); after it was seen in front, something else takes the front `steal_front_for` times;
    with `lock_on_open`, the screen locks once that many were opened (1: the first). A chat's input
    is in `typed`."""

    def __init__(self, clock, steal_front_for=0, front_after=0.0, lock_on_open=0):
        self.clock = clock
        self.calls: list[tuple] = []
        self.front = ""
        self.fronted_at = clock.now()
        self.planted: str | None = None
        self.typed: str | None = None
        self.steal_front_for = steal_front_for
        self.front_after = front_after
        self.lock_on_open = lock_on_open
        self.coming: float | None = None
        self.seen_in_front = False

    def check(self):
        pass

    def bring(self, front):
        self.front = front
        self.fronted_at = self.clock.now()

    def open_note(self, path):
        self.calls.append(("open", path.name))
        self.opened_at = self.clock.now()
        self.planted = path.read_text()
        if self.front_after is not None:
            self.coming = self.opened_at + self.front_after

    def raise_note(self, path):
        self.calls.append(("raise", path.name))
        self.bring(e2e.TEXTEDIT_BUNDLE)

    def close_note(self, path):
        self.calls.append(("close", path.name))

    def go_to(self, app):
        self.calls.append(("go", app))
        self.moved_at = self.clock.now()
        self.bring(app)

    def in_front(self):
        """What is in front now, as the agent sees it."""
        if self.coming is not None and self.clock.now() >= self.coming:
            self.coming = None
            self.bring(e2e.TEXTEDIT_BUNDLE)
        return self.front

    def front_bundle(self):
        if self.in_front() == e2e.TEXTEDIT_BUNDLE:
            if self.steal_front_for > 0 and self.seen_in_front:
                self.steal_front_for -= 1
                self.front = "com.other.app"
            self.seen_in_front = True
        return self.front

    def locked(self):
        opened = sum(c[0] == "open" for c in self.calls)
        return 0 < self.lock_on_open <= opened

    def nudge(self):
        self.calls.append(("nudge", self.clock.now()))


class FakeChat(e2e.Chat):
    """A chat that shows `shows` and passes what it is typed to the desk; with `ends`, it has
    ended at once."""

    def __init__(self, command, folder, desk, shows="? for shortcuts", ends=False):
        super().__init__(command, folder)
        self.desk = desk
        self.shows = shows
        self.ends = ends

    def ended(self):
        return self.ends

    def start(self):
        self.desk.calls.append(("chat", tuple(self.command), self.folder))

    def screen(self):
        return self.shows

    def type(self, text):
        self.desk.calls.append(("type",))
        self.desk.planted = self.desk.typed = text

    def stop(self):
        self.desk.calls.append(("end chat",))


def run_main(
    folder: Path,
    agent_kw=None,
    desk_kw=None,
    argv=("run", "--only", WINDOW),
    settings=None,
    seed=1,
    answers=(PASS,),
    judges=None,
    chat_kw=None,
):
    """Runs the script on the fakes. The judges it made are added to `judges` when it is given."""
    clock = FakeClock()
    desk = FakeDesk(clock, **(desk_kw or {}))
    agents = []
    judges = [] if judges is None else judges

    def make_agent(path):
        agents.append(FakeAgent(desk, **(agent_kw or {})))
        return agents[0]

    def make_judge(command, timeout, folder):
        judges.append(FakeJudge(command, timeout, folder, answers))
        return judges[-1]

    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
        code = e2e.main(
            ["--settings", str(settings or settings_file(folder)), *argv],
            make_agent=make_agent,
            make_desk=lambda: desk,
            make_judge=make_judge,
            make_chat=lambda command, chat_dir: FakeChat(command, chat_dir, desk, **(chat_kw or {})),
            clock=clock,
            rng=random.Random(seed),
        )
    return code, out.getvalue(), agents[0] if agents else None, desk


class RunTest(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())

    def results(self):
        [run] = list((self.folder / "work" / "runs").iterdir())
        return json.loads((run / "results.json").read_text())

    def test_a_request_that_becomes_a_suggestion_and_uses_its_skill_passes(self):
        judges = []
        code, out, agent, desk = run_main(self.folder, judges=judges)
        self.assertEqual(code, 0, out)
        self.assertIn("colleague-request-in-window: 1 of 1 runs passed, 1 needed: pass", out)
        self.assertEqual(agent.asked[-2:], ["run new do_it", "dismiss new"])
        drawn = e2e.run_words(random.Random(1), "Alex", set())
        note = f"Message from {drawn['colleague']}.txt"
        moves = [c for c in desk.calls if c[0] != "nudge"]
        self.assertEqual(moves, [("open", note), ("go", "Finder"), ("close", note)])
        # The name of the settings and the words of the run are in the planted text, and the
        # note is gone.
        self.assertIn("Hi Alex,", desk.planted)
        self.assertIn(f"Thanks, {drawn['colleague']}", desk.planted)
        self.assertIn(f"report {drawn['run']}", desk.planted)
        self.assertEqual(list(self.folder.glob("work/runs/*/*.txt")), [])
        [result] = self.results()
        self.assertTrue(result["passed"])
        self.assertEqual(result["skills"], "used search-history")
        self.assertEqual(result["judge"], "pass: it names the day, the count and the report")
        # The judge read the request, the criteria with the words of the run, the skills and the
        # final message.
        [question] = judges[0].questions
        self.assertIn(desk.planted.strip(), question)
        self.assertIn(f"- It gives the report number {drawn['run']}.", question)
        self.assertIn("The skills the run called: search-history", question)
        self.assertIn("<message>\nok\n</message>", question)

    def test_the_person_moves_on_once_the_note_is_read_and_leaves_the_mac_after_the_other_place(self):
        settings = settings_file(self.folder, waits={"away_s": 30})
        # The card comes a minute after the move, long after the person has left.
        agent_kw = {"read_after": 40, "after": 30}
        code, out, agent, desk = run_main(self.folder, agent_kw=agent_kw, settings=settings)
        self.assertEqual(code, 0, out)
        self.assertGreaterEqual(desk.moved_at - desk.opened_at, 40)
        self.assertLess(desk.moved_at - desk.opened_at, 43)
        # The agent reads a window only while the last input is fresh: a nudge every 20 s, and
        # none once the person has stayed at the other place.
        nudges = [c[1] for c in desk.calls if c[0] == "nudge"]
        self.assertGreaterEqual(len([t for t in nudges if t < desk.moved_at]), 2)
        self.assertTrue(any(t > desk.moved_at for t in nudges))
        self.assertFalse([t for t in nudges if t > desk.moved_at + 30])
        self.assertIn("the Mac is free", out)

    def test_a_note_the_agent_does_not_read_fails_with_no_card_looked_for(self):
        code, out, agent, desk = run_main(self.folder, agent_kw={"read_after": None})
        self.assertEqual(code, 1, out)
        self.assertGreaterEqual(desk.moved_at - desk.opened_at, 120)
        self.assertEqual([c[0] for c in desk.calls if c[0] in ("open", "go", "close")], ["open", "go", "close"])
        # The list is asked by the check and before the planting, and never for the card.
        self.assertEqual(agent.asked.count("suggestions-all"), 2)
        [result] = self.results()
        self.assertEqual(result["time"], "the agent did not read the note in 120 s")

    def test_a_read_before_the_note_comes_to_the_front_is_not_taken_for_its_read(self):
        agent_kw = {"stray_read": 1, "read_after": 5}
        code, out, _, desk = run_main(self.folder, agent_kw=agent_kw, desk_kw={"front_after": 2})
        self.assertEqual(code, 0, out)
        self.assertGreaterEqual(desk.moved_at - desk.opened_at, 7)
        # The note was not raised while it was still coming to the front.
        self.assertNotIn("raise", [c[0] for c in desk.calls])

    def test_a_note_that_never_comes_to_the_front_stops_the_run(self):
        code, out, _, desk = run_main(self.folder, desk_kw={"front_after": None})
        self.assertEqual(code, 2, out)
        self.assertIn(f"{e2e.TEXTEDIT_BUNDLE} did not come to the front in 10 s", out)
        self.assertEqual([c[0] for c in desk.calls if c[0] != "nudge"], ["open", "close"])

    def test_a_screen_that_locks_during_the_run_stops_it(self):
        code, out, _, desk = run_main(self.folder, desk_kw={"lock_on_open": 1})
        self.assertEqual(code, 2, out)
        self.assertIn("the screen locked during the run", out)
        self.assertEqual([c[0] for c in desk.calls if c[0] != "nudge"], ["open", "close"])

    def test_a_colleague_who_asked_before_does_not_ask_again(self):
        _, _, _, first = run_main(self.folder, seed=1)
        _, _, _, second = run_main(self.folder, seed=1)
        asked = (self.folder / "work" / e2e.ASKED).read_text().splitlines()
        self.assertEqual(len(set(asked)), 2)
        self.assertIn(f"Thanks, {asked[0]}", first.planted)
        self.assertIn(f"Thanks, {asked[1]}", second.planted)

    def test_a_run_with_every_colleague_asked_before_stops(self):
        (self.folder / "work").mkdir()
        everyone = [f"{f} {s}" for f in e2e.COLLEAGUES for s in e2e.SURNAMES]
        (self.folder / "work" / e2e.ASKED).write_text("\n".join(everyone) + "\n")
        code, out, _, desk = run_main(self.folder)
        self.assertEqual(code, 2, out)
        self.assertIn("every colleague of the list has asked before", out)
        self.assertEqual(desk.calls, [])

    def test_no_suggestion_fails_and_exits_non_zero(self):
        code, out, agent, _ = run_main(self.folder, agent_kw={"after": 10_000})
        self.assertEqual(code, 1, out)
        self.assertIn("0 of 1 runs passed, 1 needed: FAIL", out)
        self.assertNotIn("run new do_it", agent.asked)
        [result] = self.results()
        self.assertEqual(result["got"], "none")

    def test_a_run_that_did_not_use_the_skill_fails(self):
        run = {"status": "done", "message": "ok", "skills": ["zulip"]}
        code, out, _, _ = run_main(self.folder, agent_kw={"run": run})
        self.assertEqual(code, 1, out)
        [result] = self.results()
        self.assertEqual(result["skills"], "missing search-history (used zulip)")

    def test_a_run_the_judge_fails_fails(self):
        code, out, _, _ = run_main(self.folder, answers=(FAIL,))
        self.assertEqual(code, 1, out)
        [result] = self.results()
        self.assertFalse(result["passed"])
        self.assertEqual(result["judge"], "fail: the report number is missing")

    def test_a_judge_that_does_not_answer_stops_the_script_and_keeps_the_runs_played(self):
        settings = settings_file(self.folder, runs=3, passes=3)
        no_login = e2e.JudgeError("the judge did not answer: claude exited 1: no login")
        code, out, agent, _ = run_main(self.folder, settings=settings, answers=(PASS, no_login))
        self.assertEqual(code, 2, out)
        self.assertIn("not ready: the judge did not answer: claude exited 1: no login", out)
        # The card of the run not judged is dismissed too, and the third Do it is not paid for.
        self.assertEqual(
            [a for a in agent.asked if a.startswith(("run ", "dismiss "))],
            ["run new do_it", "dismiss new", "run new2 do_it", "dismiss new2"],
        )
        # The two runs played are in the report; the second, and the scenario, have no verdict.
        self.assertEqual(
            [(r["run"], r["judge"], r["judged"]) for r in self.results()],
            [
                (1, "pass: it names the day, the count and the report", True),
                (2, "the judge did not answer: claude exited 1: no login", False),
            ],
        )
        report = (next((self.folder / "work" / "runs").iterdir()) / "report.md").read_text()
        [second] = [line for line in report.splitlines() if line.startswith("| colleague-request-in-window | 2 ")]
        self.assertTrue(second.endswith("| not judged |"), second)
        self.assertIn("1 of 2 runs passed, 3 needed: not judged", report)

    def test_a_mac_that_stops_the_script_mid_run_keeps_the_runs_played(self):
        settings = settings_file(self.folder, runs=3, passes=3)
        code, out, _, _ = run_main(self.folder, settings=settings, desk_kw={"lock_on_open": 2})
        self.assertEqual(code, 2, out)
        self.assertIn("the screen locked during the run", out)
        self.assertEqual([(r["run"], r["passed"]) for r in self.results()], [(1, True)])

    def test_a_run_without_the_skill_fails_even_when_the_judge_passes_it(self):
        run = {"status": "done", "message": "ok", "skills": []}
        code, out, _, _ = run_main(self.folder, agent_kw={"run": run})
        self.assertEqual(code, 1, out)
        [result] = self.results()
        self.assertTrue(result["judge"].startswith("pass"))
        self.assertFalse(result["passed"])

    def test_a_scenario_passes_when_enough_of_its_runs_pass(self):
        cases = [
            # (the judge's answers, exit code, the scenario's line)
            ((PASS, FAIL, PASS), 0, "2 of 3 runs passed, 2 needed: pass"),
            ((FAIL, PASS, FAIL), 1, "1 of 3 runs passed, 2 needed: FAIL"),
            # Two passes, or two fails, settle 2 of 3, and the third run is still played.
            ((PASS, PASS, FAIL), 0, "2 of 3 runs passed, 2 needed: pass"),
            ((FAIL, FAIL, PASS), 1, "1 of 3 runs passed, 2 needed: FAIL"),
        ]
        for answers, exit_code, line in cases:
            with self.subTest(answers=answers):
                folder = Path(tempfile.mkdtemp())
                settings = settings_file(folder, runs=3, passes=2)
                code, out, agent, _ = run_main(folder, settings=settings, answers=answers)
                self.assertEqual(code, exit_code, out)
                self.assertEqual(len([a for a in agent.asked if a.startswith("run ")]), 3)
                self.assertIn(f"colleague-request-in-window: {line}", out)

    def test_each_run_of_a_scenario_plants_its_own_request_and_dismisses_its_card(self):
        settings = settings_file(self.folder, runs=3, passes=3)
        code, out, agent, desk = run_main(self.folder, settings=settings)
        self.assertEqual(code, 0, out)
        notes = [c[1] for c in desk.calls if c[0] == "open"]
        self.assertEqual(len(set(notes)), 3)
        self.assertEqual(
            [a for a in agent.asked if a.startswith(("run ", "dismiss "))],
            ["run new do_it", "dismiss new", "run new2 do_it", "dismiss new2", "run new3 do_it", "dismiss new3"],
        )
        self.assertEqual([r["run"] for r in self.results()], [1, 2, 3])

    def test_the_judge_is_asked_again_about_a_message_cut_to_one_line(self):
        run = {"status": "done", "message": "\nThe busiest day was 8 December, 57 sessions.\nReport 4821.", "skills": ["search-history"]}
        run_main(self.folder, agent_kw={"run": run})
        [folder] = list((self.folder / "work" / "runs").iterdir())
        judges = []
        argv = ("judge", str(folder), "--cut")
        code, out, _, _ = run_main(self.folder, argv=argv, answers=(FAIL,), judges=judges)
        self.assertEqual(code, 1, out)
        [question] = judges[0].questions
        self.assertIn("<message>\nThe busiest day was 8 December, 57 sessions.\n</message>", question)
        self.assertIn("| colleague-request-in-window | 1   | fail  | the report number is missing |", out)
        # Without the cut, the whole message is asked about again.
        judges = []
        code, out, _, _ = run_main(self.folder, argv=("judge", str(folder)), judges=judges)
        self.assertEqual(code, 0, out)
        self.assertIn("Report 4821.\n</message>", judges[0].questions[0])

    def test_a_judge_that_does_not_answer_again_is_not_ready(self):
        run_main(self.folder)
        [folder] = list((self.folder / "work" / "runs").iterdir())
        no_login = e2e.JudgeError("the judge did not answer: claude exited 1: no login")
        code, out, _, _ = run_main(self.folder, argv=("judge", str(folder)), answers=(no_login,))
        self.assertEqual(code, 2, out)
        self.assertIn("not ready: the judge did not answer", out)

    def test_the_judge_is_not_asked_again_about_a_run_that_did_not_finish(self):
        run = {"status": "failed", "message": "Claude Code is not there", "skills": []}
        run_main(self.folder, agent_kw={"run": run})
        [folder] = list((self.folder / "work" / "runs").iterdir())
        judges = []
        code, out, _, _ = run_main(self.folder, argv=("judge", str(folder)), judges=judges)
        # No run to judge is not a pass.
        self.assertEqual(code, 1, out)
        self.assertEqual(judges[0].questions, [])

    def test_a_run_kept_without_its_criteria_is_not_judged_again(self):
        run_main(self.folder)
        [folder] = list((self.folder / "work" / "runs").iterdir())
        kept = json.loads((folder / "results.json").read_text())
        kept[0]["criteria"] = []
        (folder / "results.json").write_text(json.dumps(kept))
        judges = []
        code, out, _, _ = run_main(self.folder, argv=("judge", str(folder)), judges=judges)
        self.assertEqual(code, 2, out)
        self.assertIn("a run kept with no request or criteria cannot be judged", out)
        self.assertEqual(judges[0].questions, [])

    def test_a_run_that_failed_fails(self):
        run = {"status": "failed", "message": "Claude Code is not there", "skills": []}
        code, out, _, _ = run_main(self.folder, agent_kw={"run": run})
        self.assertEqual(code, 1, out)
        self.assertIn("the run ended failed", self.results()[0]["skills"])

    def test_a_run_the_agent_refused_fails_and_the_card_is_still_dismissed(self):
        code, out, agent, _ = run_main(self.folder, agent_kw={"run_error": "runs are not available"})
        self.assertEqual(code, 1, out)
        self.assertIn("dismiss new", agent.asked)
        self.assertIn("the run failed: suggestion-run: runs are not available", self.results()[0]["skills"])

    def test_a_card_without_do_it_fails_with_no_run(self):
        card = {"choices": [{"id": "create_task"}, {"id": "dismiss"}]}
        code, out, agent, _ = run_main(self.folder, agent_kw={"card": card})
        self.assertEqual(code, 1, out)
        self.assertNotIn("run new do_it", agent.asked)
        self.assertIn("no do_it on the card (create_task, dismiss)", self.results()[0]["skills"])

    def test_another_new_suggestion_is_not_taken_for_the_planted_one(self):
        other = {"id": "other", "quote": "please water the office plants", "choices": [{"id": "do_it"}]}
        code, out, agent, _ = run_main(self.folder, agent_kw={"others": [other]})
        self.assertEqual(code, 0, out)
        self.assertIn("run new do_it", agent.asked)
        self.assertNotIn("run other do_it", agent.asked)

    def test_a_card_of_the_same_request_from_an_earlier_run_is_not_taken(self):
        earlier = "look through your Claude Code sessions of the last three days"
        code, out, agent, _ = run_main(self.folder, agent_kw={"old_quote": earlier})
        self.assertEqual(code, 0, out)
        self.assertIn("run new do_it", agent.asked)
        self.assertNotIn("run old do_it", agent.asked)

    def test_the_person_is_never_drawn_as_the_colleague(self):
        rng = random.Random(0)
        drawn = {e2e.run_words(rng, "nora", set())["colleague"].split()[0] for _ in range(2000)}
        self.assertNotIn("Nora", drawn)
        self.assertEqual(len(drawn), len(e2e.COLLEAGUES) - 1)

    def test_keep_leaves_the_card(self):
        code, out, agent, _ = run_main(self.folder, argv=("run", "--only", WINDOW, "--keep"))
        self.assertEqual(code, 0, out)
        self.assertNotIn("dismiss new", agent.asked)

    def test_a_window_that_loses_the_front_is_raised_again(self):
        code, out, _, desk = run_main(self.folder, desk_kw={"steal_front_for": 2})
        self.assertEqual(code, 0, out)
        self.assertEqual(len([c for c in desk.calls if c[0] == "raise"]), 2)

    def test_a_window_that_keeps_losing_the_front_stops_the_run(self):
        code, out, _, desk = run_main(self.folder, desk_kw={"steal_front_for": 100})
        self.assertEqual(code, 2, out)
        self.assertIn("something else holds the front", out)
        self.assertEqual([c[0] for c in desk.calls if c[0] in ("open", "close")], ["open", "close"])

    def test_an_idea_typed_into_the_chat_becomes_a_suggestion(self):
        footers = [
            "? for shortcuts",
            # What the relay keeps of the footer in auto mode: the chat draws its spaces as moves.
            "❯ Try\"fixlinterrors\"\n────\n⏵⏵automodeon(shift+tabtocycle)·←foragents",
        ]
        for shows in footers:
            with self.subTest(shows=shows):
                folder = Path(tempfile.mkdtemp())
                code, out, agent, desk = run_main(folder, argv=("run", "--only", IDEA), chat_kw={"shows": shows})
                self.assertEqual(code, 0, out)
                self.assertEqual(
                    [c for c in desk.calls if c[0] != "nudge"],
                    [("chat", (sys.executable,), folder / "chat"), ("type",), ("end chat",)],
                )
                self.assertIn("Let's do it tomorrow", desk.typed)
                self.assertIn("the Mac is free", out)
                self.assertEqual(agent.asked[-2:], ["run new do_it", "dismiss new"])
                [run] = list((folder / "work" / "runs").iterdir())
                [result] = json.loads((run / "results.json").read_text())
                self.assertTrue(result["passed"])

    def test_a_chat_that_does_not_take_input_stops_before_anything_is_typed(self):
        cases = [
            # What the relay keeps of the trust question: the chat draws its spaces as cursor moves.
            ({"shows": "Accessingworkspace:\n\n❯No,exit\nYes,Itrustthisfolder\n\nEntertoconfirm"}, "asks to trust"),
            ({"shows": "Welcome to Claude Code"}, "the chat did not take input in 60 s: 'Welcome to Claude Code'"),
            ({"shows": "", "ends": True}, f"the chat ended before it took input: run `{sys.executable}` in"),
        ]
        for chat_kw, says in cases:
            with self.subTest(says=says):
                folder = Path(tempfile.mkdtemp())
                code, out, _, desk = run_main(folder, argv=("run", "--only", IDEA), chat_kw=chat_kw)
                self.assertEqual(code, 2, out)
                self.assertIn(says, out)
                self.assertEqual([c[0] for c in desk.calls], ["chat", "end chat"])


class SetupTest(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())

    def test_no_settings_file_says_what_to_do(self):
        code, out, agent, _ = run_main(self.folder, settings=self.folder / "missing.json")
        self.assertEqual(code, 2)
        self.assertIn("copy settings.example.json", out)
        self.assertIsNone(agent)

    def test_a_skill_role_with_no_skill_in_the_settings_stops_before_anything_is_planted(self):
        settings = settings_file(self.folder, skills={})
        code, out, agent, desk = run_main(self.folder, settings=settings)
        self.assertEqual(code, 2)
        self.assertIn("no skill for ['history']", out)
        self.assertEqual(desk.calls, [])

    def test_a_word_missing_from_the_settings_stops_the_run(self):
        settings = settings_file(self.folder, words={})
        code, out, _, desk = run_main(self.folder, settings=settings)
        self.assertEqual(code, 2)
        self.assertIn("no word 'person'", out)
        self.assertEqual(desk.calls, [])

    def test_a_python_older_than_3_11_stops_before_anything(self):
        with patch.object(e2e.sys, "version_info", (3, 10, 4)):
            code, out, agent, desk = run_main(self.folder)
        self.assertEqual(code, 2)
        self.assertIn("Python 3.11 or later is needed", out)
        self.assertIsNone(agent)
        self.assertEqual(desk.calls, [])

    def test_an_unknown_settings_key_is_refused(self):
        settings = settings_file(self.folder, jury="x")
        code, out, _, _ = run_main(self.folder, settings=settings)
        self.assertEqual(code, 2)
        self.assertIn("unknown keys ['jury']", out)

    def test_an_unknown_scenario_is_refused(self):
        code, out, _, desk = run_main(self.folder, argv=("run", "--only", "nope"))
        self.assertEqual(code, 2)
        self.assertEqual(desk.calls, [])

    def test_check_touches_nothing(self):
        code, out, agent, desk = run_main(self.folder, argv=("check",))
        self.assertEqual(code, 0, out)
        self.assertEqual(agent.asked, ["suggestions-all", "status"])
        self.assertEqual(desk.calls, [])

    def test_an_agent_that_reads_no_window_stops_the_run_before_anything_is_planted(self):
        screen = {
            "grants": [{"name": "accessibility", "state": "denied"}],
            "text": {"state": "off", "reason": "switched off"},
        }
        code, out, agent, desk = run_main(self.folder, agent_kw={"screen": screen})
        self.assertEqual(code, 2, out)
        self.assertIn(
            "the agent reads no window text: off (switched off); not granted to the agent: accessibility",
            out,
        )
        self.assertEqual(desk.calls, [])

    def test_an_agent_with_no_screen_reader_stops_the_run(self):
        code, out, _, desk = run_main(self.folder, agent_kw={"screen": {}})
        self.assertEqual(code, 2, out)
        self.assertIn("the agent reads no window text: no reader", out)
        self.assertEqual(desk.calls, [])

    def test_the_scenarios_of_the_repository_load(self):
        scenarios = e2e.load_scenarios()
        self.assertTrue(scenarios)
        self.assertTrue(all(s.expect == "suggestion" and s.skills for s in scenarios))

    def test_a_request_for_a_card_without_the_words_of_the_run_is_refused(self):
        for word in ("{run}", "{colleague}"):
            with self.subTest(word=word):
                path = self.folder / "scenarios.json"
                raw = json.loads(e2e.SCENARIOS.read_text())
                raw[0]["text"] = raw[0]["text"].replace(word, "Sam")
                path.write_text(json.dumps(raw))
                with self.assertRaisesRegex(e2e.SetupError, "needs {colleague} and {run}"):
                    e2e.load_scenarios(path)

    def test_a_scenario_with_an_unknown_key_is_refused(self):
        path = self.folder / "scenarios.json"
        raw = json.loads(e2e.SCENARIOS.read_text())
        raw[0]["extra"] = 1
        path.write_text(json.dumps(raw))
        with self.assertRaises(e2e.SetupError):
            e2e.load_scenarios(path)

    def test_a_request_for_a_card_without_criteria_is_refused(self):
        path = self.folder / "scenarios.json"
        raw = json.loads(e2e.SCENARIOS.read_text())
        raw[0]["criteria"] = []
        path.write_text(json.dumps(raw))
        with self.assertRaisesRegex(e2e.SetupError, "needs criteria for the judge"):
            e2e.load_scenarios(path)

    def test_runs_and_passes_that_are_not_whole_numbers_from_1_to_runs_are_refused(self):
        for runs, passes in ((2, 3), (3, 0), ("3", 2), (3, 1.5), (True, 1)):
            with self.subTest(runs=runs, passes=passes):
                settings = settings_file(self.folder, runs=runs, passes=passes)
                code, out, _, desk = run_main(self.folder, settings=settings)
                self.assertEqual(code, 2, out)
                self.assertIn("`passes` must be a whole number from 1 to `runs`", out)
                self.assertEqual(desk.calls, [])

    def test_a_judge_or_chat_command_that_is_not_a_list_of_strings_is_refused(self):
        for key in ("judge", "chat"):
            for command in ("claude -p --model sonnet", [], ["claude", 1]):
                with self.subTest(key=key, command=command):
                    settings = settings_file(self.folder, **{key: command})
                    code, out, _, desk = run_main(self.folder, settings=settings)
                    self.assertEqual(code, 2, out)
                    self.assertIn(f"`{key}` must be a list of strings", out)
                    self.assertEqual(desk.calls, [])

    def test_with_no_runs_passes_judge_or_chat_set_the_defaults_hold(self):
        raw = json.loads((HERE / "settings.example.json").read_text())
        for key in ("runs", "passes", "judge", "chat", "chat_dir"):
            del raw[key]
        raw["work_dir"] = str(self.folder / "work")
        path = self.folder / "settings.json"
        path.write_text(json.dumps(raw))
        settings = e2e.load_settings(path)
        self.assertEqual((settings.runs, settings.passes), (3, 2))
        self.assertEqual(
            settings.judge,
            ("claude", "-p", "--model", "sonnet", "--tools", "", "--strict-mcp-config", "--no-session-persistence"),
        )
        self.assertEqual(settings.chat, ("claude", "--model", "haiku", "--tools", "", "--strict-mcp-config"))
        self.assertEqual(settings.chat_dir, self.folder / "work" / "chat")

    def test_a_chat_that_cannot_start_stops_a_chat_run_before_anything_and_not_a_window_run(self):
        cases = [
            ({"chat": ["no-such-chat-command"]}, "the chat command no-such-chat-command is not on the PATH"),
            ({"chat_dir": "/nonexistent/chat"}, "no chat folder /nonexistent/chat: make it, run `claude` there once"),
        ]
        for change, says in cases:
            with self.subTest(says=says):
                settings = settings_file(self.folder, **change)
                code, out, agent, desk = run_main(self.folder, argv=("run", "--only", IDEA), settings=settings)
                self.assertEqual(code, 2, out)
                self.assertIn(says, out)
                self.assertIsNone(agent)
                self.assertEqual(desk.calls, [])
                code, out, _, _ = run_main(self.folder, settings=settings)
                self.assertEqual(code, 0, out)

    def test_an_agent_that_reads_no_window_does_not_stop_a_chat_run(self):
        screen = {"text": {"state": "off", "reason": "switched off"}}
        code, out, _, _ = run_main(self.folder, argv=("run", "--only", IDEA), agent_kw={"screen": screen})
        self.assertEqual(code, 0, out)

    def test_a_note_needs_a_title_and_an_idea_has_none(self):
        raw = json.loads(e2e.SCENARIOS.read_text())
        ways = {s["way"]: n for n, s in enumerate(raw)}
        for way, title in (("window", ""), ("chat", "An idea")):
            with self.subTest(way=way):
                changed = json.loads(e2e.SCENARIOS.read_text())
                changed[ways[way]]["title"] = title
                path = self.folder / "scenarios.json"
                path.write_text(json.dumps(changed))
                with self.assertRaisesRegex(e2e.SetupError, "a note needs a title, an idea has none"):
                    e2e.load_scenarios(path)

    def test_the_judge_waits_as_long_as_the_settings_say(self):
        judges = []
        settings = settings_file(self.folder, waits={"judge_s": 7})
        code, out, _, _ = run_main(self.folder, argv=("check",), settings=settings, judges=judges)
        self.assertEqual(code, 0, out)
        self.assertEqual(judges[0].timeout, 7.0)

    def test_a_criterion_with_a_word_the_settings_lack_stops_before_anything_is_planted(self):
        scenario = e2e.load_scenarios()[0]
        thanks = dataclasses.replace(scenario, criteria=("It thanks {boss}.",))
        with patch.object(e2e, "load_scenarios", return_value=[thanks]):
            code, out, _, desk = run_main(self.folder)
        self.assertEqual(code, 2, out)
        self.assertIn("no word 'boss'", out)
        self.assertEqual(desk.calls, [])
        # No colleague is used up.
        self.assertFalse((self.folder / "work" / e2e.ASKED).exists())


class JudgeTest(unittest.TestCase):
    def test_the_verdict_is_read_strictly(self):
        cases = [
            (PASS, (True, "it names the day, the count and the report")),
            (FAIL, (False, "the report number is missing")),
            ('Here it is:\n{"verdict": "pass", "reason": "all met"}\n', (True, "all met")),
            ("It looks fine to me, a pass.", (False, "the judge gave no verdict: 'It looks fine to me, a pass.'")),
            ('{"verdict": "maybe", "reason": "unsure"}', (False, "the judge gave no verdict: '{\"verdict\": \"maybe\", \"reason\": \"unsure\"}'")),
            ('{"verdict": "pass", "reason": ', (False, "the judge gave no verdict: '{\"verdict\": \"pass\", \"reason\":'")),
            ("[1, 2]", (False, "the judge gave no verdict: '[1, 2]'")),
            ("", (False, "the judge gave no verdict: ''")),
        ]
        for answer, expected in cases:
            with self.subTest(answer=answer):
                self.assertEqual(tuple(e2e.read_verdict(answer)), expected)

    def test_the_command_reads_the_question_on_its_input_in_its_own_empty_folder(self):
        folder = Path(tempfile.mkdtemp()).resolve() / "judge"
        script = "import os, sys; print(os.getcwd()); print(os.listdir('.')); print(sys.stdin.read())"
        judge = e2e.Judge((sys.executable, "-c", script), 10, folder)
        cwd, listed, question = judge.ask("the question").splitlines()
        self.assertEqual(Path(cwd).resolve(), folder)
        self.assertEqual(listed, "[]")
        self.assertEqual(question, "the question")

    def test_the_judge_starts_with_the_environment_the_agent_gives_its_runs(self):
        script = "import json, os; print(json.dumps(sorted(k for k in os.environ if k.upper().startswith(('ANTHROPIC', 'CLAUDE', 'ELECTRON', 'KEEP')))))"
        judge = e2e.Judge((sys.executable, "-c", script), 10, Path(tempfile.mkdtemp()))
        parent = {
            "ANTHROPIC_API_KEY": "sk-test",
            "anthropic_base_url": "http://localhost",
            "CLAUDE_CODE_ENTRYPOINT": "claude-vscode",
            "CLAUDE_CODE_SESSION_ID": "s",
            "CLAUDECODE": "1",
            "ELECTRON_RUN_AS_NODE": "1",
            "CLAUDE_CONFIG_DIR_KEEP": "kept",
            "KEEP_ME": "kept",
        }
        with patch.dict(e2e.os.environ, parent, clear=True):
            answer = judge.ask("q")
        self.assertEqual(json.loads(answer), ["CLAUDE_CONFIG_DIR_KEEP", "KEEP_ME"])

    def test_a_command_that_fails_or_does_not_answer_in_time_is_a_judge_not_ready(self):
        cases = [
            ((sys.executable, "-c", "import sys; sys.exit('no login')"), 10, "exited 1: no login"),
            ((sys.executable, "-c", "import time; time.sleep(5)"), 0.2, "timed out"),
        ]
        for command, timeout, says in cases:
            with self.subTest(says=says):
                with self.assertRaisesRegex(e2e.JudgeError, f"the judge did not answer: .*{says}"):
                    e2e.Judge(command, timeout, Path(tempfile.mkdtemp())).verdict("q")

    def test_a_judge_that_is_not_installed_stops_the_run(self):
        with self.assertRaisesRegex(e2e.SetupError, "no-such-judge-command is not on the PATH"):
            e2e.Judge(("no-such-judge-command",), 10, Path(tempfile.mkdtemp())).check()


class RefusingMac(FakeMac):
    """The reference session's Mac when the person has not granted Automation."""

    def osa(self, script, args):
        raise RuntimeError("osascript failed: Not authorized to send Apple events to Finder. (-1743)")


class DeskTest(unittest.TestCase):
    def setUp(self):
        self.desk = e2e.Desk(RefusingMac(FakeClock()))

    def test_a_refused_apple_event_stops_the_run_with_what_to_grant(self):
        with self.assertRaisesRegex(e2e.SetupError, "Not authorized.*Automation of TextEdit and of the away app"):
            self.desk.go_to("Finder")

    def test_another_apple_event_error_is_not_called_a_missing_grant(self):
        missing = RuntimeError("osascript failed: Can't get window 1 whose name = \"x.txt\". (-1719)")
        with patch.object(RefusingMac, "osa", side_effect=missing):
            with self.assertRaises(e2e.SetupError) as raised:
                self.desk.close_note(Path("/nonexistent/x.txt"))
        self.assertIn("(-1719)", str(raised.exception))
        self.assertNotIn("Automation", str(raised.exception))

    def test_a_note_that_does_not_open_stops_the_run(self):
        refused = subprocess.CalledProcessError(1, ["open"])
        with patch.object(e2e.subprocess, "run", side_effect=refused):
            with self.assertRaisesRegex(e2e.SetupError, "TextEdit did not open the note"):
                self.desk.open_note(Path("/nonexistent/note.txt"))


class AgentSocketTest(unittest.TestCase):
    """The client against a real Unix socket that answers one line and closes, as the agent does."""

    def setUp(self):
        self.answer = b""
        self.lines: list[bytes] = []
        test = self

        class Answer(socketserver.StreamRequestHandler):
            def handle(self):
                test.lines.append(self.rfile.readline())
                self.wfile.write(test.answer)

        path = Path(tempfile.mkdtemp()) / "agent.sock"
        self.server = socketserver.UnixStreamServer(str(path), Answer)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.agent = e2e.Agent(path)

    def test_a_long_answer_is_read_to_the_end(self):
        cards = [{"id": str(n), "quote": "x" * 100} for n in range(2000)]
        self.answer = json.dumps({"suggestions": cards}).encode() + b"\n"
        self.assertEqual(self.agent.suggestions(), cards)
        self.assertEqual(self.lines, [b"suggestions-all\n"])

    def test_an_error_answer_is_an_agent_error(self):
        self.answer = b'{"error": "suggestions are not available"}\n'
        with self.assertRaisesRegex(e2e.AgentError, "suggestions-all: suggestions are not available"):
            self.agent.suggestions()

    def test_an_answer_that_is_not_json_is_an_agent_error(self):
        self.answer = b"busy\n"
        with self.assertRaisesRegex(e2e.AgentError, "suggestions-all: not JSON"):
            self.agent.suggestions()

    def test_no_agent_is_an_agent_error(self):
        with self.assertRaisesRegex(e2e.AgentError, "status: "):
            e2e.Agent(Path(tempfile.mkdtemp()) / "none.sock").status()


# The chat stand-in: it shows the prompt line of Claude Code, then answers the line typed with
# what it was started with, and ends on /exit.
CHAT = """
import json, os
print("? for shortcuts", flush=True)
line = input()
keys = sorted(k for k in os.environ if k.upper().startswith(("ANTHROPIC", "CLAUDE", "KEEP")))
size = os.get_terminal_size()
print(f"got {line} in {os.getcwd()} at {size.columns}x{size.lines} with {json.dumps(keys)}", flush=True)
input()
"""


class ChatTest(unittest.TestCase):
    """The chat through the real relay of the reference session, in a real pseudo-terminal."""

    def shown(self, chat, text, seconds=10.0):
        end = time.monotonic() + seconds
        while text not in chat.screen():
            if time.monotonic() > end:
                self.fail(f"{text!r} not shown: {chat.screen()!r}")
            time.sleep(0.1)
        return chat.screen()

    def test_the_text_is_typed_in_the_chat_folder_without_a_parent_session(self):
        folder = Path(tempfile.mkdtemp()).resolve()
        chat = e2e.Chat((sys.executable, "-c", CHAT), folder)
        parent = {
            "PATH": e2e.os.environ["PATH"],
            "CLAUDECODE": "1",
            "CLAUDE_CODE_ENTRYPOINT": "claude-vscode",
            "ANTHROPIC_API_KEY": "sk-test",
            "KEEP_ME": "kept",
        }
        with patch.dict(e2e.os.environ, parent, clear=True):
            chat.start()
        try:
            self.shown(chat, "for shortcuts")
            chat.type("an idea")
            shown = self.shown(chat, "got an idea")
        finally:
            chat.stop()
        self.assertIn(f'got an idea in {folder} at 120x40 with ["KEEP_ME"]', shown)
        self.assertEqual(chat.process.returncode, 0)

    def test_a_cursor_move_cut_between_two_reads_is_not_shown(self):
        # The footer of the chat in auto mode, with the move it draws for a space cut in two.
        footer = (
            "import sys, time\n"
            "sys.stdout.write('(shift+tab to\\x1b[3'); sys.stdout.flush(); time.sleep(0.5)\n"
            "sys.stdout.write('3Gcycle)\\n'); sys.stdout.flush(); input()\n"
        )
        chat = e2e.Chat((sys.executable, "-c", footer), Path(tempfile.mkdtemp()))
        chat.start()
        try:
            shown = self.shown(chat, "cycle)")
        finally:
            chat.stop()
        self.assertIn("(shift+tab tocycle)", shown)

    def test_a_chat_that_is_not_there_shows_nothing_and_takes_no_input(self):
        chat = e2e.Chat((sys.executable,), Path(tempfile.mkdtemp()))
        self.assertEqual(chat.screen(), "")
        with self.assertRaisesRegex(e2e.SetupError, "the chat took no input"):
            chat.type("an idea")
        chat.stop()


class MatchTest(unittest.TestCase):
    def test_a_quote_mostly_from_the_planted_text_is_the_planted_one(self):
        planted = "Hi Alex, could you look through your Claude Code sessions of the last three days"
        self.assertTrue(e2e.is_planted({"quote": "look through your Claude Code sessions"}, planted))
        self.assertFalse(e2e.is_planted({"quote": "water the office plants"}, planted))
        self.assertFalse(e2e.is_planted({"quote": ""}, planted))

    def test_the_skills_check_names_what_is_missing(self):
        self.assertEqual(e2e.check_skills(["a"], ["a", "b"]), (True, "used a, b"))
        self.assertEqual(e2e.check_skills(["a"], []), (False, "missing a (used none)"))


if __name__ == "__main__":
    unittest.main()
