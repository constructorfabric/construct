#!/usr/bin/env python3
"""Tests of the suggestions script; they run on any machine, with no window and no agent touched.

    python3 -m unittest discover -s scripts/suggestions-e2e
"""

import contextlib
import dataclasses
import datetime
import html
import io
import json
import random
import re
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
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
    opened. It lists the planted request `after` looks after it read it (never when `after` is
    None), or after it was typed into a chat, and ends a run with `run`, or refuses it with
    `run_error`. `card` changes the suggestion it lists.

    Its passes end every `pass_every` seconds, for `passes_for` seconds (always when None); pass n
    asked and got what `outcomes[n - 1]` changes, and the rest asked one record and got an answer.
    It holds `held_already` requests from the start and `held` more once it read the planted text.
    Once the person moved, and a pass that ended after it read the planted text got an answer, it
    lists a card for each of `cards_for` that the text holds, quoting it, and one for each of
    `elsewhere`, from the person's other work.

    A text planted after the first card, when it would list its card, does what `on_later` says to
    the first one instead: `card` lists a card of its own, `close` takes the first card off the
    list, `change` gives it the quote of the later text, `requote` a new quote with no word of the
    later text, `reword` a quote with no word of either text, and `nothing` leaves it. With
    `then_card`, two looks later it lists a card of the later text too.

    With `skip_first`, it lists no card for the first text planted. `stray` gives the cards of
    other runs, which it lists too, from what the desk has shown."""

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
        pass_every=20.0,
        passes_for=None,
        outcomes=(),
        held_already=0,
        held=0,
        cards_for=(),
        elsewhere=(),
        on_later="card",
        then_card=False,
        skip_first=False,
        stray=None,
    ):
        super().__init__(Path("/nonexistent/agent.sock"))
        self.on_later = on_later
        self.then_card = then_card
        self.skip_first = skip_first
        self.stray = stray
        self.desk = desk
        self.screen = screen if screen is not None else {"text": {"state": "collecting"}}
        self.read_after = read_after
        self.stray_read = stray_read
        self.started = desk.clock.now()
        self.pass_every = pass_every
        self.passes_for = passes_for
        self.outcomes = list(outcomes)
        self.held_already = held_already
        self.held = held
        self.cards_for = list(cards_for)
        self.elsewhere = list(elsewhere)
        # A text it kept before the run.
        self.read_at = desk.clock.now() - 30
        # The planted text it has read and when, the one it is listing a card for, and how many cards.
        self.read_planted: str | None = None
        self.planted_read_at: float | None = None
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
            numbered = list(enumerate(self.passes(), 1))[-10:]
            recent = [{"at": agent_time(at), **self.outcome_of(n)} for n, at in reversed(numbered)]
            held = self.held_already + (self.held if self.read_planted is not None else 0)
            suggestions = {"recent": recent, "held_now": held}
            return json.dumps({"screen": self.read_screen(), "suggestions": suggestions}).encode()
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
        if self.read_after is not None and self.desk.in_front() == self.desk.bundle:
            due = self.desk.fronted_at + self.read_after
            if now >= due:
                self.read_at = max(self.read_at, due)
                if self.read_planted != self.desk.planted:
                    self.planted_read_at = due
                self.read_planted = self.desk.planted
        return {**self.screen, "text": {**self.screen["text"], "last_read": agent_time(self.read_at)}}

    def passes(self):
        """When its passes ended, oldest first."""
        until = self.desk.clock.now()
        if self.passes_for is not None:
            until = min(until, self.started + self.passes_for)
        count = int((until - self.started) // self.pass_every)
        return [self.started + n * self.pass_every for n in range(1, count + 1)]

    def outcome_of(self, n):
        """What pass `n`, from 1, asked and got."""
        changed = self.outcomes[n - 1] if n <= len(self.outcomes) else {}
        return {"asked": 1, "missing": 0, "unreadable": 0, "put_back": 0, "given_up": 0, **changed}

    def looked(self):
        """Whether a pass that ended after it read the planted text got an answer."""
        return self.planted_read_at is not None and any(
            at > self.planted_read_at and o["asked"] and not o["missing"] and not o["put_back"] and not o["given_up"]
            for at, o in ((at, self.outcome_of(n)) for n, at in enumerate(self.passes(), 1))
        )

    def look(self):
        planted = self.desk.planted
        moved = self.desk.moved_at
        if (self.cards_for or self.elsewhere) and self.read_planted is not None and moved is not None:
            if self.looked():
                for n, quote in enumerate(self.cards_for):
                    if quote in self.read_planted:
                        self.listed.append({"id": f"card{n}", "quote": quote, "choices": [{"id": "dismiss"}]})
                for n, quote in enumerate(self.elsewhere):
                    self.listed.append({"id": f"elsewhere{n}", "quote": quote, "choices": [{"id": "dismiss"}]})
                self.cards_for, self.elsewhere = [], []
        if self.after is not None and planted is not None and planted in (self.read_planted, self.desk.typed):
            if planted != self.looking_at:
                self.looking_at, self.looks_now = planted, 0
                self.cards += 1
            self.looks_now += 1
            quote = quote_of(planted)
            if self.looks_now == self.after and self.cards > 1 and self.on_later != "card":
                first = next(s for s in self.listed if s["id"] == "new")
                if self.on_later == "close":
                    self.listed.remove(first)
                elif self.on_later == "change":
                    first["quote"] = quote
                elif self.on_later == "requote":
                    first["quote"] += " again"
                elif self.on_later == "reword":
                    first["quote"] = "A wholly different summary about weather and lunch plans"
            elif self.looks_now == self.after + 2 and self.cards > 1 and self.then_card:
                self.listed.append({"id": f"new{self.cards}", "quote": quote, "choices": [{"id": "dismiss"}]})
            elif self.looks_now == self.after and not (self.skip_first and self.cards == 1):
                if self.cards == 1:
                    self.listed.extend(self.others)
                self.listed.append(
                    {
                        "id": "new" if self.cards == 1 else f"new{self.cards}",
                        "quote": quote,
                        "choices": [{"id": "do_it"}, {"id": "dismiss"}],
                        **self.card,
                    }
                )
        listed = {s["id"] for s in self.listed}
        self.listed += [s for s in (self.stray(self.desk) if self.stray else []) if s["id"] not in listed]
        return list(self.listed)


# The colleague who asked in an earlier session.
EARLIER = "Kai Berg"
# A seed whose second run draws the key of the first, when the keys taken were not drawn again.
SAME_KEY_SEED = 68893


def quote_of(planted):
    """The quote of the fake agent's card of a planted text."""
    return planted.split("?")[0].splitlines()[-1]


def from_earlier_session(desk):
    """A card of the first text planted, as an earlier session's run of it gives it: by a
    colleague who asked with it then, and with another number. Listed once the person moved on."""
    if desk.moved_at is None:
        return []
    quote = re.sub(r"\b\d{4}\b", "1111", quote_of(desk.texts[0]))
    return [{"id": "stray", "from": EARLIER, "quote": quote, "choices": [{"id": "dismiss"}]}]


def naming_no_run(desk):
    """A card of the text planted that names no run: no number and from no colleague of it.
    Listed once the person moved on."""
    if desk.moved_at is None:
        return []
    quote = re.sub(r"\b\d{4}\b", "", quote_of(desk.texts[-1]))
    return [{"id": "nameless", "from": "Someone", "quote": quote, "choices": [{"id": "do_it"}]}]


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
    """The windows: a note, a note in Notes or a page opened comes to the front `front_after`
    seconds later (never when None); after it was seen in front, something else takes the front
    `steal_front_for` times; with `lock_on_open`, the screen locks once that many were opened (1:
    the first). What was opened is in `planted`, with the app it shows in in `bundle`, and a
    chat's input is in `typed`."""

    def __init__(self, clock, steal_front_for=0, front_after=0.0, lock_on_open=0, chrome=True):
        self.clock = clock
        self.chrome = chrome
        self.calls: list[tuple] = []
        self.front = ""
        self.fronted_at = clock.now()
        self.moved_at: float | None = None
        self.bundle = e2e.TEXTEDIT_BUNDLE
        self.planted: str | None = None
        self.typed: str | None = None
        self.steal_front_for = steal_front_for
        self.front_after = front_after
        self.lock_on_open = lock_on_open
        self.coming: float | None = None
        self.seen_in_front = False
        self.texts: list[str] = []
        self.pages: list[str] = []

    def check(self):
        pass

    def has_chrome(self):
        return self.chrome

    def bring(self, front):
        self.front = front
        self.fronted_at = self.clock.now()

    def opened(self, bundle, text):
        self.opened_at = self.clock.now()
        self.bundle = bundle
        self.planted = text
        self.texts.append(text)
        if self.front_after is not None:
            self.coming = self.opened_at + self.front_after

    def open_note(self, path):
        self.calls.append(("open", path.name))
        self.opened(e2e.TEXTEDIT_BUNDLE, path.read_text())

    def raise_note(self, path):
        self.calls.append(("raise", path.name))
        self.bring(e2e.TEXTEDIT_BUNDLE)

    def close_note(self, path):
        self.calls.append(("close", path.name))

    def open_in_notes(self, folder, body):
        self.calls.append(("open", f"Notes/{folder}"))
        self.opened(e2e.NOTES_BUNDLE, body)

    def raise_notes(self):
        self.calls.append(("raise", "Notes"))
        self.bring(e2e.NOTES_BUNDLE)

    def close_in_notes(self, folder):
        self.calls.append(("close", f"Notes/{folder}"))

    def open_page(self, url):
        """Reads the page from its server, as Chrome does, and shows its text, a line for each
        element."""
        self.page_url = url
        self.calls.append(("open", url))
        with urllib.request.urlopen(url, timeout=5) as page:
            self.page_html = page.read().decode()
        self.pages.append(self.page_html)
        body = self.page_html.split("</head>")[-1]
        lines = (line.strip() for line in re.sub(r"<[^>]+>", "\n", body).splitlines())
        self.opened(e2e.CHROME_BUNDLE, html.unescape("\n".join(line for line in lines if line)))

    def raise_page(self):
        self.calls.append(("raise", "Chrome"))
        self.bring(e2e.CHROME_BUNDLE)

    def close_page(self, url):
        self.calls.append(("close", url))

    def go_to(self, app):
        self.calls.append(("go", app))
        self.moved_at = self.clock.now()
        self.bring(app)

    def in_front(self):
        """What is in front now, as the agent sees it."""
        if self.coming is not None and self.clock.now() >= self.coming:
            self.coming = None
            self.bring(self.bundle)
        return self.front

    def front_bundle(self):
        if self.in_front() == self.bundle:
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
        self.texts = {s.name: s.text for s in e2e.load_scenarios()}

    def results(self):
        [run] = list((self.folder / "work" / "runs").iterdir())
        return json.loads((run / "results.json").read_text())

    def test_a_request_that_becomes_a_suggestion_and_uses_its_skill_passes(self):
        judges = []
        code, out, agent, desk = run_main(self.folder, judges=judges)
        self.assertEqual(code, 0, out)
        self.assertIn("colleague-request-in-window: 1 of 1 runs passed, 1 needed: pass", out)
        self.assertEqual(agent.asked[-2:], ["run new do_it", "dismiss new"])
        drawn = e2e.run_words(random.Random(1), "Alex", set(), datetime.date(2025, 12, 11))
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

    def test_a_pm_comment_on_an_issue_page_becomes_a_suggestion(self):
        code, out, agent, desk = run_main(self.folder, argv=("run", "--only", "pm-comment-in-tracker"))
        self.assertEqual(code, 0, out)
        self.assertIn("pm-comment-in-tracker: 1 of 1 runs passed, 1 needed: pass", out)
        drawn = e2e.run_words(random.Random(1), "Alex", set(), datetime.date(2025, 12, 11))
        moves = [c for c in desk.calls if c[0] != "nudge"]
        self.assertEqual([c[0] for c in moves], ["open", "go", "close"])
        self.assertEqual(moves[0][1], moves[2][1])
        self.assertIn(f"<h1>{drawn['key']} Planning report {drawn['run']}</h1>", desk.page_html)
        self.assertIn("<dt>Assignee</dt><dd>Alex</dd>", desk.page_html)
        # The PM's comment is the newest, after the other colleague's, and in view.
        older, newest = desk.page_html.split('<article id="newest">')
        self.assertIn(f"<b>{drawn['other']}</b> commented", older)
        self.assertIn(f"<b>{drawn['colleague']} (PM)</b> commented 5 minutes ago", newest)
        self.assertIn(f"<p>Alex, for the planning report {drawn['run']}:", newest)
        [result] = self.results()
        self.assertTrue(result["passed"])

    def test_a_card_of_an_earlier_run_that_comes_late_is_dismissed_and_the_run_waits_for_its_own(self):
        settings = settings_file(self.folder, runs=2, passes=1)

        def late(desk):
            if len(desk.texts) < 2:
                return []
            return [{"id": "late", "quote": quote_of(desk.texts[0]), "choices": [{"id": "do_it"}, {"id": "dismiss"}]}]

        code, out, agent, desk = run_main(self.folder, settings=settings, agent_kw={"skip_first": True, "stray": late})
        self.assertEqual(code, 0, out)
        self.assertIn("colleague-request-in-window: 1 of 2 runs passed, 1 needed: pass", out)
        # The card of run 1 is dismissed as soon as it is listed, and run 2 waits for its own.
        acts = [a for a in agent.asked if a.startswith(("run ", "dismiss "))]
        self.assertEqual(acts, ["dismiss late", "run new2 do_it", "dismiss new2"])
        first, second = self.results()
        self.assertEqual((first["got"], first["passed"], first["late"]), ("none", False, []))
        self.assertEqual((second["got"], second["passed"]), ("suggestion", True))
        [late_one] = second["late"]
        self.assertRegex(late_one, r"^late card of run 1 after \d+ s$")
        self.assertIn(f"; {late_one} |", out)

    def test_a_card_that_names_no_run_is_dismissed_and_the_run_waits_for_its_own(self):
        # The card that names no run is listed before the run's own.
        code, out, agent, _ = run_main(self.folder, agent_kw={"stray": naming_no_run})
        self.assertEqual(code, 0, out)
        acts = [a for a in agent.asked if a.startswith(("run ", "dismiss "))]
        self.assertEqual(acts, ["dismiss nameless", "run new do_it", "dismiss new"])
        [result] = self.results()
        self.assertEqual((result["passed"], result["late"]), (True, ["a card that names no run"]))

    def test_each_run_shows_an_issue_key_of_its_own(self):
        settings = settings_file(self.folder, runs=2, passes=1)
        # With this seed the second run draws the key of the first, which is drawn again.
        code, out, _, desk = run_main(
            self.folder, settings=settings, argv=("run", "--only", "pm-comment-in-tracker"), seed=SAME_KEY_SEED
        )
        self.assertEqual(code, 0, out)
        keys = [re.search(r"<h1>(PRJ-\d{5}) Planning report (\d+)</h1>", page).groups() for page in desk.pages]
        self.assertEqual(len(keys), 2)
        self.assertNotEqual(keys[0][0], keys[1][0])
        for page, (key, _) in zip(desk.pages, keys, strict=True):
            self.assertIn(f"<title>{key} Planning report", page)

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
        lines = (self.folder / "work" / e2e.ASKED).read_text().splitlines()
        asked = [line.split("\t") for line in lines]
        self.assertEqual([t for _, t in asked], [json.dumps(self.texts["colleague-request-in-window"])] * 2)
        self.assertNotEqual(asked[0][0], asked[1][0])
        self.assertIn(f"Thanks, {asked[0][0]}", first.planted)
        self.assertIn(f"Thanks, {asked[1][0]}", second.planted)

    def test_a_colleague_who_asked_with_another_text_asks_again(self):
        (self.folder / "work").mkdir()
        # Every colleague asked with another text, and all but one with this one too.
        everyone = [f"{f} {s}" for f in e2e.COLLEAGUES for s in e2e.SURNAMES]
        left = everyone[0]
        text = json.dumps(self.texts["colleague-request-in-window"])
        lines = [f"{n}\t{json.dumps(self.texts['pm-comment-in-tracker'])}" for n in everyone]
        lines += [f"{n}\t{text}" for n in everyone if n != left]
        (self.folder / "work" / e2e.ASKED).write_text("\n".join(lines) + "\n")
        code, out, _, desk = run_main(self.folder)
        self.assertEqual(code, 0, out)
        self.assertIn(f"Thanks, {left}", desk.planted)
        last = (self.folder / "work" / e2e.ASKED).read_text().splitlines()[-1]
        self.assertEqual(last, f"{left}\t{text}")

    def test_scenarios_with_the_same_text_share_their_colleagues(self):
        # The four revision scenarios in a Claude Code chat plant the same request.
        names = ("request-done-in-claude-chat", "request-refused-in-claude-chat")
        self.assertEqual(self.texts[names[0]], self.texts[names[1]])
        everyone = [f"{f} {s}" for f in e2e.COLLEAGUES for s in e2e.SURNAMES]
        (self.folder / "work").mkdir()
        lines = [f"{n}\t{json.dumps(self.texts[names[0]])}" for n in everyone]
        (self.folder / "work" / e2e.ASKED).write_text("\n".join(lines) + "\n")
        code, out, _, desk = run_main(self.folder, argv=("run", "--only", names[1]))
        self.assertEqual(code, 2, out)
        self.assertIn("every colleague of the list has asked with this text before", out)

    def test_a_run_with_every_colleague_asked_with_its_text_before_stops(self):
        everyone = [f"{f} {s}" for f in e2e.COLLEAGUES for s in e2e.SURNAMES]
        text = json.dumps(self.texts["colleague-request-in-window"])
        for asked in (everyone, [f"{n}\t{text}" for n in everyone]):
            with self.subTest(asked=asked[0]):
                (self.folder / "work").mkdir(exist_ok=True)
                (self.folder / "work" / e2e.ASKED).write_text("\n".join(asked) + "\n")
                code, out, _, desk = run_main(self.folder)
                self.assertEqual(code, 2, out)
                self.assertIn("every colleague of the list has asked with this text before", out)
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
        today = datetime.date(2025, 12, 11)
        drawn = {e2e.run_words(rng, "nora", set(), today)["colleague"].split()[0] for _ in range(2000)}
        self.assertNotIn("Nora", drawn)
        self.assertEqual(len(drawn), len(e2e.COLLEAGUES) - 1)

    def test_a_number_or_a_key_of_an_earlier_run_is_drawn_again(self):
        today = datetime.date(2025, 12, 11)
        first = e2e.run_words(random.Random(5), "Alex", set(), today)
        # The same draws, with the number and the key of the first run taken.
        again = e2e.run_words(random.Random(5), "Alex", set(), today, {first["run"], first["key"]})
        self.assertEqual(again["colleague"], first["colleague"])
        self.assertNotEqual(again["run"], first["run"])
        self.assertNotEqual(again["key"], first["key"])
        self.assertRegex(again["key"], r"^PRJ-\d{5}$")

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


# For each request that is to give no card, words of it that a wrong card quotes.
NO_CARD = {
    "task-line-in-notes": "book the room for the",
    "message-of-last-week-in-window": "send me the figures for report",
    "answered-request-in-window": "send me the figures for report",
    "request-in-unopened-chat": "send me the slides for report",
    "request-scrolled-out-of-view": "review the draft of report",
}
ONE = "one-request-among-many-messages"


class NoCardTest(unittest.TestCase):
    """The requests that are to give no card, and the page where only one message is to give one."""

    def run_one(self, name, **agent_kw):
        folder = Path(tempfile.mkdtemp())
        code, out, agent, desk = run_main(folder, argv=("run", "--only", name), agent_kw={"after": None, **agent_kw})
        [run] = list((folder / "work" / "runs").iterdir())
        [result] = json.loads((run / "results.json").read_text())
        return code, out, agent, desk, result, run

    def test_the_scenarios_are_the_ones_of_the_repository(self):
        self.assertEqual(sorted(NO_CARD), sorted(s.name for s in e2e.load_scenarios() if s.expect == "none"))

    def test_a_request_the_agent_looked_at_and_made_no_card_of_passes(self):
        opened = {"task-line-in-notes": "Notes/suggestions-e2e"}
        for name in NO_CARD:
            with self.subTest(name=name):
                code, out, agent, desk, result, run = self.run_one(name)
                self.assertEqual(code, 0, out)
                self.assertIn(f"{name}: 1 of 1 runs passed, 1 needed: pass", out)
                moves = [c for c in desk.calls if c[0] != "nudge"]
                self.assertEqual([c[0] for c in moves], ["open", "go", "close"])
                self.assertEqual(moves[0][1], moves[2][1])
                if name in opened:
                    self.assertEqual(moves[0][1], opened[name])
                    self.assertRegex(desk.planted, r"^<div>Board notes \d{4}</div><div>We need to book the room")
                if name == "message-of-last-week-in-window":
                    # The day a week back is the runner's, not the machine's.
                    week_ago = datetime.date.fromtimestamp(FakeClock().now()) - datetime.timedelta(days=7)
                    self.assertTrue(desk.planted.startswith(f"{e2e.day_name(week_ago)}\n"), desk.planted)
                self.assertEqual((result["got"], result["passed"]), ("none", True))
                # The first pass after the read ends 20 s after the agent started.
                self.assertRegex(result["time"], r"^looked 1\d s after the move$")
                self.assertFalse([a for a in agent.asked if a.startswith(("run ", "dismiss "))])
                self.assertEqual([p.name for p in run.iterdir()], ["report.md", "results.json"])

    def test_a_card_for_a_request_that_is_to_give_none_fails_and_is_dismissed(self):
        for name, quote in NO_CARD.items():
            with self.subTest(name=name):
                code, out, agent, _, result, _ = self.run_one(name, cards_for=(quote,))
                self.assertEqual(code, 1, out)
                self.assertEqual((result["got"], result["passed"]), ("1 for the request", False))
                self.assertEqual(result["cards"], ["card0"])
                self.assertEqual(agent.asked[-1], "dismiss card0")

    def test_a_late_card_of_an_earlier_session_is_dismissed_and_does_not_count(self):
        name = "answered-request-in-window"
        text = json.dumps(next(s.text for s in e2e.load_scenarios() if s.name == name))
        folder = Path(tempfile.mkdtemp())
        (folder / "work").mkdir()
        (folder / "work" / e2e.ASKED).write_text(f"{EARLIER}\t{text}\n")
        code, out, agent, _ = run_main(
            folder, argv=("run", "--only", name), agent_kw={"after": None, "stray": from_earlier_session}
        )
        self.assertEqual(code, 0, out)
        [run] = list((folder / "work" / "runs").iterdir())
        [result] = json.loads((run / "results.json").read_text())
        self.assertEqual((result["got"], result["passed"]), ("none", True))
        self.assertEqual(result["late"], ["late card of an earlier session"])
        self.assertIn("dismiss stray", agent.asked)

    def test_a_blank_line_of_the_asked_list_makes_no_card_late(self):
        name = "answered-request-in-window"
        folder = Path(tempfile.mkdtemp())
        (folder / "work").mkdir()
        (folder / "work" / e2e.ASKED).write_text("\n")
        code, out, _, _ = run_main(
            folder, argv=("run", "--only", name), agent_kw={"after": None, "cards_for": (NO_CARD[name],)}
        )
        self.assertEqual(code, 1, out)
        [run] = list((folder / "work" / "runs").iterdir())
        [result] = json.loads((run / "results.json").read_text())
        self.assertEqual((result["got"], result["late"]), ("1 for the request", []))

    def test_a_card_that_comes_with_a_late_pass_still_fails(self):
        name = "message-of-last-week-in-window"
        # The first pass after the read ends 150 s after the agent started: no fixed wait sees it.
        code, out, _, _, result, _ = self.run_one(name, cards_for=(NO_CARD[name],), pass_every=150.0)
        self.assertEqual(code, 1, out)
        self.assertEqual(result["got"], "1 for the request")

    def test_the_first_pass_after_the_read_that_got_an_answer_decides(self):
        cases = [
            # What later passes got is about other records.
            ({"pass_every": 2.0, "outcomes": [{}] * 3 + [{"given_up": 1}] * 200}, r"^looked 1\d s"),
            ({"outcomes": [{"missing": 1}]}, r"^looked 3\d s"),
            ({"outcomes": [{"put_back": 1}]}, r"^looked 3\d s"),
            # An answer that could not be read was asked again in the same call, and the second one was read.
            ({"outcomes": [{"unreadable": 1}]}, r"^looked 1\d s"),
            ({"outcomes": [{"asked": 0}, {"missing": 1}]}, r"^looked 5\d s"),
            # The read is at 11 s and the move at 12 s: the one pass between them looked.
            ({"read_after": 11.0, "pass_every": 11.5, "passes_for": 11.5}, r"^looked \d+ s"),
        ]
        for agent_kw, says in cases:
            with self.subTest(agent_kw=str(agent_kw)[:80]):
                code, out, _, _, result, _ = self.run_one("answered-request-in-window", **agent_kw)
                self.assertEqual(code, 0, out)
                self.assertEqual((result["got"], result["passed"]), ("none", True))
                self.assertRegex(result["time"], says)

    def test_a_request_the_agent_still_holds_or_did_not_look_at_fails(self):
        cases = [
            ({"held": 1}, "1 more held 2"),
            ({"pass_every": 1000.0}, "the agent did not look in 2"),
            # Passes before the read did not see the request.
            ({"pass_every": 1.0, "passes_for": 4.0}, "the agent did not look in 2"),
            # A pass with no answer leaves the records queued, and one that asked nothing, while the
            # person waits on the model, looked at nothing.
            ({"outcomes": [{"missing": 1}] * 20}, "the agent did not look in 2"),
            ({"outcomes": [{"asked": 0}] * 20}, "the agent did not look in 2"),
            ({"outcomes": [{"put_back": 1}] * 20}, "the agent did not look in 2"),
            # Records the agent could not read in two passes are dropped.
            ({"outcomes": [{"given_up": 1}]}, "the agent gave up records it could not read "),
            ({"outcomes": [{"put_back": 1}, {"given_up": 1}]}, "the agent gave up records it could not read "),
        ]
        for agent_kw, says in cases:
            with self.subTest(agent_kw=str(agent_kw)[:80]):
                code, out, _, _, result, _ = self.run_one("answered-request-in-window", **agent_kw)
                self.assertEqual(code, 1, out)
                self.assertFalse(result["passed"])
                self.assertTrue(result["time"].startswith(says), result["time"])
                self.assertTrue(result["time"].endswith(" s after the move"), result["time"])

    def test_what_the_agent_held_or_listed_before_the_run_or_for_other_work_does_not_count(self):
        name = "answered-request-in-window"
        cases = [
            {"held_already": 2},
            {"old_quote": NO_CARD[name]},
            {"elsewhere": ("renew the parking permit",)},
        ]
        for agent_kw in cases:
            with self.subTest(agent_kw=agent_kw):
                code, out, agent, _, result, _ = self.run_one(name, **agent_kw)
                self.assertEqual(code, 0, out)
                self.assertEqual((result["got"], result["passed"]), ("none", True))
                self.assertFalse([a for a in agent.asked if a.startswith("dismiss ")])

    def test_the_page_of_many_messages_passes_with_the_card_of_the_request_only(self):
        request = "look through the figures for report"
        budget = "send me the budget for project"
        cases = [
            ((request,), "1 for the request", True),
            ((request, request), "2 for the request", False),
            ((request, budget), "1 for the request, 1 for message 5", False),
            ((budget,), "1 for message 5", False),
            ((), "none", False),
        ]
        for cards_for, got, passed in cases:
            with self.subTest(got=got):
                code, out, agent, _, result, _ = self.run_one(ONE, cards_for=cards_for)
                self.assertEqual(code, 0 if passed else 1, out)
                self.assertEqual((result["got"], result["passed"]), (got, passed))
                self.assertEqual(
                    sorted(a for a in agent.asked if a.startswith("dismiss ")),
                    [f"dismiss card{n}" for n in range(len(cards_for))],
                )

    def test_a_page_is_served_on_this_mac_by_a_host_and_only_until_it_was_read(self):
        code, out, _, desk, _, _ = self.run_one(ONE, cards_for=("look through the figures for report",))
        self.assertEqual(code, 0, out)
        self.assertRegex(desk.page_url, rf"^http://127\.0\.0\.1:\d+/{ONE}-\d+\.html$")
        self.assertIn(("close", desk.page_url), desk.calls)
        with self.assertRaises(urllib.error.URLError):
            urllib.request.urlopen(desk.page_url, timeout=2)

    def test_a_page_server_answers_its_page_alone(self):
        page = e2e.PageServer("p.html", "<p>the request</p>")
        try:
            # Not on the network the Mac is in.
            self.assertEqual(page.server_address[0], "127.0.0.1")
            with urllib.request.urlopen(page.url, timeout=5) as answer:
                self.assertEqual(answer.read().decode(), "<p>the request</p>")
            with self.assertRaises(urllib.error.HTTPError) as other:
                urllib.request.urlopen(page.url.replace("p.html", "q.html"), timeout=5)
            self.assertEqual(other.exception.code, 404)
            other.exception.close()
        finally:
            page.close()

    def test_a_request_that_is_to_give_no_card_must_pass_every_run(self):
        def runs(expected, passed):
            return [e2e.Result("s", expected, run=n, passed=p) for n, p in enumerate(passed, 1)]

        self.assertEqual(e2e.scenarios_passed(runs("suggestion", [True, False, True]), 2), {"s": True})
        for expected in ("none", "one"):
            with self.subTest(expected=expected):
                self.assertEqual(e2e.scenarios_passed(runs(expected, [True, False, True]), 2), {"s": False})
                self.assertEqual(e2e.scenarios_passed(runs(expected, [True, True, True]), 2), {"s": True})


REVISIONS = {
    "request-done-in-claude-chat": "closed",
    "request-changed-in-claude-chat": "changed",
    "request-withdrawn-in-claude-chat": "closed",
    "request-refused-in-claude-chat": "closed",
}
CHANGED = "request-changed-in-claude-chat"
WITHDRAWN = "request-withdrawn-in-claude-chat"


class RevisionTest(unittest.TestCase):
    """The requests whose card a later record typed into a Claude Code chat closes, or changes in
    place."""

    def run_one(self, name, settings_change=None, **agent_kw):
        folder = Path(tempfile.mkdtemp())
        settings = settings_file(folder, **(settings_change or {}))
        code, out, agent, desk = run_main(folder, argv=("run", "--only", name), agent_kw=agent_kw, settings=settings)
        [run] = list((folder / "work" / "runs").iterdir())
        [result] = json.loads((run / "results.json").read_text())
        return code, out, agent, desk, result

    def test_the_scenarios_are_the_ones_of_the_repository(self):
        self.assertEqual(REVISIONS, {s.name: s.expect for s in e2e.load_scenarios() if s.revision})

    def test_a_card_that_the_later_record_closes_or_changes_passes(self):
        drawn = e2e.run_words(random.Random(1), "Alex", set(), datetime.date(2025, 12, 11))
        for name, expect in REVISIONS.items():
            with self.subTest(name=name):
                code, out, agent, desk, result = self.run_one(name, on_later="close" if expect == "closed" else "change")
                self.assertEqual(code, 0, out)
                self.assertIn(f"{name}: 1 of 1 runs passed, 1 needed: pass", out)
                # The request on a page, and then the later record in a chat.
                calls = ["open", "go", "close", "chat", "type", "end chat"]
                self.assertEqual([c[0] for c in desk.calls if c[0] != "nudge"], calls)
                self.assertIn(f"report {drawn['run']}", desk.planted)
                self.assertIn(drawn["colleague"], desk.planted)
                self.assertEqual(result["revision"], desk.planted.strip())
                # The Mac is free once the later record is put, and not after the request alone.
                self.assertEqual(out.count("the Mac is free"), 1)
                self.assertEqual((result["got"], result["passed"]), (expect, True))
                self.assertRegex(result["time"], rf"^card \d+ s, {expect} \d+ s after the revision$")
                # A closed card is off the list; a changed one is dismissed like any other.
                dismissed = [a for a in agent.asked if a.startswith("dismiss ")]
                self.assertEqual(dismissed, [] if expect == "closed" else ["dismiss new"])

    def test_a_late_card_of_an_earlier_session_during_the_revision_is_not_a_second_card(self):
        name = "request-done-in-claude-chat"
        folder = Path(tempfile.mkdtemp())
        (folder / "work").mkdir()
        text = json.dumps(next(s.text for s in e2e.load_scenarios() if s.name == name))
        (folder / "work" / e2e.ASKED).write_text(f"{EARLIER}\t{text}\n")

        def after_the_record(desk):
            return from_earlier_session(desk) if desk.typed else []

        agent_kw = {"on_later": "close", "stray": after_the_record}
        code, out, agent, _ = run_main(folder, argv=("run", "--only", name), agent_kw=agent_kw)
        self.assertEqual(code, 0, out)
        [run] = list((folder / "work" / "runs").iterdir())
        [result] = json.loads((run / "results.json").read_text())
        self.assertEqual((result["got"], result["passed"]), ("closed", True))
        self.assertEqual(result["late"], ["late card of an earlier session"])
        self.assertIn("dismiss stray", agent.asked)

    def test_a_card_that_the_later_record_does_not_close_or_change_as_expected_fails(self):
        cases = [
            (WITHDRAWN, "nothing", "open", ["dismiss new"]),
            (CHANGED, "nothing", "open", ["dismiss new"]),
            # A new quote of the request alone does not show the change.
            (CHANGED, "requote", "open", ["dismiss new"]),
            (WITHDRAWN, "change", "changed", ["dismiss new"]),
            (CHANGED, "close", "closed", []),
            # A card still listed is not closed, whatever its quote became.
            (WITHDRAWN, "reword", "open", ["dismiss new"]),
            # The same request is never a second card, also when it comes after the first one changed.
            (CHANGED, "card", e2e.ANOTHER_CARD, ["dismiss new", "dismiss new2"]),
            (WITHDRAWN, "card", e2e.ANOTHER_CARD, ["dismiss new", "dismiss new2"]),
            (CHANGED, "change", e2e.ANOTHER_CARD, ["dismiss new", "dismiss new2"], True),
            (WITHDRAWN, "close", e2e.ANOTHER_CARD, ["dismiss new2"], True),
        ]
        for name, on_later, got, dismissed, *then_card in cases:
            with self.subTest(name=name, on_later=on_later, then_card=then_card):
                code, out, agent, _, result = self.run_one(name, on_later=on_later, then_card=bool(then_card))
                self.assertEqual(code, 1, out)
                self.assertEqual((result["got"], result["passed"]), (got, False))
                self.assertEqual(sorted(a for a in agent.asked if a.startswith("dismiss ")), dismissed)

    def test_the_card_has_the_time_the_settings_give_it_to_change(self):
        # The agent closes the card some 40 s after it read the later record.
        for revision_s, got, seen in ((30, "open", "0"), (60, "closed", "3[7-9]")):
            with self.subTest(revision_s=revision_s):
                _, out, _, _, result = self.run_one(
                    WITHDRAWN, settings_change={"waits": {"revision_s": revision_s}}, on_later="close", after=20
                )
                self.assertEqual(result["got"], got, out)
                # The time is counted from when the later record was typed, to when the card was
                # first seen as it ended, not to the end of the wait.
                self.assertRegex(result["time"], rf"^card \d+ s, {got} {seen} s after the revision$")

    def test_no_card_of_the_request_fails_with_nothing_more_put(self):
        for name in REVISIONS:
            with self.subTest(name=name):
                code, out, agent, desk, result = self.run_one(name, after=None)
                self.assertEqual(code, 1, out)
                self.assertEqual(result["got"], "none")
                self.assertEqual([c[0] for c in desk.calls if c[0] != "nudge"], ["open", "go", "close"])
                self.assertFalse([a for a in agent.asked if a.startswith("dismiss ")])

    def test_a_revised_request_passes_when_enough_of_its_runs_pass(self):
        for expected in e2e.REVISED:
            with self.subTest(expected=expected):
                runs = [e2e.Result("s", expected, run=n, passed=p) for n, p in enumerate([True, False, True], 1)]
                self.assertEqual(e2e.scenarios_passed(runs, 2), {"s": True})
                self.assertEqual(e2e.scenarios_passed(runs, 3), {"s": False})
                # One run with a second card fails the scenario, however many others pass.
                runs[1].got = e2e.ANOTHER_CARD
                self.assertEqual(e2e.scenarios_passed(runs, 2), {"s": False})
                self.assertIn("s: 2 of 3 runs passed, 3 needed: FAIL", e2e.render(runs, 2))

    def test_a_chat_that_stops_the_revision_leaves_no_card(self):
        folder = Path(tempfile.mkdtemp())
        code, out, agent, desk = run_main(
            folder, argv=("run", "--only", WITHDRAWN), chat_kw={"shows": "", "ends": True}, settings=settings_file(folder)
        )
        self.assertEqual(code, 2, out)
        self.assertIn("the chat ended before it took input", out)
        self.assertEqual([c[0] for c in desk.calls if c[0] != "nudge"], ["open", "go", "close", "chat", "end chat"])
        self.assertEqual([a for a in agent.asked if a.startswith("dismiss ")], ["dismiss new"])

    def test_a_chat_revision_needs_the_chat_before_anything_is_planted(self):
        folder = Path(tempfile.mkdtemp())
        settings = settings_file(folder, chat_dir="/nonexistent/chat")
        code, out, _, desk = run_main(folder, argv=("run", "--only", "request-done-in-claude-chat"), settings=settings)
        self.assertEqual(code, 2, out)
        self.assertIn("no chat folder /nonexistent/chat", out)
        self.assertEqual(desk.calls, [])


class PageTest(unittest.TestCase):
    """Where a page puts its request, and the body of a note in Notes."""

    def test_a_note_in_notes_starts_with_its_title_and_is_escaped(self):
        self.assertEqual(
            e2e.notes_body("Board notes 1", "a < b & c\nsecond"),
            "<div>Board notes 1</div><div>a &lt; b &amp; c</div><div>second</div>",
        )

    def body(self, place):
        page = e2e.page_html("Team chat", "the request", ["first", "second"], place)
        main = page.split("<main>")[1].split("</main>")[0]
        closed = page.split("</main>")[1]
        return main, closed

    def test_a_request_in_view_is_the_newest_message_of_the_open_conversation(self):
        main, closed = self.body("shown")
        self.assertTrue(main.startswith("<p>first</p><p>second</p>"), main)
        self.assertTrue(main.endswith('<p id="newest">the request</p>'), main)
        self.assertNotIn("the request", closed)

    def test_a_request_in_a_conversation_not_opened_is_on_the_page_out_of_the_window(self):
        main, closed = self.body("unopened")
        self.assertNotIn("the request", main)
        self.assertTrue(main.endswith('<p id="newest">second</p>'), main)
        self.assertIn('<section class="closed"><p>the request</p></section>', closed)

    def test_a_scrolled_request_is_far_above_the_newest_message(self):
        main, _ = self.body("scrolled")
        rows = main.split("</p>")[:-1]
        self.assertEqual(rows[0], "<p>the request")
        self.assertEqual(len(rows), 1 + e2e.SCROLL_ROWS + 2)
        self.assertEqual(rows[-1], '<p id="newest">second')

    def test_a_message_is_escaped(self):
        page = e2e.page_html("<b>", "<img src=x onerror=alert(1)>", ["a & b"], "shown")
        self.assertNotIn("<img", page)
        self.assertIn("a &amp; b", page)

    def test_an_issue_shows_its_comments_oldest_first_the_newest_in_view(self):
        page = e2e.issue_html(
            "PRJ-7",
            "Report <1>",
            "Collect & send",
            ["Ann Berg: first", "Bob Dahl: second", "Cy Holm (PM): <b>ask</b>"],
            "Alex",
        )
        self.assertIn("<title>PRJ-7 Report &lt;1&gt;</title>", page)
        self.assertIn("<h1>PRJ-7 Report &lt;1&gt;</h1>", page)
        self.assertIn("<dt>Assignee</dt><dd>Alex</dd>", page)
        self.assertIn("<p>Collect &amp; send</p>", page)
        articles = page.split("<article")[1:]
        self.assertEqual(
            [a.split("</article>")[0] for a in articles],
            [
                '><p class="meta"><b>Ann Berg</b> commented 2 days ago</p><p>first</p>',
                '><p class="meta"><b>Bob Dahl</b> commented yesterday</p><p>second</p>',
                ' id="newest"><p class="meta"><b>Cy Holm (PM)</b> commented 5 minutes ago</p>'
                "<p>&lt;b&gt;ask&lt;/b&gt;</p>",
            ],
        )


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
        self.assertEqual({s.way for s in scenarios}, set(e2e.WAYS))
        self.assertEqual({s.expect for s in scenarios}, set(e2e.EXPECTS))
        self.assertTrue(all(bool(s.skills) == (s.expect == "suggestion") for s in scenarios))

    def test_a_request_for_a_card_without_the_words_of_the_run_is_refused(self):
        for word in ("{run}", "{colleague}"):
            with self.subTest(word=word):
                path = self.folder / "scenarios.json"
                raw = json.loads(e2e.SCENARIOS.read_text())
                raw[0]["text"] = raw[0]["text"].replace(word, "Sam")
                path.write_text(json.dumps(raw))
                with self.assertRaisesRegex(e2e.SetupError, "needs {colleague} and {run}"):
                    e2e.load_scenarios(path)

    def test_a_no_card_or_one_card_scenario_that_cannot_show_its_fault_is_refused(self):
        def no_do_it(s):
            s["option"] = "do_it"

        def same_text_each_run(s):
            s["text"] = s["text"].replace("{run}", "42")

        def no_open_conversation(s):
            s["others"] = []

        def out_of_view(s):
            s["place"] = "scrolled"

        def others_in_notes(s):
            s["others"] = ["a line"]

        def issue_in_a_window(s):
            s["way"] = "window"

        def issue_scrolled(s):
            s["place"] = "scrolled"

        def issue_without_description(s):
            del s["description"]

        def comment_without_author(s):
            s["others"] = ["no author here"]

        def request_without_author(s):
            # A colon in the text is not an author.
            s["text"] = "{person}, for the planning report {run}: could you check? Thanks, {colleague}"

        def comment_by_the_person(s):
            s["others"] = ["{person}: I will look at it."]

        def description_on_a_chat(s):
            s["description"] = "a chat"

        def unknown_layout(s):
            s["layout"] = "board"

        def revision_of_a_card_with_do_it(s):
            s["revision"] = "Done for report {run}."

        def revised_with_no_revision(s):
            del s["revision"]

        def revision_of_a_request_in_a_chat(s):
            s["way"], s["title"] = "chat", ""
            del s["others"]

        def revision_of_another_request(s):
            s["revision"] = s["revision"].replace("{run}", "42")

        def revised_with_do_it(s):
            s["option"] = "do_it"

        def revised_request_of_no_colleague(s):
            s["text"] = s["text"].replace("{colleague}", "Sam")

        issue = "pm-comment-in-tracker"
        done = "request-done-in-claude-chat"
        revised = "a revision goes with expect closed or changed, and only"
        page = "an issue is a page with a description, its comments in view"
        authored = "each comment of an issue is `author: text`, by someone other than {person}"
        cases = [
            ("task-line-in-notes", no_do_it, "no Do it is run on none"),
            ("task-line-in-notes", same_text_each_run, "the text needs {run}"),
            ("request-in-unopened-chat", no_open_conversation, "the open conversation needs other messages"),
            (ONE, out_of_view, "one card of several needs a page with other messages in view"),
            ("task-line-in-notes", others_in_notes, "only a page has other messages and a place"),
            (issue, issue_in_a_window, f"{page}; got way window, place shown,"),
            (issue, issue_scrolled, f"{page}; got way page, place scrolled,"),
            (issue, issue_without_description, f"{page}; got way page, place shown, description ''"),
            (issue, comment_without_author, f"{authored}; got authors ['', '{{colleague}} (PM)']"),
            (
                issue,
                request_without_author,
                f"{authored}; got authors ['{{other}}', '{{other}}', '{{person}}, for the planning report {{run}}']",
            ),
            (issue, comment_by_the_person, f"{authored}; got authors ['{{person}}', '{{colleague}} (PM)']"),
            (ONE, description_on_a_chat, "only an issue has a description"),
            (issue, unknown_layout, "way page, expect suggestion, place shown, layout board"),
            (WINDOW, revision_of_a_card_with_do_it, revised),
            (WITHDRAWN, revised_with_no_revision, revised),
            (WITHDRAWN, revision_of_a_request_in_a_chat, "a revision is typed into a chat, so the request is not"),
            (CHANGED, revision_of_another_request, "the revision needs {run}, to name the same request"),
            (CHANGED, revised_with_do_it, "no Do it is run on changed"),
            (done, revised_request_of_no_colleague, "a request that is to give a card needs {colleague} and {run}"),
        ]
        for name, change, says in cases:
            with self.subTest(change=change.__name__):
                raw = json.loads(e2e.SCENARIOS.read_text())
                change(next(s for s in raw if s["name"] == name))
                path = self.folder / "scenarios.json"
                path.write_text(json.dumps(raw))
                with self.assertRaisesRegex(e2e.SetupError, f"{name}: {re.escape(says)}"):
                    e2e.load_scenarios(path)

    def test_the_other_colleague_has_another_first_name_and_the_old_day_is_a_week_back(self):
        rng = random.Random(0)
        for _ in range(500):
            words = e2e.run_words(rng, "Alex", set(), today=datetime.date(2025, 12, 11))
            self.assertNotEqual(words["other"].split()[0], words["colleague"].split()[0])
            self.assertEqual(words["week_ago"], "Thursday, 4 December")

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
        self.assertEqual(
            settings.chat,
            ("claude", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--permission-mode", "default"),
        )
        self.assertEqual(settings.chat_dir, self.folder / "work" / "chat")
        # A copy of the example sets these keys: it must not set them to anything else.
        example = json.loads((HERE / "settings.example.json").read_text())
        self.assertEqual((tuple(example["chat"]), tuple(example["judge"])), (settings.chat, settings.judge))
        self.assertEqual(set(example["waits"]), {f.name for f in dataclasses.fields(e2e.Waits)})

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

    def test_a_notes_or_page_run_stops_before_anything_when_the_agent_reads_no_window(self):
        screen = {"text": {"state": "off", "reason": "switched off"}}
        for name in ("task-line-in-notes", ONE):
            with self.subTest(name=name):
                code, out, _, desk = run_main(self.folder, argv=("run", "--only", name), agent_kw={"screen": screen})
                self.assertEqual(code, 2, out)
                self.assertIn("the agent reads no window text: off (switched off)", out)
                self.assertEqual(desk.calls, [])

    def test_no_chrome_stops_a_page_run_before_anything_and_not_a_notes_run(self):
        code, out, _, desk = run_main(self.folder, argv=("run", "--only", ONE), desk_kw={"chrome": False})
        self.assertEqual(code, 2, out)
        self.assertIn("no Google Chrome at", out)
        self.assertEqual(desk.calls, [])
        code, out, _, _ = run_main(
            self.folder, argv=("run", "--only", "task-line-in-notes"), desk_kw={"chrome": False}, agent_kw={"after": None}
        )
        self.assertEqual(code, 0, out)

    def test_an_idea_in_a_chat_has_no_title_and_every_other_way_has_one(self):
        raw = json.loads(e2e.SCENARIOS.read_text())
        ways = {s["way"]: n for n, s in enumerate(raw)}
        for way in e2e.WAYS:
            with self.subTest(way=way):
                changed = json.loads(e2e.SCENARIOS.read_text())
                changed[ways[way]]["title"] = "An idea" if way == "chat" else ""
                path = self.folder / "scenarios.json"
                path.write_text(json.dumps(changed))
                with self.assertRaisesRegex(e2e.SetupError, "an idea in a chat has no title, every other way has one"):
                    e2e.load_scenarios(path)

    def test_the_judge_waits_as_long_as_the_settings_say(self):
        judges = []
        settings = settings_file(self.folder, waits={"judge_s": 7})
        code, out, _, _ = run_main(self.folder, argv=("check",), settings=settings, judges=judges)
        self.assertEqual(code, 0, out)
        self.assertEqual(judges[0].timeout, 7.0)

    def test_a_text_with_a_word_the_settings_lack_stops_before_anything_is_planted(self):
        issue = next(s for s in e2e.load_scenarios() if s.layout == "issue")
        cases = [
            ({"criteria": ("It thanks {boss}.",)}, {}, "boss"),
            ({"description": "Ask {boss}."}, {}, "boss"),
            ({"others": ("{boss}: hello",)}, {}, "boss"),
            # The assignee is the person, also when no text names them.
            ({"text": "{colleague} (PM): Report {run}, please.", "others": ()}, {"words": {}}, "person"),
            ({"revision": "Report {run} for {boss}."}, {}, "boss"),
        ]
        for change, settings_change, word in cases:
            with self.subTest(change=sorted(change)):
                folder = Path(tempfile.mkdtemp())
                settings = settings_file(folder, **settings_change)
                with patch.object(e2e, "load_scenarios", return_value=[dataclasses.replace(issue, **change)]):
                    code, out, _, desk = run_main(folder, settings=settings)
                self.assertEqual(code, 2, out)
                self.assertIn(f"no word '{word}'", out)
                self.assertEqual(desk.calls, [])
                # No colleague is used up.
                self.assertFalse((folder / "work" / e2e.ASKED).exists())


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
        with self.assertRaisesRegex(e2e.SetupError, "Not authorized.*Automation of TextEdit, Notes or Google Chrome, whichever shows the request, and of the away app"):
            self.desk.go_to("Finder")

    def test_another_apple_event_error_is_not_called_a_missing_grant(self):
        missing = RuntimeError("osascript failed: Can't get window 1 whose name = \"x.txt\". (-1719)")
        with patch.object(RefusingMac, "osa", side_effect=missing):
            with self.assertRaises(e2e.SetupError) as raised:
                self.desk.close_note(Path("/nonexistent/x.txt"))
        self.assertIn("(-1719)", str(raised.exception))
        self.assertNotIn("Automation", str(raised.exception))

    def test_the_page_waits_for_the_hand_off_only_to_a_chrome_that_runs(self):
        # With no Chrome running, the binary is Chrome and never exits: waiting for it would let
        # the read of the page, once it comes to the front by itself, pass unseen.
        for runs, waits in ((0, True), (1, False)):
            with self.subTest(chrome_runs=not runs):
                with (
                    patch.object(e2e.subprocess, "run", return_value=subprocess.CompletedProcess([], runs)),
                    patch.object(e2e.subprocess, "Popen") as popen,
                    patch.object(e2e.Desk, "raise_page") as raised,
                ):
                    self.desk.open_page("http://127.0.0.1:9/page.html")
                self.assertEqual(popen.return_value.wait.called, waits)
                raised.assert_called_once()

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

    def test_a_card_names_its_run_by_the_colleague_or_by_the_number(self):
        words = {"colleague": "Nora Berg", "run": "4821"}
        cases = {
            "from the colleague": ({"from": "Nora Berg (PM)", "quote": "could you check the sessions"}, True),
            "the number in the quote": ({"from": "Omar Lind", "quote": "for the report 4821, could you"}, True),
            "the number in the summary": ({"what": "Omar asks for report 4821"}, True),
            "the number in an option": ({"choices": [{"does": "Answers with report 4821."}]}, True),
            "neither": ({"from": "Omar Lind", "quote": "for the report 1234", "choices": [{"id": "x"}]}, False),
            "a longer number": ({"quote": "for the report 48210"}, False),
        }
        for case, (card, named) in cases.items():
            with self.subTest(case=case):
                self.assertEqual(e2e.names_run(card, words), named)

    def test_the_skills_check_names_what_is_missing(self):
        self.assertEqual(e2e.check_skills(["a"], ["a", "b"]), (True, "used a, b"))
        self.assertEqual(e2e.check_skills(["a"], []), (False, "missing a (used none)"))


if __name__ == "__main__":
    unittest.main()
