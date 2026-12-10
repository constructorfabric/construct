#!/usr/bin/env python3
"""The suggestions, end to end, on a Mac, with one command.

Each run of a scenario puts a request where the person would see it, waits for the suggestion
Construct makes of it, presses Do it the way the Suggestions page does, checks that the run used
the skills the scenario expects, and asks a judge model whether the final message meets the
scenario's criteria. Each scenario is played several times. The script prints one table and exits
non-zero when a scenario fails.

    suggestions_e2e.py list                     the scenarios, touch nothing
    suggestions_e2e.py check                    the settings, the grants and the agent, touch nothing
    suggestions_e2e.py run                      every scenario, on this Mac
    suggestions_e2e.py run --only NAME          one scenario
    suggestions_e2e.py judge FOLDER [--cut]     ask the judge again about a run's folder

What a run needs and what it touches is in the README next to this file. The settings file holds
everything that belongs to one Mac and one person; the script holds no personal path or name.
Only the standard library is used.
"""

from __future__ import annotations

import argparse
import dataclasses
import datetime
import json
import os
import random
import re
import shutil
import socket
import subprocess
import sys
import typing
from collections.abc import Callable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "reference-session"))

from reference_session import NUDGE_EVERY_S, Clock, Mac, NeedsGrant, table  # noqa: E402

SCENARIOS = Path(__file__).with_name("scenarios.json")
DEFAULT_SETTINGS = "~/.config/construct/suggestions-e2e.json"
TEXTEDIT_BUNDLE = "com.apple.TextEdit"
WAYS = ("window",)
EXPECTS = ("suggestion",)
# The colleagues a request comes from: a first name and a surname, made up, drawn for each run.
COLLEAGUES = (
    "Nora", "Maya", "Lena", "Omar", "Iris", "Tomas", "Clara", "Felix", "Hana", "Rui",
    "Elif", "Jonas", "Sara", "Mila", "Anya", "Kai", "Zoe", "Ines", "Theo", "Lina",
)  # fmt: skip
SURNAMES = (
    "Berg", "Costa", "Dahl", "Ekman", "Falk", "Grau", "Holm", "Ivers", "Jansen", "Kovac",
    "Lind", "Moreau", "Novak", "Ortiz", "Petrov", "Quinn", "Rossi", "Sato", "Torres", "Vidal",
)  # fmt: skip
# The colleagues who asked in an earlier run, one a line, in the work folder.
ASKED = "asked.txt"
# A suggestion is the one planted when this share of the words of its quote is in the planted text.
QUOTE_MATCH = 0.5
# How many times a window that lost the front is raised again before the scenario gives up.
FOCUS_RETRIES = 3
# How long a window that was just opened may take to come to the front.
FRONT_WAIT_S = 10.0


class SetupError(Exception):
    """The settings, the scenarios or the Mac are not ready; the text says what to do."""


class AgentError(Exception):
    """The agent answered with an error, or did not answer."""


class JudgeError(Exception):
    """The judge command failed or did not answer in time."""


# --------------------------------------------------------------------------------------------
# The settings and the scenarios
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass(frozen=True)
class Waits:
    # How long the agent may take to read the note: it reads a window 5 s after it comes to the
    # front, then at random moments, about every 30 s.
    read_s: float = 120.0
    # How long the person stays at the other place after the move: that place is read 5 s after
    # it comes to the front, and the read alone releases the request.
    away_s: float = 15.0
    # How long after the move the suggestion may take to be listed.
    suggestion_s: float = 240.0
    # How long a run of Do it may take.
    run_s: float = 900.0
    # How long the judge may take to answer.
    judge_s: float = 300.0
    poll_s: float = 2.0


@dataclasses.dataclass(frozen=True)
class Settings:
    words: dict[str, str]
    skills: dict[str, str]
    socket: Path
    away_app: str
    work_dir: Path
    waits: Waits
    # The judge: a command that reads the question on its input and prints the answer. By default
    # it has no tool and no MCP server, and keeps no session.
    judge: tuple[str, ...] = (
        "claude", "-p", "--model", "sonnet", "--tools", "", "--strict-mcp-config",
        "--no-session-persistence",
    )  # fmt: skip
    # How many times each scenario is played, and how many of them must pass.
    runs: int = 3
    passes: int = 2


def agent_socket() -> Path:
    temp = subprocess.run(
        ["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True, check=True
    ).stdout.strip()
    return Path(temp) / "construct" / "agent.sock"


def load_settings(path: Path) -> Settings:
    if not path.is_file():
        raise SetupError(
            f"no settings at {path}: copy settings.example.json there and fill it in"
        )
    raw = json.loads(path.read_text())
    known = {"words", "skills", "socket", "away_app", "work_dir", "waits", "judge", "runs", "passes"}
    unknown = set(raw) - known
    if unknown:
        raise SetupError(f"{path}: unknown keys {sorted(unknown)}")
    for key in ("words", "skills", "work_dir"):
        if key not in raw:
            raise SetupError(f"{path}: `{key}` is missing")
    waits = raw.get("waits", {})
    unknown = set(waits) - {f.name for f in dataclasses.fields(Waits)}
    if unknown:
        raise SetupError(f"{path}: unknown waits {sorted(unknown)}")
    runs, passes = raw.get("runs", Settings.runs), raw.get("passes", Settings.passes)
    if type(runs) is not int or type(passes) is not int or not 1 <= passes <= runs:
        raise SetupError(f"{path}: `passes` must be a whole number from 1 to `runs`, got {passes} of {runs}")
    judge = raw.get("judge", list(Settings.judge))
    if type(judge) is not list or not judge or not all(type(part) is str for part in judge):
        raise SetupError(f"{path}: `judge` must be a list of strings, the command and its arguments")
    return Settings(
        words={str(k): str(v) for k, v in raw["words"].items()},
        skills={str(k): str(v) for k, v in raw["skills"].items()},
        socket=Path(raw["socket"]).expanduser() if raw.get("socket") else agent_socket(),
        away_app=raw.get("away_app", "Finder"),
        work_dir=Path(raw["work_dir"]).expanduser(),
        waits=Waits(**{k: float(v) for k, v in waits.items()}),
        judge=tuple(judge),
        runs=runs,
        passes=passes,
    )


@dataclasses.dataclass(frozen=True)
class Scenario:
    name: str
    way: str
    expect: str
    title: str
    text: str
    option: str
    # The roles of the skills the run must use; the settings name the skill of each role.
    skills: tuple[str, ...]
    # What the final message of a good run does, each a sentence the judge checks.
    criteria: tuple[str, ...]


def load_scenarios(path: Path = SCENARIOS) -> list[Scenario]:
    scenarios = []
    names = set()
    for raw in json.loads(path.read_text()):
        fields = {f.name for f in dataclasses.fields(Scenario)}
        if set(raw) != fields:
            raise SetupError(f"{path}: a scenario needs exactly {sorted(fields)}, got {sorted(raw)}")
        scenario = Scenario(
            **{**raw, "skills": tuple(raw["skills"]), "criteria": tuple(raw["criteria"])}
        )
        if scenario.expect == "suggestion" and not scenario.criteria:
            raise SetupError(f"{path}: {scenario.name}: a run needs criteria for the judge")
        if scenario.way not in WAYS or scenario.expect not in EXPECTS:
            raise SetupError(f"{path}: {scenario.name}: way {scenario.way}, expect {scenario.expect}")
        if scenario.expect == "suggestion" and not all(
            w in scenario.text for w in ("{run}", "{colleague}")
        ):
            raise SetupError(
                f"{path}: {scenario.name}: a request that is to give a card needs {{colleague}} "
                "and {run}: the agent does not suggest a dismissed request again"
            )
        if scenario.name in names:
            raise SetupError(f"{path}: {scenario.name} twice")
        names.add(scenario.name)
        scenarios.append(scenario)
    return scenarios


def run_words(rng: random.Random, person: str, asked: set[str]) -> dict[str, str]:
    """The words that change on every run. The agent never suggests a request again once it was
    dismissed or closed: the id of a suggestion is who asks and what, and the summary of what does
    not always keep the number. So a request that is to give a card on every run comes from a
    colleague who never asked before, and asks with a number drawn for the run."""
    names = [
        f"{first} {last}"
        for first in COLLEAGUES
        for last in SURNAMES
        if first.lower() != person.lower() and f"{first} {last}" not in asked
    ]
    if not names:
        raise SetupError(f"every colleague of the list has asked before (see {ASKED})")
    return {"colleague": rng.choice(names), "run": str(rng.randint(1000, 9999))}


def fill(text: str, words: dict[str, str], per_run: dict[str, str] | None = None) -> str:
    """The text with the words of the settings, and those of the run, in place of `{person}`,
    `{colleague}`, `{run}` and the like."""
    per_run = per_run or {"colleague": f"{COLLEAGUES[0]} {SURNAMES[0]}", "run": "0000"}
    try:
        return text.format_map({**words, **per_run})
    except KeyError as e:
        raise SetupError(f"the settings have no word {e} for the scenarios") from e


def check_window_reads(status: dict) -> None:
    """The agent reads the text of windows now: else no window scenario can give a card."""
    screen = status.get("screen") or {}
    text = screen.get("text") or {}
    if text.get("state") == "collecting":
        return
    denied = [g["name"] for g in screen.get("grants", []) if g.get("state") != "granted"]
    raise SetupError(
        f"the agent reads no window text: {text.get('state', 'no reader')}"
        f" ({text.get('reason', 'no reason given')})"
        + (f"; not granted to the agent: {', '.join(denied)}" if denied else "")
    )


def wanted_skills(scenario: Scenario, settings: Settings) -> list[str]:
    missing = [role for role in scenario.skills if role not in settings.skills]
    if missing:
        raise SetupError(f"{scenario.name}: the settings name no skill for {missing}")
    return [settings.skills[role] for role in scenario.skills]


# --------------------------------------------------------------------------------------------
# The judge: a new model call that reads the request, the criteria and the final message
# --------------------------------------------------------------------------------------------

JUDGE_QUESTION = """\
You check the result of an assistant's run for a person. Judge only by the text below: read no \
file, run no tool and ask nothing.

The request the person got:
<request>
{request}
</request>

The criteria. A good result meets every one:
{criteria}

The skills the run called: {skills}

The final message of the run. It is written to the person, not to the one who asked, and may \
give the answer as a draft reply for the person to send:
<message>
{message}
</message>

Check the criteria and nothing else. A criterion met inside a draft reply is met. The language, \
the length, the layout and anything the message adds do not matter.

Answer with one JSON object and nothing else, in this form:
{{"verdict": "pass", "reason": "one sentence of at most 25 words"}}
The verdict is "pass" only when the final message meets every criterion, else "fail".
"""


def is_scrubbed(name: str) -> bool:
    """Whether the judge goes without the variable `name`: the agent's rule for the `claude` it
    starts. A key, or what a parent Claude Code session set."""
    upper = name.upper()
    return (
        upper.startswith(("ANTHROPIC_", "CLAUDE_CODE_"))
        or upper == "CLAUDECODE"
        or upper == "ELECTRON_RUN_AS_NODE"
    )


class Verdict(typing.NamedTuple):
    passed: bool
    reason: str


def judge_question(request: str, criteria: list[str], skills: list[str], message: str) -> str:
    return JUDGE_QUESTION.format(
        request=request,
        criteria="\n".join(f"- {c}" for c in criteria),
        skills=", ".join(skills) or "none",
        message=message,
    )


def read_verdict(answer: str) -> Verdict:
    """The judge's verdict, read strictly: an answer with no JSON object, or with a verdict that is
    not "pass" or "fail", is a fail."""
    start, end = answer.find("{"), answer.rfind("}")
    try:
        found = json.loads(answer[start : end + 1]) if 0 <= start < end else None
    except json.JSONDecodeError:
        found = None
    if not isinstance(found, dict) or found.get("verdict") not in ("pass", "fail"):
        return Verdict(False, f"the judge gave no verdict: {answer.strip()[:120]!r}")
    return Verdict(found["verdict"] == "pass", str(found.get("reason", "")).strip())


class Judge:
    def __init__(self, command: tuple[str, ...], timeout: float, folder: Path) -> None:
        self.command = command
        self.timeout = timeout
        # An empty folder the judge starts in, the same on every call: not the run's folder,
        # which holds the whole final message.
        self.folder = folder

    def check(self) -> None:
        if shutil.which(self.command[0]) is None:
            raise SetupError(f"the judge command {self.command[0]} is not on the PATH")

    def ask(self, question: str) -> str:
        """The judge's answer to `question`, given on its input."""
        env = {k: v for k, v in os.environ.items() if not is_scrubbed(k)}
        try:
            self.folder.mkdir(parents=True, exist_ok=True)
            done = subprocess.run(
                list(self.command),
                input=question,
                cwd=self.folder,
                env=env,
                capture_output=True,
                text=True,
                timeout=self.timeout,
                check=False,
            )
        except (OSError, subprocess.SubprocessError) as e:
            raise JudgeError(f"the judge did not answer: {e}") from e
        if done.returncode != 0:
            raise JudgeError(
                f"the judge did not answer: {self.command[0]} exited {done.returncode}: "
                f"{done.stderr.strip()[:200]}"
            )
        return done.stdout

    def verdict(self, question: str) -> Verdict:
        return read_verdict(self.ask(question))


# --------------------------------------------------------------------------------------------
# The agent, over its socket: the lines the Suggestions page sends
# --------------------------------------------------------------------------------------------


class Agent:
    def __init__(self, path: Path) -> None:
        self.path = path

    def exchange(self, line: str, timeout: float) -> bytes:
        """Sends one line and reads the answer up to the end of the connection."""
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(timeout)
            s.connect(str(self.path))
            s.sendall(line.encode() + b"\n")
            chunks = []
            while chunk := s.recv(65536):
                chunks.append(chunk)
        return b"".join(chunks)

    def ask(self, line: str, timeout: float = 10.0) -> dict:
        try:
            raw = self.exchange(line, timeout)
        except OSError as e:
            raise AgentError(f"{line.split(' ', 1)[0]}: {e}") from e
        try:
            answer = json.loads(raw or b"{}")
        except json.JSONDecodeError as e:
            raise AgentError(f"{line.split(' ', 1)[0]}: not JSON: {e}") from e
        if "error" in answer:
            raise AgentError(f"{line.split(' ', 1)[0]}: {answer['error']}")
        return answer

    def suggestions(self) -> list[dict]:
        return self.ask("suggestions-all")["suggestions"]

    def status(self) -> dict:
        return self.ask("status")

    def run(self, sid: str, option: str, timeout: float) -> dict:
        """The suggestion with its finished run: the answer comes when the run has ended."""
        line = f"suggestion-run {json.dumps({'id': sid, 'option': option})}"
        return self.ask(line, timeout)["suggestion"]

    def dismiss(self, sid: str) -> None:
        self.ask(f"suggestion-dismiss {sid}")


# --------------------------------------------------------------------------------------------
# The desk: the windows a scenario plants a request in, on top of the reference session's Mac
# --------------------------------------------------------------------------------------------


class Desk:
    def __init__(self, mac: Mac) -> None:
        self.mac = mac

    def check(self) -> None:
        self.mac.check_grants(readings=False)
        if self.mac.locked_or_off():
            raise SetupError("the screen is locked or off: the agent reads no window then")

    def osa(self, script: str, args: list[str]) -> None:
        try:
            self.mac.osa(script, args)
        except (RuntimeError, subprocess.SubprocessError) as e:
            # -1743: the person has not allowed the program to send Apple events to the app.
            grant = (
                " (Automation of TextEdit and of the away app must be granted to the program"
                " that starts this script)"
                if "-1743" in str(e)
                else ""
            )
            raise SetupError(f"{e}{grant}") from e

    def open_note(self, path: Path) -> None:
        try:
            subprocess.run(["open", "-a", "TextEdit", str(path)], check=True, timeout=20)
        except subprocess.SubprocessError as e:
            raise SetupError(f"TextEdit did not open the note: {e}") from e

    def raise_note(self, path: Path) -> None:
        self.osa(
            'on run argv\n tell application "TextEdit"\n  activate\n'
            "  set index of (first window whose name is (item 1 of argv)) to 1\n"
            " end tell\nend run",
            [path.name],
        )

    def close_note(self, path: Path) -> None:
        self.osa(
            'on run argv\n tell application "TextEdit"\n'
            "  close (every document whose path is (item 1 of argv)) saving no\n"
            "  if (count of documents) is 0 then quit\n"
            " end tell\nend run",
            [str(path)],
        )

    def go_to(self, app: str) -> None:
        self.osa("on run argv\n tell application (item 1 of argv) to activate\nend run", [app])

    def front_bundle(self) -> str:
        try:
            front = self.mac.front()
        except (RuntimeError, subprocess.SubprocessError) as e:
            raise SetupError(f"the window in front is not known: {e}") from e
        return front.bundle if front else ""

    def locked(self) -> bool:
        return self.mac.locked_or_off()

    def nudge(self) -> None:
        self.mac.nudge()


# --------------------------------------------------------------------------------------------
# One scenario
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass
class Result:
    scenario: str
    expected: str
    # Which play of the scenario this is, from 1.
    run: int = 1
    got: str = ""
    skills: str = ""
    judge: str = "-"
    time: str = ""
    passed: bool = False
    # False when the judge did not answer: `passed` then says nothing about the run.
    judged: bool = True
    # The id of the planted card, once it was listed.
    card: str = ""
    # The suggestion and its run, as the agent gave them; kept in the run's folder only.
    suggestion: dict | None = None
    # The planted request and the criteria, with the words of the run: what the judge read.
    request: str = ""
    criteria: list[str] = dataclasses.field(default_factory=list)


def words_of(text: str) -> set[str]:
    return {w for w in re.findall(r"\w+", text.lower()) if len(w) >= 3}


def is_planted(suggestion: dict, planted: str) -> bool:
    quote = words_of(suggestion.get("quote") or suggestion.get("what") or "")
    return bool(quote) and len(quote & words_of(planted)) / len(quote) >= QUOTE_MATCH


def check_skills(wanted: list[str], used: list[str]) -> tuple[bool, str]:
    missing = [s for s in wanted if s not in used]
    used_text = ", ".join(used) or "none"
    if missing:
        return False, f"missing {', '.join(missing)} (used {used_text})"
    return True, f"used {used_text}"


class Runner:
    def __init__(
        self,
        settings: Settings,
        agent: Agent,
        desk: Desk,
        judge: Judge,
        clock: Clock,
        rng: random.Random,
    ) -> None:
        self.rng = rng
        self.settings = settings
        self.agent = agent
        self.desk = desk
        self.judge = judge
        self.clock = clock
        # No nudge yet: the first wait at the Mac nudges at once.
        self.last_nudge = 0.0

    def last_read(self) -> float:
        """When the agent last kept a new text of a window; 0 before the first one."""
        text = (self.agent.status().get("screen") or {}).get("text") or {}
        stamp = text.get("last_read")
        return datetime.datetime.fromisoformat(stamp).timestamp() if stamp else 0.0

    def come_to_front(self, front: str) -> None:
        """Waits for a window that was just opened to come to the front: it is not raised before,
        for it may not be there yet."""
        end = self.clock.now() + FRONT_WAIT_S
        while self.desk.front_bundle() != front:
            if self.clock.now() >= end:
                raise SetupError(f"{front} did not come to the front in {FRONT_WAIT_S:.0f} s")
            self.clock.sleep(0.5)

    def stay(
        self,
        seconds: float,
        front: str = "",
        refocus: Callable[[], None] | None = None,
        read_since: float | None = None,
    ) -> bool:
        """Keeps a person at the Mac for `seconds`, with `front` in front when it is given. With
        `read_since`, it ends once the agent keeps a text read after that time, and says so."""
        end = self.clock.now() + seconds
        retries = 0
        polled = 0.0
        while self.clock.now() < end:
            if read_since is not None and self.clock.now() - polled >= self.settings.waits.poll_s:
                polled = self.clock.now()
                if self.last_read() > read_since:
                    return True
            if self.desk.locked():
                raise SetupError("the screen locked during the run")
            if front and self.desk.front_bundle() != front:
                retries += 1
                if retries > FOCUS_RETRIES or refocus is None:
                    raise SetupError(f"something else holds the front, not {front}")
                refocus()
            if self.clock.now() - self.last_nudge >= NUDGE_EVERY_S:
                self.desk.nudge()
                self.last_nudge = self.clock.now()
            self.clock.sleep(1.0)
        return False

    def wait_for_planted(self, before: set[str], planted: str) -> dict | None:
        """The planted card once it is listed. The Mac is free meanwhile: nothing is nudged."""
        end = self.clock.now() + self.settings.waits.suggestion_s
        while True:
            for s in self.agent.suggestions():
                if s["id"] not in before and is_planted(s, planted):
                    return s
            if self.clock.now() >= end:
                return None
            self.clock.sleep(self.settings.waits.poll_s)

    def run(self, scenario: Scenario, folder: Path, n: int = 1) -> Result:
        result = Result(scenario.name, scenario.expect, run=n)
        wanted = wanted_skills(scenario, self.settings)
        asked_file = self.settings.work_dir / ASKED
        asked = set(asked_file.read_text().splitlines()) if asked_file.is_file() else set()
        per_run = run_words(self.rng, self.settings.words.get("person", ""), asked)
        with asked_file.open("a") as f:
            f.write(per_run["colleague"] + "\n")
        planted = fill(scenario.text, self.settings.words, per_run)
        result.request = planted
        result.criteria = [fill(c, self.settings.words, per_run) for c in scenario.criteria]
        note = folder / f"{fill(scenario.title, self.settings.words, per_run)}.txt"
        before = {s["id"] for s in self.agent.suggestions()}
        note.write_text(planted + "\n")
        try:
            self.desk.open_note(note)
            self.come_to_front(TEXTEDIT_BUNDLE)
            read = self.stay(
                self.settings.waits.read_s,
                TEXTEDIT_BUNDLE,
                lambda: self.desk.raise_note(note),
                read_since=self.clock.now(),
            )
            # A request is held until the agent reads the person at another place.
            self.desk.go_to(self.settings.away_app)
            moved = self.clock.now()
        finally:
            try:
                self.desk.close_note(note)
            finally:
                note.unlink(missing_ok=True)
        if not read:
            result.got = "none"
            result.time = f"the agent did not read the note in {self.settings.waits.read_s:.0f} s"
            return result
        # That read keeps no text when the other place shows what it showed before, so the status
        # does not show it: the person stays there for a fixed time.
        self.stay(self.settings.waits.away_s)
        print(f"{scenario.name}: the Mac is free", flush=True)
        found = self.wait_for_planted(before, planted)
        if found is None:
            result.got = "none"
            result.time = f"none in {self.clock.now() - moved:.0f} s after the move"
            return result
        result.got = "suggestion"
        listed = self.clock.now() - moved
        result.suggestion = found
        result.card = found["id"]
        choices = [c["id"] for c in found.get("choices", [])]
        if scenario.option not in choices:
            result.skills = f"no {scenario.option} on the card ({', '.join(choices) or 'none'})"
            result.time = f"card {listed:.0f} s"
            return result
        run_start = self.clock.now()
        try:
            done = self.agent.run(found["id"], scenario.option, self.settings.waits.run_s)
        except AgentError as e:
            result.skills = f"the run failed: {e}"
            result.time = f"card {listed:.0f} s"
            return result
        result.suggestion = done
        result.time = f"card {listed:.0f} s, run {self.clock.now() - run_start:.0f} s"
        run = done.get("run") or {}
        if run.get("status") != "done":
            result.skills = f"the run ended {run.get('status')}: {run.get('message', '')[:80]}"
            return result
        skills_ok, result.skills = check_skills(wanted, run.get("skills", []))
        question = judge_question(
            planted, result.criteria, run.get("skills", []), run.get("message", "")
        )
        try:
            verdict = self.judge.verdict(question)
        except JudgeError as e:
            result.judge, result.judged = str(e), False
            return result
        result.judge = f"{'pass' if verdict.passed else 'fail'}: {verdict.reason}"
        result.passed = skills_ok and verdict.passed
        return result


# --------------------------------------------------------------------------------------------
# The report
# --------------------------------------------------------------------------------------------

HEADER = ["scenario", "run", "expected", "got", "skills", "judge", "time", "result"]
NOT_JUDGED = "not judged"


def scenarios_passed(results: list[Result], passes: int) -> dict[str, bool]:
    """Each scenario, in the order played, and whether `passes` of its runs passed."""
    return {
        name: sum(r.passed for r in results if r.scenario == name) >= passes
        for name in dict.fromkeys(r.scenario for r in results)
    }


def render(results: list[Result], passes: int) -> str:
    rows = [
        [
            r.scenario,
            str(r.run),
            r.expected,
            r.got,
            r.skills,
            r.judge,
            r.time,
            NOT_JUDGED if not r.judged else "pass" if r.passed else "FAIL",
        ]
        for r in results
    ]
    lines = []
    for name, ok in scenarios_passed(results, passes).items():
        played = [r for r in results if r.scenario == name]
        # A scenario stopped by a judge that did not answer has no verdict, unless it passed.
        verdict = "pass" if ok else NOT_JUDGED if not all(r.judged for r in played) else "FAIL"
        lines.append(
            f"{name}: {sum(r.passed for r in played)} of {len(played)} runs passed, "
            f"{passes} needed: {verdict}"
        )
    return table(HEADER, rows) + "\n\n" + "\n".join(lines)


def private_dir(path: Path) -> Path:
    path.mkdir(parents=True, exist_ok=True)
    path.chmod(0o700)
    return path


def keep(results: list[Result], folder: Path, passes: int) -> None:
    """The table and the suggestions with their runs, in the run's own folder only: a final
    message can hold anything the run read."""
    (folder / "report.md").write_text(render(results, passes) + "\n")
    (folder / "results.json").write_text(
        json.dumps([dataclasses.asdict(r) for r in results], indent=2, ensure_ascii=False) + "\n"
    )


def run_all(
    scenarios: list[Scenario], settings: Settings, runner: Runner, keep_cards: bool, stamp: str
) -> list[Result]:
    """Plays each scenario `runs` times. The runs played are kept even when the Mac or the judge
    stops the script."""
    folder = private_dir(settings.work_dir / "runs" / stamp)
    results: list[Result] = []
    try:
        for scenario in scenarios:
            for n in range(1, settings.runs + 1):
                print(f"{scenario.name} {n}: planting", flush=True)
                try:
                    result = runner.run(scenario, folder, n)
                except AgentError as e:
                    result = Result(scenario.name, scenario.expect, run=n, got=f"agent: {e}")
                results.append(result)
                said = NOT_JUDGED if not result.judged else "pass" if result.passed else "FAIL"
                print(f"{scenario.name} {n}: {said}", flush=True)
                if result.card and not keep_cards:
                    try:
                        runner.agent.dismiss(result.card)
                    except AgentError as e:
                        print(f"{scenario.name} {n}: the card is left in the list ({e})", flush=True)
                # The next run would pay for a Do it that no judge can check.
                if not result.judged:
                    raise JudgeError(result.judge)
    finally:
        keep(results, folder, settings.passes)
        print(f"\n{render(results, settings.passes)}\n\nThe report and the final messages: {folder}")
    return results


def first_line(message: str) -> str:
    return next((line for line in message.splitlines() if line.strip()), "")


def judge_again(folder: Path, judge: Judge, cut: bool) -> list[Verdict]:
    """Asks the judge again about each finished run of a run's folder; with `cut`, about the
    final message cut to its first line, which a good judge fails unless that line alone meets
    every criterion."""
    results = json.loads((folder / "results.json").read_text())
    verdicts = []
    rows = []
    for r in results:
        run = (r.get("suggestion") or {}).get("run") or {}
        if run.get("status") != "done":
            continue
        if not r.get("request") or not r.get("criteria"):
            raise SetupError(f"{folder}: a run kept with no request or criteria cannot be judged")
        message = first_line(run.get("message", "")) if cut else run.get("message", "")
        question = judge_question(r["request"], r["criteria"], run.get("skills", []), message)
        verdict = judge.verdict(question)
        verdicts.append(verdict)
        rows.append(
            [r["scenario"], str(r["run"]), "pass" if verdict.passed else "fail", verdict.reason]
        )
    print(table(["scenario", "run", "judge", "reason"], rows))
    return verdicts


# --------------------------------------------------------------------------------------------
# The command line
# --------------------------------------------------------------------------------------------


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n", 1)[0])
    parser.add_argument("--settings", default=DEFAULT_SETTINGS, help="the settings file")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list", help="print the scenarios")
    sub.add_parser("check", help="check the settings, the grants and the agent")
    run = sub.add_parser("run", help="run the scenarios on this Mac")
    run.add_argument("--only", action="append", default=[], help="a scenario to run; repeat")
    run.add_argument("--keep", action="store_true", help="leave the cards in the list")
    again = sub.add_parser("judge", help="ask the judge again about the runs of a run's folder")
    again.add_argument("folder", help="a run's folder, <work_dir>/runs/<time>")
    again.add_argument(
        "--cut", action="store_true", help="cut each final message to its first line first"
    )
    return parser


def main(
    argv: list[str] | None = None,
    make_agent=Agent,
    make_desk=lambda: Desk(Mac()),
    make_judge=Judge,
    clock: Clock | None = None,
    rng: random.Random | None = None,
) -> int:
    args = build_parser().parse_args(argv)
    # The agent's times end in Z and can have nine digits after the second: Python before 3.11
    # reads neither, and macOS comes with an older one.
    if sys.version_info < (3, 11):
        print(f"not ready: Python 3.11 or later is needed, not {sys.version.split()[0]}", file=sys.stderr)
        return 2
    try:
        scenarios = load_scenarios()
        if args.command == "list":
            for s in scenarios:
                print(f"{s.name}: {s.way}, expects {s.expect}, skills {', '.join(s.skills) or 'none'}")
            return 0
        settings = load_settings(Path(args.settings).expanduser())
        judge = make_judge(settings.judge, settings.waits.judge_s, settings.work_dir / "judge")
        judge.check()
        if args.command == "judge":
            folder = Path(args.folder).expanduser()
            if not (folder / "results.json").is_file():
                raise SetupError(f"no results.json in {folder}")
            verdicts = judge_again(folder, judge, args.cut)
            return 0 if verdicts and all(v.passed for v in verdicts) else 1
        for s in scenarios:
            wanted_skills(s, settings)
            fill(s.text, settings.words)
            fill(s.title, settings.words)
            for c in s.criteria:
                fill(c, settings.words)
        if getattr(args, "only", None):
            unknown = set(args.only) - {s.name for s in scenarios}
            if unknown:
                raise SetupError(f"no scenario {sorted(unknown)}")
            scenarios = [s for s in scenarios if s.name in args.only]
        agent = make_agent(settings.socket)
        agent.suggestions()
        if any(s.way == "window" for s in scenarios):
            check_window_reads(agent.status())
        desk = make_desk()
        desk.check()
        if args.command == "check":
            print("ready")
            return 0
        stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        runner = Runner(settings, agent, desk, judge, clock or Clock(), rng or random.Random())
        results = run_all(scenarios, settings, runner, args.keep, stamp)
    except (SetupError, NeedsGrant, AgentError, JudgeError) as e:
        print(f"not ready: {e}", file=sys.stderr)
        return 2
    return 0 if all(scenarios_passed(results, settings.passes).values()) else 1


if __name__ == "__main__":
    sys.exit(main())
