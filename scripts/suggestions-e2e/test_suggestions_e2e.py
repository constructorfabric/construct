#!/usr/bin/env python3
"""Tests of the suggestions script; they run on any machine, with no window and no agent touched.

    python3 -m unittest discover -s scripts/suggestions-e2e
"""

import contextlib
import datetime
import io
import json
import random
import socketserver
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import suggestions_e2e as e2e  # noqa: E402
from reference_session import FakeClock, FakeMac  # noqa: E402

HERE = Path(__file__).resolve().parent


def settings_file(folder: Path, **change) -> Path:
    raw = json.loads((HERE / "settings.example.json").read_text())
    raw["work_dir"] = str(folder / "work")
    raw["socket"] = str(folder / "agent.sock")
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
    It keeps the text of the note `read_after` seconds after the note comes to the front (never
    when None), and nothing from the other place, whose text it has seen before; with
    `stray_read`, it keeps the text of the window before that many seconds after the note was
    opened. It lists the planted request `after` looks after it read the note, and ends a run
    with `run`, or refuses it with `run_error`. `card` changes the suggestion it lists."""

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
        self.read_note = False
        self.after = after
        self.looks = 0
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
                self.read_note = True
        return {**self.screen, "text": {**self.screen["text"], "last_read": agent_time(self.read_at)}}

    def look(self):
        if self.read_note:
            self.looks += 1
            if self.looks == self.after:
                self.listed.extend(self.others)
                self.listed.append(
                    {
                        "id": "new",
                        "quote": self.desk.planted.split("?")[0],
                        "choices": [{"id": "do_it"}, {"id": "dismiss"}],
                        **self.card,
                    }
                )
        return list(self.listed)


class FakeDesk:
    """The windows: a note opened comes to the front `front_after` seconds later (never when
    None); after it was seen in front, something else takes the front `steal_front_for` times;
    with `lock_on_open`, the screen locks once the note is open."""

    def __init__(self, clock, steal_front_for=0, front_after=0.0, lock_on_open=False):
        self.clock = clock
        self.calls: list[tuple] = []
        self.front = ""
        self.fronted_at = clock.now()
        self.planted: str | None = None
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
        return self.lock_on_open and self.planted is not None

    def nudge(self):
        self.calls.append(("nudge", self.clock.now()))


def run_main(folder: Path, agent_kw=None, desk_kw=None, argv=("run",), settings=None, seed=1):
    clock = FakeClock()
    desk = FakeDesk(clock, **(desk_kw or {}))
    agents = []

    def make_agent(path):
        agents.append(FakeAgent(desk, **(agent_kw or {})))
        return agents[0]

    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
        code = e2e.main(
            ["--settings", str(settings or settings_file(folder)), *argv],
            make_agent=make_agent,
            make_desk=lambda: desk,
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
        code, out, agent, desk = run_main(self.folder)
        self.assertEqual(code, 0, out)
        self.assertIn("1 of 1 passed", out)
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
        code, out, _, desk = run_main(self.folder, desk_kw={"lock_on_open": True})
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
        self.assertIn("0 of 1 passed", out)
        self.assertNotIn("run new do_it", agent.asked)
        [result] = self.results()
        self.assertEqual(result["got"], "none")

    def test_a_run_that_did_not_use_the_skill_fails(self):
        run = {"status": "done", "message": "ok", "skills": ["zulip"]}
        code, out, _, _ = run_main(self.folder, agent_kw={"run": run})
        self.assertEqual(code, 1, out)
        [result] = self.results()
        self.assertEqual(result["skills"], "missing search-history (used zulip)")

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
        code, out, agent, _ = run_main(self.folder, argv=("run", "--keep"))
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
        settings = settings_file(self.folder, judge="x")
        code, out, _, _ = run_main(self.folder, settings=settings)
        self.assertEqual(code, 2)
        self.assertIn("unknown keys ['judge']", out)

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
