#!/usr/bin/env python3
"""The suggestions, end to end, on a Mac, with one command.

Each run of a scenario puts a request where the person would see it (a note in a window, a note
in Notes, a chat page in Chrome, or an idea typed into a Claude Code chat). For a request that is
to give a card, it waits for the suggestion Construct makes of it, presses Do it the way the
Suggestions page does, checks that the run used the skills the scenario expects, and asks a judge
model whether the final message meets the scenario's criteria. For a request that is to give
none, it waits until the agent has looked at the request it read, and checks that no card came.
For a request that a later record is to revise, it waits for the card, types that record into a
Claude Code chat, and checks that the card is closed, or changed in place with no second card. Each
scenario is played several times. The script prints one table and exits non-zero when a scenario fails.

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
import contextlib
import dataclasses
import datetime
import html
import http.server
import json
import os
import random
import re
import shlex
import shutil
import socket
import subprocess
import sys
import threading
import typing
from collections.abc import Callable, Collection, Iterator
from pathlib import Path

REFERENCE_SESSION = Path(__file__).resolve().parent.parent / "reference-session" / "reference_session.py"
sys.path.insert(0, str(REFERENCE_SESSION.parent))

from reference_session import (  # noqa: E402
    CHROME_BUNDLE,
    NUDGE_EVERY_S,
    Clock,
    Mac,
    NeedsGrant,
    ask_relay,
    table,
)

SCENARIOS = Path(__file__).with_name("scenarios.json")
DEFAULT_SETTINGS = "~/.config/construct/suggestions-e2e.json"
TEXTEDIT_BUNDLE = "com.apple.TextEdit"
NOTES_BUNDLE = "com.apple.Notes"
# The Notes folder a note is written in, and deleted with it.
NOTES_FOLDER = "suggestions-e2e"
CHROME_BINARY = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
# Where the request is put: a note in a TextEdit window, a note in Notes, a chat page in Chrome, or
# an idea typed into a Claude Code chat.
WAYS = ("window", "notes", "page", "chat")
# What the run must get: the card of the request, no card, or the card of the request and none of
# the other messages on its page; or the card of the request, which a later record from another
# source then closes, or changes in place.
EXPECTS = ("suggestion", "none", "one", "closed", "changed")
# The expects whose run revises the card of the request with a later record.
REVISED = ("closed", "changed")
# What a revised run got when the request or the later record gave a second card.
ANOTHER_CARD = "another card"
# Where the request sits on a page: in view, in a conversation the person did not open, or far
# above the newest messages, which are in view.
PLACES = ("shown", "unopened", "scrolled")
# What a page shows: a chat, or an issue of a tracker with its comments, newest last.
LAYOUTS = ("chat", "issue")
# The neutral rows between a scrolled request and the newest messages.
SCROLL_ROWS = 80
# The colleagues a request comes from: a first name and a surname, made up, drawn for each run.
COLLEAGUES = (
    "Nora", "Maya", "Lena", "Omar", "Iris", "Tomas", "Clara", "Felix", "Hana", "Rui",
    "Elif", "Jonas", "Sara", "Mila", "Anya", "Kai", "Zoe", "Ines", "Theo", "Lina",
)  # fmt: skip
SURNAMES = (
    "Berg", "Costa", "Dahl", "Ekman", "Falk", "Grau", "Holm", "Ivers", "Jansen", "Kovac",
    "Lind", "Moreau", "Novak", "Ortiz", "Petrov", "Quinn", "Rossi", "Sato", "Torres", "Vidal",
)  # fmt: skip
# The colleagues who asked in an earlier run, in the work folder: a line is the colleague, a tab
# and the text of the scenario as a JSON string; a colleague with no text counts for every text.
ASKED = "asked.txt"
# A suggestion is the one planted when this share of the words of its quote is in the planted text.
QUOTE_MATCH = 0.5
# How many times a window that lost the front is raised again before the scenario gives up.
FOCUS_RETRIES = 3
# How long a window that was just opened may take to come to the front.
FRONT_WAIT_S = 10.0
# What a Claude Code chat shows under its input line once it takes input, in the default mode or
# in another permission mode, and what it shows when it first asks to trust its folder.
CHAT_READY = ("? for shortcuts", "shift+tab to cycle")
CHAT_TRUST = "trust this folder"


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
    # How long after the later record is typed the card may take to be closed or changed.
    revision_s: float = 120.0
    # How long a Claude Code chat may take to start and take input.
    chat_ready_s: float = 60.0
    poll_s: float = 2.0


@dataclasses.dataclass(frozen=True)
class Settings:
    words: dict[str, str]
    skills: dict[str, str]
    socket: Path
    away_app: str
    work_dir: Path
    waits: Waits
    # The chat the person types an idea into: a real `claude` with no tool and no MCP server, so
    # that it cannot do the idea itself, and in the default permission mode, which asks nothing on
    # start. It runs in `chat_dir`, which the person trusted once.
    chat: tuple[str, ...] = (
        "claude", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--permission-mode", "default",
    )
    chat_dir: Path = Path()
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
    known = {
        "words", "skills", "socket", "away_app", "work_dir", "waits", "judge", "runs", "passes",
        "chat", "chat_dir",
    }  # fmt: skip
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
    commands = {key: raw.get(key, list(getattr(Settings, key))) for key in ("judge", "chat")}
    for key, command in commands.items():
        if type(command) is not list or not command or not all(type(p) is str for p in command):
            raise SetupError(f"{path}: `{key}` must be a list of strings, the command and its arguments")
    work_dir = Path(raw["work_dir"]).expanduser()
    return Settings(
        words={str(k): str(v) for k, v in raw["words"].items()},
        skills={str(k): str(v) for k, v in raw["skills"].items()},
        socket=Path(raw["socket"]).expanduser() if raw.get("socket") else agent_socket(),
        away_app=raw.get("away_app", "Finder"),
        work_dir=work_dir,
        waits=Waits(**{k: float(v) for k, v in waits.items()}),
        chat=tuple(commands["chat"]),
        chat_dir=Path(raw["chat_dir"]).expanduser() if raw.get("chat_dir") else work_dir / "chat",
        judge=tuple(commands["judge"]),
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
    # The other messages of a page, oldest first; the request comes after them unless `place`
    # puts it elsewhere.
    others: tuple[str, ...] = ()
    place: str = "shown"
    # An issue page shows the title, a description, and the other messages and the request as its
    # comments, each `author: text`.
    layout: str = "chat"
    description: str = ""
    # The later record that closes or changes the card, typed into a Claude Code chat: another
    # source than the request.
    revision: str = ""


def load_scenarios(path: Path = SCENARIOS) -> list[Scenario]:
    scenarios = []
    names = set()
    fields = {f.name for f in dataclasses.fields(Scenario)}
    optional = {"others", "place", "layout", "description", "revision"}
    for raw in json.loads(path.read_text()):
        if not fields - optional <= set(raw) <= fields:
            raise SetupError(
                f"{path}: a scenario needs {sorted(fields - optional)}, and may have "
                f"{sorted(optional)}, got {sorted(raw)}"
            )
        scenario = Scenario(
            **{
                **raw,
                "skills": tuple(raw["skills"]),
                "criteria": tuple(raw["criteria"]),
                "others": tuple(raw.get("others", ())),
            }
        )
        if (
            scenario.way not in WAYS
            or scenario.expect not in EXPECTS
            or scenario.place not in PLACES
            or scenario.layout not in LAYOUTS
        ):
            raise SetupError(
                f"{path}: {scenario.name}: way {scenario.way}, expect {scenario.expect}, "
                f"place {scenario.place}, layout {scenario.layout}"
            )
        if scenario.layout == "issue":
            if scenario.way != "page" or scenario.place != "shown" or not scenario.description:
                raise SetupError(
                    f"{path}: {scenario.name}: an issue is a page with a description, its comments in view; "
                    f"got way {scenario.way}, place {scenario.place}, description {scenario.description!r}"
                )
            # A comment that the person wrote is not a request to them: the agent makes no card of it.
            authors = [comment_of(c).author for c in (*scenario.others, scenario.text)]
            if not all(authors) or any("{person}" in a for a in authors):
                raise SetupError(
                    f"{path}: {scenario.name}: each comment of an issue is `author: text`, by someone "
                    f"other than {{person}}; got authors {authors}"
                )
        elif scenario.description:
            raise SetupError(f"{path}: {scenario.name}: only an issue has a description")
        if bool(scenario.title) == (scenario.way == "chat"):
            raise SetupError(f"{path}: {scenario.name}: an idea in a chat has no title, every other way has one")
        if (scenario.others or scenario.place != "shown") and scenario.way != "page":
            raise SetupError(f"{path}: {scenario.name}: only a page has other messages and a place")
        if scenario.expect in ("suggestion", *REVISED) and not all(
            w in scenario.text for w in ("{run}", "{colleague}")
        ):
            raise SetupError(
                f"{path}: {scenario.name}: a request that is to give a card needs {{colleague}} "
                "and {run}: the agent does not suggest a dismissed request again"
            )
        if bool(scenario.revision) != (scenario.expect in REVISED):
            raise SetupError(f"{path}: {scenario.name}: a revision goes with expect {' or '.join(REVISED)}, and only")
        if scenario.revision:
            # The later record comes from another source than the request: a reply in the same
            # one is the agent's ordinary case.
            if scenario.way == "chat":
                raise SetupError(f"{path}: {scenario.name}: a revision is typed into a chat, so the request is not")
            if "{run}" not in scenario.revision:
                raise SetupError(f"{path}: {scenario.name}: the revision needs {{run}}, to name the same request")
        if scenario.expect == "suggestion":
            if not scenario.criteria:
                raise SetupError(f"{path}: {scenario.name}: a run needs criteria for the judge")
        elif scenario.option or scenario.skills or scenario.criteria:
            raise SetupError(f"{path}: {scenario.name}: no Do it is run on {scenario.expect}")
        if scenario.expect in ("none", "one"):
            # A card that came by mistake is dismissed, and the agent never suggests it again: a
            # text that is the same on every run would hide the mistake from the next runs.
            if "{run}" not in scenario.text:
                raise SetupError(f"{path}: {scenario.name}: the text needs {{run}}, so that each run is new")
        if scenario.place == "unopened" and not scenario.others:
            raise SetupError(f"{path}: {scenario.name}: the open conversation needs other messages")
        if scenario.expect == "one" and (scenario.way != "page" or not scenario.others or scenario.place != "shown"):
            raise SetupError(f"{path}: {scenario.name}: one card of several needs a page with other messages in view")
        if scenario.name in names:
            raise SetupError(f"{path}: {scenario.name} twice")
        names.add(scenario.name)
        scenarios.append(scenario)
    return scenarios


def day_name(day: datetime.date) -> str:
    """A day as a chat writes it: `Thursday, 4 December`."""
    return f"{day:%A}, {day.day} {day:%B}"


def run_words(
    rng: random.Random, person: str, asked: set[str], today: datetime.date, taken: Collection[str] = ()
) -> dict[str, str]:
    """The words that change on every run. The agent never suggests a request again once it was
    dismissed or closed: the id of a suggestion is who asks and what, and the summary of what does
    not always keep the number. So a request that is to give a card on every run comes from a
    colleague not in `asked`, the colleagues who asked with the same text before, and asks with a
    number drawn for the run. `other` is a second colleague, for the messages around it,
    `week_ago` the day a week before today, and `key` the key of the issue a page shows. The number
    and the key are not in `taken`, those of the earlier runs: a card names one run, and the agent
    does not take the request of one run for the issue of another."""
    names = [
        f"{first} {last}" for first in COLLEAGUES for last in SURNAMES if first.lower() != person.lower()
    ]
    fresh = [n for n in names if n not in asked]
    if not fresh:
        raise SetupError(f"every colleague of the list has asked with this text before (see {ASKED})")
    colleague = rng.choice(fresh)
    other = rng.choice([n for n in names if n.split()[0] != colleague.split()[0]])
    week_ago = today - datetime.timedelta(days=7)
    return {
        "colleague": colleague,
        "run": not_taken(lambda: str(rng.randint(1000, 9999)), taken),
        "other": other,
        "week_ago": day_name(week_ago),
        "key": not_taken(lambda: f"PRJ-{rng.randint(10000, 99999)}", taken),
    }


def not_taken(draw: Callable[[], str], taken: Collection[str]) -> str:
    while (drawn := draw()) in taken:
        pass
    return drawn


def fill(text: str, words: dict[str, str], per_run: dict[str, str] | None = None) -> str:
    """The text with the words of the settings, and those of the run, in place of `{person}`,
    `{colleague}`, `{run}` and the like."""
    per_run = per_run or {
        "colleague": f"{COLLEAGUES[0]} {SURNAMES[0]}",
        "run": "0000",
        "other": f"{COLLEAGUES[1]} {SURNAMES[1]}",
        "week_ago": "Monday, 1 January",
        "key": "PRJ-10000",
    }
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
{{"reason": "one sentence of at most 40 words", "verdict": "pass"}}
Write the reason first: say for each criterion, in order, whether the message meets it. Then \
give the verdict that follows from the reason: "pass" only when the message meets every \
criterion, else "fail".
"""


def is_scrubbed(name: str) -> bool:
    """Whether the judge and the chat go without the variable `name`: the agent's rule for the
    `claude` it starts. A key, or what a parent Claude Code session set."""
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
# The chat: a real `claude` that the person types into, through the reference session's relay
# --------------------------------------------------------------------------------------------


def squeezed(text: str) -> str:
    """`text` in lower case without its spaces: the chat moves the cursor for a space, and the
    relay drops the move."""
    return "".join(text.split()).lower()


class Chat:
    """The relay runs the chat in a pseudo-terminal and types what it is sent, as a person at the
    keyboard would: Construct ignores a session nobody typed in, such as a script's `claude -p`."""

    def __init__(self, command: tuple[str, ...], folder: Path) -> None:
        self.command = command
        self.folder = folder
        self.sock = f"/tmp/suggestions-e2e-{os.getpid()}.sock"
        self.process: subprocess.Popen | None = None

    def start(self) -> None:
        # The chat is the person's own: it goes without what a parent Claude Code session set.
        env = {k: v for k, v in os.environ.items() if not is_scrubbed(k)}
        self.process = subprocess.Popen(
            [
                sys.executable, str(REFERENCE_SESSION), "relay", "--sock", self.sock,
                "--title", "suggestions-e2e", "--cwd", str(self.folder), "--", *self.command,
            ],  # fmt: skip
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=env,
        )

    def screen(self) -> str:
        """The last text the chat printed; nothing while the relay is not listening yet."""
        try:
            return ask_relay(self.sock, {"tail": True})
        except OSError:
            return ""

    def ended(self) -> bool:
        """Whether the relay has ended: it ends with the chat."""
        return self.process is not None and self.process.poll() is not None

    def type(self, text: str) -> None:
        try:
            ask_relay(self.sock, {"send": text, "enter": True})
        except OSError as e:
            raise SetupError(f"the chat took no input: {e}") from e

    def stop(self) -> None:
        if self.process is None:
            return
        with contextlib.suppress(OSError):
            ask_relay(self.sock, {"send": "/exit", "enter": True})
        try:
            self.process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait(timeout=10)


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
                " (Automation of TextEdit, Notes or Google Chrome, whichever shows the request,"
                " and of the away app must be granted to the program that starts this script)"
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

    def open_in_notes(self, folder: str, body: str) -> None:
        """Writes a note of `body`, HTML whose first line is its title, in the Notes folder
        `folder`, made when it is missing, and shows it."""
        self.osa(
            'on run argv\n tell application "Notes"\n'
            "  if not (exists folder (item 1 of argv)) then make new folder with properties {name:(item 1 of argv)}\n"
            "  set n to make new note at folder (item 1 of argv) with properties {body:(item 2 of argv)}\n"
            "  show n\n  activate\n"
            " end tell\nend run",
            [folder, body],
        )

    def raise_notes(self) -> None:
        self.go_to("Notes")

    def close_in_notes(self, folder: str) -> None:
        """Deletes the Notes folder `folder` and its notes: Notes keeps them in Recently Deleted."""
        self.osa(
            'on run argv\n tell application "Notes"\n'
            "  if exists folder (item 1 of argv) then delete folder (item 1 of argv)\n"
            " end tell\nend run",
            [folder],
        )

    def has_chrome(self) -> bool:
        return CHROME_BINARY.is_file()

    def open_page(self, url: str) -> None:
        """Opens the page at `url` in a new Chrome window, at its newest message, and brings it to
        the front. A Chrome that runs already opens it behind the app in front."""
        runs = subprocess.run(["pgrep", "-xq", "Google Chrome"], check=False).returncode == 0
        try:
            hand_off = subprocess.Popen(
                [str(CHROME_BINARY), "--new-window", f"{url}#newest"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        except OSError as e:
            raise SetupError(f"Chrome did not open the page: {e}") from e
        # The binary hands the page to a Chrome that runs already, and exits; Apple events sent
        # before that may go to it and fail. With no Chrome running, it is Chrome and stays: the
        # window comes to the front by itself, and the read that follows must not be missed.
        if runs:
            with contextlib.suppress(subprocess.TimeoutExpired):
                hand_off.wait(timeout=10)
        self.raise_page()

    def raise_page(self) -> None:
        self.go_to("Google Chrome")

    def close_page(self, url: str) -> None:
        """Closes every Chrome tab of the page at `url`."""
        self.osa(
            'on run argv\n tell application "Google Chrome"\n'
            # From the last window: a window whose last tab is closed goes, and the rest move up.
            "  repeat with i from (count of windows) to 1 by -1\n"
            "   close (every tab of window i whose URL contains (item 1 of argv))\n"
            "  end repeat\n"
            " end tell\nend run",
            [url],
        )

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
    # The ids of the planted cards that were listed: the request's, and any that came for a message
    # that is to give none. They are dismissed after the run.
    cards: list[str] = dataclasses.field(default_factory=list)
    # The suggestion and its run, as the agent gave them, or under `cards` the planted cards of a
    # run that is to give none or one; kept in the run's folder only.
    suggestion: dict | None = None
    # The planted request and the criteria, with the words of the run: what the judge read.
    request: str = ""
    criteria: list[str] = dataclasses.field(default_factory=list)
    # The later record that was to close or change the card, with the words of the run.
    revision: str = ""
    # The cards that came during the run for an earlier one, dismissed: whose they were.
    late: list[str] = dataclasses.field(default_factory=list)


class Revised(typing.NamedTuple):
    # What became of the card: closed, changed, open, or another card came.
    got: str
    # The cards of the request and of the later record that are listed.
    cards: list[dict]
    # When the card was first seen as it ended.
    at: float


def words_of(text: str) -> set[str]:
    return {w for w in re.findall(r"\w+", text.lower()) if len(w) >= 3}


def share_of(suggestion: dict, planted: str) -> float:
    """The share of the words of the card's quote that are in `planted`."""
    quote = words_of(suggestion.get("quote") or suggestion.get("what") or "")
    return len(quote & words_of(planted)) / len(quote) if quote else 0.0


def is_planted(suggestion: dict, planted: str) -> bool:
    return share_of(suggestion, planted) >= QUOTE_MATCH


def names_run(suggestion: dict, words: dict[str, str]) -> bool:
    """Whether the card is of the run of `words`: it is from the run's colleague, or its quote,
    its summary or what one of its options does holds the run's number. The runs of a text differ
    only in these words, so a card of an earlier run matches the planted text of a later one."""
    texts = [suggestion.get("quote") or "", suggestion.get("what") or ""]
    texts += [c.get("does") or "" for c in suggestion.get("choices", [])]
    number = re.compile(rf"\b{re.escape(words['run'])}\b")
    return words["colleague"] in (suggestion.get("from") or "") or any(number.search(t) for t in texts)


def shows_later(suggestion: dict, planted: str, later: str) -> bool:
    """Whether the card's quote has words of the `later` record that the `planted` request has
    not: the two share most of their words, as they are about the same request."""
    quote = words_of(suggestion.get("quote") or suggestion.get("what") or "")
    return bool(quote & (words_of(later) - words_of(planted)))


def planted_one(suggestion: dict, messages: list[str]) -> int | None:
    """Which of the planted `messages` the card is about: the one with most of its quote, or none."""
    shares = [share_of(suggestion, m) for m in messages]
    best = max(range(len(messages)), key=shares.__getitem__)
    return best if shares[best] >= QUOTE_MATCH else None


def notes_body(title: str, text: str) -> str:
    """The body of a note in Notes, whose first line is its title."""
    return "".join(f"<div>{html.escape(line)}</div>" for line in [title, *text.splitlines()])


PAGE = """\
<!doctype html>
<html><head><meta charset="utf-8"><title>{title}</title>
<style>
body {{ font: 15px -apple-system, sans-serif; margin: 0; }}
nav {{ position: fixed; top: 0; left: 0; width: 180px; height: 100%; background: #eee; padding: 8px; }}
main {{ margin-left: 200px; padding: 8px; }}
p {{ margin: 6px 0; }}
/* A conversation that is not open: on the page, as in a chat app, but out of the window. */
.closed {{ position: absolute; left: -5000px; top: 0; width: 400px; }}
</style></head>
<body>
<nav><p><b>Conversations</b></p>{conversations}</nav>
<main>{open}</main>
{closed}
</body></html>
"""


def page_html(title: str, request: str, others: list[str], place: str) -> str:
    """A chat page: the other messages in the open conversation and the request where `place`
    says. The newest message has the id `newest`, so that the page opens at it."""

    def rows(messages: list[str]) -> list[str]:
        return [f"<p>{html.escape(m)}</p>" for m in messages]

    shown = list(others)
    closed = ""
    conversations = "<p>&#9679; Team</p>"
    if place == "shown":
        shown.append(request)
    elif place == "scrolled":
        filler = [f"Item {n} of the minutes: no change." for n in range(1, SCROLL_ROWS + 1)]
        shown = [request, *filler, *others]
    else:
        conversations += "<p>Direct messages (1 unread)</p>"
        closed = f'<section class="closed">{"".join(rows([request]))}</section>'
    body = rows(shown)
    body[-1] = body[-1].replace("<p>", '<p id="newest">', 1)
    return PAGE.format(
        title=html.escape(title), conversations=conversations, open="".join(body), closed=closed
    )


ISSUE = """\
<!doctype html>
<html><head><meta charset="utf-8"><title>{key} {title}</title>
<style>
body {{ font: 15px -apple-system, sans-serif; margin: 0 auto; max-width: 760px; padding: 16px; }}
dl {{ display: grid; grid-template-columns: max-content 1fr; gap: 4px 16px; }}
dt {{ color: #666; }}
article {{ border-top: 1px solid #ddd; padding: 8px 0; }}
.meta {{ color: #666; }}
</style></head>
<body>
<h1>{key} {title}</h1>
<dl><dt>State</dt><dd>In Progress</dd><dt>Assignee</dt><dd>{assignee}</dd><dt>Priority</dt><dd>Normal</dd></dl>
<h2>Description</h2>
<p>{description}</p>
<h2>Activity</h2>
{comments}
</body></html>
"""


class Comment(typing.NamedTuple):
    author: str
    text: str


def comment_of(written: str) -> Comment:
    """A comment written `author: text`; with no author when it has none."""
    author, _, text = written.partition(": ")
    return Comment(author, text) if text else Comment("", written)


def issue_html(key: str, title: str, description: str, comments: list[str], assignee: str) -> str:
    """An issue of a tracker: its fields, the description, and `comments`, oldest first, each with
    its author and how long ago it was written. The newest has the id `newest`, so that the page
    opens at it. No comment carries a mark of the reader's own, such as a link to edit it."""
    rows = []
    for n, comment in enumerate(comments):
        author, text = comment_of(comment)
        days = len(comments) - 1 - n
        when = {0: "5 minutes ago", 1: "yesterday"}.get(days, f"{days} days ago")
        newest = ' id="newest"' if days == 0 else ""
        rows.append(
            f'<article{newest}><p class="meta"><b>{html.escape(author)}</b> commented {when}</p>'
            f"<p>{html.escape(text)}</p></article>"
        )
    return ISSUE.format(
        key=html.escape(key),
        title=html.escape(title),
        assignee=html.escape(assignee),
        description=html.escape(description),
        comments="\n".join(rows),
    )


class PageHandler(http.server.BaseHTTPRequestHandler):
    server: PageServer

    def do_GET(self) -> None:
        found = self.path == f"/{self.server.name}"
        body = self.server.body if found else b""
        self.send_response(200 if found else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:
        pass


class PageServer(http.server.ThreadingHTTPServer):
    """One page, at `url` on this Mac alone, until it is closed. The agent reads a browser tab only
    when its address has a host, and a file has none."""

    daemon_threads = True

    def __init__(self, name: str, page: str) -> None:
        super().__init__(("127.0.0.1", 0), PageHandler)
        self.name = name
        self.body = page.encode()
        threading.Thread(target=self.serve_forever, daemon=True).start()

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.server_port}/{self.name}"

    def close(self) -> None:
        self.shutdown()
        self.server_close()


def check_skills(wanted: list[str], used: list[str]) -> tuple[bool, str]:
    missing = [s for s in wanted if s not in used]
    used_text = ", ".join(used) or "none"
    if missing:
        return False, f"missing {', '.join(missing)} (used {used_text})"
    return True, f"used {used_text}"


class Earlier(typing.NamedTuple):
    """A run played before, whose card may still come."""

    scenario: str
    run: int
    words: dict[str, str]
    # When the person moved on from its request.
    moved: float


class Playing(typing.NamedTuple):
    """The run being played."""

    result: Result
    words: dict[str, str]
    # The colleagues who asked with its text before it.
    asked: set[str]
    # The ids of the cards listed before the run, and of those dismissed as an earlier run's.
    before: set[str]


class Placed(typing.NamedTuple):
    # When the person moved on from the request: the wait for the card starts here.
    moved: float
    # When the agent read the request, by its `last_read`: a pass that ends after it has looked at
    # the request. A typed idea has the time it was typed; a request not read has 0.
    read: float
    # Why no card can come, or nothing.
    problem: str = ""


class Runner:
    def __init__(
        self,
        settings: Settings,
        agent: Agent,
        desk: Desk,
        judge: Judge,
        clock: Clock,
        rng: random.Random,
        make_chat: Callable[[], Chat] | None = None,
    ) -> None:
        self.rng = rng
        self.settings = settings
        self.agent = agent
        self.desk = desk
        self.judge = judge
        self.clock = clock
        self.make_chat = make_chat
        # No nudge yet: the first wait at the Mac nudges at once.
        self.last_nudge = 0.0
        self.earlier: list[Earlier] = []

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
    ) -> float:
        """Keeps a person at the Mac for `seconds`, with `front` in front when it is given. With
        `read_since`, it ends once the agent keeps a text read after that time, and gives the time
        of that read; 0 when there was none."""
        end = self.clock.now() + seconds
        retries = 0
        polled = 0.0
        while self.clock.now() < end:
            if read_since is not None and self.clock.now() - polled >= self.settings.waits.poll_s:
                polled = self.clock.now()
                read = self.last_read()
                if read > read_since:
                    return read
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
        return 0.0

    def wait_for_planted(self, playing: Playing, planted: str) -> dict | None:
        """The planted card of the run once it is listed. One that does not name the run is
        dismissed, and the wait goes on. The Mac is free meanwhile: nothing is nudged."""
        end = self.clock.now() + self.settings.waits.suggestion_s
        while True:
            for s in self.agent.suggestions():
                if s["id"] in playing.before or not is_planted(s, planted):
                    continue
                if names_run(s, playing.words):
                    return s
                self.drop(playing, s, self.earlier_run(playing, s) or "a card that names no run")
            if self.clock.now() >= end:
                return None
            self.clock.sleep(self.settings.waits.poll_s)

    def earlier_run(self, playing: Playing, card: dict) -> str | None:
        """Which earlier run the card names: one of this session, with how long after its move
        it came, or one of an earlier session, by a colleague who asked with the text then."""
        for e in reversed(self.earlier):
            if names_run(card, e.words):
                run = f"run {e.run}" if e.scenario == playing.result.scenario else f"{e.scenario} run {e.run}"
                return f"late card of {run} after {self.clock.now() - e.moved:.0f} s"
        if any(name in (card.get("from") or "") for name in playing.asked):
            return "late card of an earlier session"
        return None

    def is_late(self, playing: Playing, card: dict) -> bool:
        """Whether the card is of an earlier run, not of this one: then it is dismissed."""
        why = None if names_run(card, playing.words) else self.earlier_run(playing, card)
        if why is not None:
            self.drop(playing, card, why)
        return why is not None

    def drop(self, playing: Playing, card: dict, why: str) -> None:
        """Dismisses a card that is not the run's own and says whose it is in the run's row. The
        result of the run it is of does not change."""
        result = playing.result
        playing.before.add(card["id"])
        result.late.append(why)
        print(f"{result.scenario} {result.run}: {why}, dismissed", flush=True)
        try:
            self.agent.dismiss(card["id"])
        except AgentError as e:
            print(f"{result.scenario} {result.run}: the card is left in the list ({e})", flush=True)

    def show(
        self,
        scenario: Scenario,
        front: str,
        open_: Callable[[], None],
        refocus: Callable[[], None],
        close: Callable[[], None],
    ) -> Placed:
        """Opens a window, keeps it in front until the agent reads it, moves to the other place
        and closes the window, whatever happened."""
        try:
            open_()
            self.come_to_front(front)
            read = self.stay(self.settings.waits.read_s, front, refocus, read_since=self.clock.now())
            # A request is held until the agent reads the person at another place.
            self.desk.go_to(self.settings.away_app)
            moved = self.clock.now()
        finally:
            close()
        if not read:
            what = {"window": "note", "notes": "note in Notes"}.get(scenario.way, scenario.way)
            return Placed(moved, read, f"the agent did not read the {what} in {self.settings.waits.read_s:.0f} s")
        # That read keeps no text when the other place shows what it showed before, so the status
        # does not show it: the person stays there for a fixed time.
        self.stay(self.settings.waits.away_s)
        self.say_free(scenario)
        return Placed(moved, read)

    def say_free(self, scenario: Scenario) -> None:
        """Says that the person may use the Mac again: not before a later record still to be put."""
        if not scenario.revision:
            print(f"{scenario.name}: the Mac is free", flush=True)

    @contextlib.contextmanager
    def plant_note(self, scenario: Scenario, planted: str, per_run: dict, folder: Path) -> Iterator[Placed]:
        note = folder / f"{fill(scenario.title, self.settings.words, per_run)}.txt"
        note.write_text(planted + "\n")

        def close() -> None:
            try:
                self.desk.close_note(note)
            finally:
                note.unlink(missing_ok=True)

        yield self.show(
            scenario,
            TEXTEDIT_BUNDLE,
            lambda: self.desk.open_note(note),
            lambda: self.desk.raise_note(note),
            close,
        )

    @contextlib.contextmanager
    def plant_in_notes(self, scenario: Scenario, planted: str, per_run: dict, folder: Path) -> Iterator[Placed]:
        """A note in a folder of its own in Notes, which is deleted with the note once it was read."""
        body = notes_body(fill(scenario.title, self.settings.words, per_run), planted)
        yield self.show(
            scenario,
            NOTES_BUNDLE,
            lambda: self.desk.open_in_notes(NOTES_FOLDER, body),
            self.desk.raise_notes,
            lambda: self.desk.close_in_notes(NOTES_FOLDER),
        )

    @contextlib.contextmanager
    def plant_page(self, scenario: Scenario, planted: str, per_run: dict, folder: Path) -> Iterator[Placed]:
        """A chat page, or an issue page, in Chrome, served on this Mac until it was read."""
        title = fill(scenario.title, self.settings.words, per_run)
        others = [fill(o, self.settings.words, per_run) for o in scenario.others]
        if scenario.layout == "issue":
            description = fill(scenario.description, self.settings.words, per_run)
            person = fill("{person}", self.settings.words, per_run)
            shown = issue_html(per_run["key"], title, description, [*others, planted], person)
        else:
            shown = page_html(title, planted, others, scenario.place)
        page = PageServer(f"{scenario.name}-{per_run['run']}.html", shown)

        def close() -> None:
            try:
                self.desk.close_page(page.url)
            finally:
                page.close()

        yield self.show(scenario, CHROME_BUNDLE, lambda: self.desk.open_page(page.url), self.desk.raise_page, close)

    @contextlib.contextmanager
    def plant_idea(self, scenario: Scenario, planted: str, per_run: dict, folder: Path) -> Iterator[Placed]:
        """The idea, typed into a chat: the agent follows the chat's session log, so no window is
        kept in front. The chat ends once the run is over."""
        if self.make_chat is None:
            raise SetupError(f"{scenario.name}: no chat to type into")
        chat = self.make_chat()
        chat.start()
        try:
            self.wait_for_chat(chat)
            chat.type(planted)
            moved = self.clock.now()
            self.say_free(scenario)
            yield Placed(moved, moved)
        finally:
            chat.stop()

    def wait_for_chat(self, chat: Chat) -> None:
        end = self.clock.now() + self.settings.waits.chat_ready_s
        while True:
            shown = chat.screen()
            if squeezed(CHAT_TRUST) in squeezed(shown):
                raise SetupError(
                    f"Claude Code asks to trust {self.settings.chat_dir}: run `claude` there once, "
                    "answer Yes, and /exit"
                )
            if any(squeezed(m) in squeezed(shown) for m in CHAT_READY):
                return
            if chat.ended():
                raise SetupError(
                    f"the chat ended before it took input: run `{shlex.join(chat.command)}` in "
                    f"{chat.folder} to see why"
                )
            if self.clock.now() >= end:
                raise SetupError(
                    f"the chat did not take input in {self.settings.waits.chat_ready_s:.0f} s: "
                    f"{shown.strip()[-200:]!r}"
                )
            self.clock.sleep(1.0)

    def suggester(self) -> dict:
        return self.agent.status().get("suggestions") or {}

    def wait_for_look(self, placed: Placed, held_before: int) -> str:
        """Waits until the agent has looked at the request and holds no more requests than before
        the run; nothing, or why it did not. A pass asks about every record queued while it runs,
        so the first pass that ended after the read, asked and got an answer looked at the request.
        One with no answer, or with records put back because their answers could not be read, leaves
        them queued for the next; one that gave up records it could not read in two passes drops
        them, so the run cannot tell."""
        end = self.clock.now() + self.settings.waits.suggestion_s
        while True:
            suggester = self.suggester()
            waited = f"{self.clock.now() - placed.moved:.0f} s after the move"
            ended = sorted(
                ((datetime.datetime.fromisoformat(p["at"]).timestamp(), p) for p in suggester.get("recent", [])),
                key=lambda e: e[0],
            )
            looked = False
            for _, p in (e for e in ended if e[0] > placed.read and e[1]["asked"]):
                if p.get("given_up"):
                    return f"the agent gave up records it could not read {waited}"
                if not p["missing"] and not p.get("put_back"):
                    looked = True
                    break
            held = suggester.get("held_now", 0) - held_before
            if looked and held <= 0:
                return ""
            if self.clock.now() >= end:
                return f"{held} more held {waited}" if looked else f"the agent did not look in {waited}"
            self.clock.sleep(self.settings.waits.poll_s)

    def check_cards(
        self, playing: Playing, scenario: Scenario, messages: list[str], placed: Placed, held_before: int
    ) -> None:
        """No card for a request that is to give none, and with `one`, the card of the request,
        the first of `messages`, and none for the others. A card of an earlier run is dismissed."""
        result = playing.result
        problem = self.wait_for_look(placed, held_before)
        result.time = problem or f"looked {self.clock.now() - placed.moved:.0f} s after the move"
        result.skills = "-"
        found = {}
        for s in self.agent.suggestions():
            which = planted_one(s, messages) if s["id"] not in playing.before else None
            if which is not None and not self.is_late(playing, s):
                found.setdefault(which, []).append(s)
        result.cards = [s["id"] for cards in found.values() for s in cards]
        wanted = {0: 1} if scenario.expect == "one" else {}
        got = {which: len(cards) for which, cards in found.items()}
        result.got = (
            "none"
            if not got
            else ", ".join(f"{n} for {'the request' if w == 0 else f'message {w}'}" for w, n in sorted(got.items()))
        )
        result.suggestion = {"cards": [s for cards in found.values() for s in cards]}
        result.passed = not problem and got == wanted

    def revise(self, playing: Playing, scenario: Scenario, planted: str, moved: float, folder: Path) -> None:
        """Waits for the planted card, then types the later record into a Claude Code chat, and
        waits until the card is closed or changed in place, with no second card."""
        result, per_run = playing.result, playing.words
        found = self.wait_for_planted(playing, planted)
        if found is None:
            result.got = "none"
            result.time = f"none in {self.clock.now() - moved:.0f} s after the move"
            return
        listed = self.clock.now() - moved
        result.got = "suggestion"
        result.skills = "-"
        result.suggestion = found
        result.cards = [found["id"]]
        later = fill(scenario.revision, self.settings.words, per_run)
        result.revision = later
        record = Scenario(
            name=scenario.name,
            way="chat",
            expect=scenario.expect,
            title="",
            text=scenario.revision,
            option="",
            skills=(),
            criteria=(),
        )
        try:
            with self.plant_idea(record, later, per_run, folder) as placed:
                if placed.problem:
                    result.time = f"card {listed:.0f} s, {placed.problem}"
                    return
                revised = self.wait_for_revision(playing, found, planted, later)
        except SetupError:
            # The Mac stops the script before the run is kept: its card is not left in the list.
            try:
                self.agent.dismiss(found["id"])
            except AgentError as e:
                print(f"{scenario.name}: the card is left in the list ({e})", flush=True)
            raise
        result.got = revised.got
        result.cards = [s["id"] for s in revised.cards]
        result.suggestion = {"card": found, "after": revised.cards}
        result.time = f"card {listed:.0f} s, {revised.got} {revised.at - placed.moved:.0f} s after the revision"
        result.passed = revised.got == scenario.expect

    def wait_for_revision(self, playing: Playing, found: dict, planted: str, later: str) -> Revised:
        """What the `later` record did to the card `found` of the `planted` request, once
        `revision_s` passed: the card is `closed` (its id is not listed), `changed` (its quote
        shows the later record) or still `open`; or, as soon as one is listed, there is another
        card of either text. The whole wait is watched, as a second card of the later record may
        come a pass after the first one changed. A card of an earlier run is dismissed. The Mac
        is free meanwhile: nothing is nudged."""
        end = self.clock.now() + self.settings.waits.revision_s
        seen: tuple[str, float] | None = None
        while True:
            listed = self.agent.suggestions()
            same = next((s for s in listed if s["id"] == found["id"]), None)
            others = [
                s
                for s in listed
                if s["id"] not in playing.before
                and s["id"] != found["id"]
                and planted_one(s, [planted, later]) is not None
                and not self.is_late(playing, s)
            ]
            cards = ([same] if same else []) + others
            if others:
                return Revised(ANOTHER_CARD, cards, self.clock.now())
            got = "closed" if same is None else "changed" if shows_later(same, planted, later) else "open"
            if seen is None or seen[0] != got:
                seen = (got, self.clock.now())
            if self.clock.now() >= end:
                return Revised(got, cards, seen[1])
            self.clock.sleep(self.settings.waits.poll_s)

    def run(self, scenario: Scenario, folder: Path, n: int = 1) -> Result:
        result = Result(scenario.name, scenario.expect, run=n)
        wanted = wanted_skills(scenario, self.settings)
        asked_file = self.settings.work_dir / ASKED
        lines = asked_file.read_text().splitlines() if asked_file.is_file() else []
        text = json.dumps(scenario.text)
        asked = {n for n, _, t in (line.partition("\t") for line in lines) if n and t in ("", text)}
        today = datetime.date.fromtimestamp(self.clock.now())
        taken = {e.words[k] for e in self.earlier for k in ("run", "key")}
        per_run = run_words(self.rng, self.settings.words.get("person", ""), asked, today, taken)
        with asked_file.open("a") as f:
            f.write(f"{per_run['colleague']}\t{text}\n")
        planted = fill(scenario.text, self.settings.words, per_run)
        result.request = planted
        result.criteria = [fill(c, self.settings.words, per_run) for c in scenario.criteria]
        playing = Playing(result, per_run, asked, {s["id"] for s in self.agent.suggestions()})
        held_before = self.suggester().get("held_now", 0)
        plant = {
            "window": self.plant_note,
            "notes": self.plant_in_notes,
            "page": self.plant_page,
            "chat": self.plant_idea,
        }
        with plant[scenario.way](scenario, planted, per_run, folder) as placed:
            # Its card may still come during a later run.
            self.earlier.append(Earlier(scenario.name, n, per_run, placed.moved))
            if placed.problem:
                result.got = "none"
                result.time = placed.problem
                return result
            if scenario.expect == "suggestion":
                self.carry_out(playing, scenario, wanted, planted, placed.moved)
            elif scenario.revision:
                self.revise(playing, scenario, planted, placed.moved, folder)
            else:
                messages = [planted, *(fill(o, self.settings.words, per_run) for o in scenario.others)]
                self.check_cards(playing, scenario, messages, placed, held_before)
        return result

    def carry_out(self, playing: Playing, scenario: Scenario, wanted: list[str], planted: str, moved: float) -> None:
        """Waits for the planted card, runs its option, checks the skills and asks the judge."""
        result = playing.result
        found = self.wait_for_planted(playing, planted)
        if found is None:
            result.got = "none"
            result.time = f"none in {self.clock.now() - moved:.0f} s after the move"
            return
        result.got = "suggestion"
        listed = self.clock.now() - moved
        result.suggestion = found
        result.cards = [found["id"]]
        choices = [c["id"] for c in found.get("choices", [])]
        if scenario.option not in choices:
            result.skills = f"no {scenario.option} on the card ({', '.join(choices) or 'none'})"
            result.time = f"card {listed:.0f} s"
            return
        run_start = self.clock.now()
        try:
            done = self.agent.run(found["id"], scenario.option, self.settings.waits.run_s)
        except AgentError as e:
            result.skills = f"the run failed: {e}"
            result.time = f"card {listed:.0f} s"
            return
        result.suggestion = done
        result.time = f"card {listed:.0f} s, run {self.clock.now() - run_start:.0f} s"
        run = done.get("run") or {}
        if run.get("status") != "done":
            result.skills = f"the run ended {run.get('status')}: {run.get('message', '')[:80]}"
            return
        skills_ok, result.skills = check_skills(wanted, run.get("skills", []))
        question = judge_question(
            planted, result.criteria, run.get("skills", []), run.get("message", "")
        )
        try:
            verdict = self.judge.verdict(question)
        except JudgeError as e:
            result.judge, result.judged = str(e), False
            return
        result.judge = f"{'pass' if verdict.passed else 'fail'}: {verdict.reason}"
        result.passed = skills_ok and verdict.passed


# --------------------------------------------------------------------------------------------
# The report
# --------------------------------------------------------------------------------------------

HEADER = ["scenario", "run", "expected", "got", "skills", "judge", "time", "result"]
NOT_JUDGED = "not judged"


def needed(played: list[Result], passes: int) -> int:
    """The runs that must pass: `passes` for a request that is to give its card, revised or not;
    every run when a card must not come, or when a revised request gave a second card in one run,
    for one wrong card is a fault however rare."""
    second = any(r.got == ANOTHER_CARD for r in played)
    return passes if played[0].expected in ("suggestion", *REVISED) and not second else len(played)


def scenarios_passed(results: list[Result], passes: int) -> dict[str, bool]:
    """Each scenario, in the order played, and whether as many of its runs passed as it needs."""
    played = {
        name: [r for r in results if r.scenario == name] for name in dict.fromkeys(r.scenario for r in results)
    }
    return {name: sum(r.passed for r in runs) >= needed(runs, passes) for name, runs in played.items()}


def render(results: list[Result], passes: int) -> str:
    rows = [
        [
            r.scenario,
            str(r.run),
            r.expected,
            r.got,
            r.skills,
            r.judge,
            "; ".join(t for t in (r.time, *r.late) if t),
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
            f"{needed(played, passes)} needed: {verdict}"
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
                for card in [] if keep_cards else result.cards:
                    try:
                        runner.agent.dismiss(card)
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
    make_chat=Chat,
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
            # An issue shows the person as its assignee.
            assignee = ("{person}",) if s.layout == "issue" else ()
            for text in (s.text, s.title, s.description, s.revision, *s.others, *s.criteria, *assignee):
                fill(text, settings.words)
        if getattr(args, "only", None):
            unknown = set(args.only) - {s.name for s in scenarios}
            if unknown:
                raise SetupError(f"no scenario {sorted(unknown)}")
            scenarios = [s for s in scenarios if s.name in args.only]
        # A revision is typed into a chat.
        ways = {s.way for s in scenarios} | ({"chat"} if any(s.revision for s in scenarios) else set())
        if "chat" in ways:
            if shutil.which(settings.chat[0]) is None:
                raise SetupError(f"the chat command {settings.chat[0]} is not on the PATH")
            if not settings.chat_dir.is_dir():
                raise SetupError(
                    f"no chat folder {settings.chat_dir}: make it, run `claude` there once, answer "
                    "Yes to trust it, and /exit"
                )
        agent = make_agent(settings.socket)
        agent.suggestions()
        if ways & {"window", "notes", "page"}:
            check_window_reads(agent.status())
        desk = make_desk()
        desk.check()
        if "page" in ways and not desk.has_chrome():
            raise SetupError(f"no Google Chrome at {CHROME_BINARY}")
        if args.command == "check":
            print("ready")
            return 0
        stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        runner = Runner(
            settings,
            agent,
            desk,
            judge,
            clock or Clock(),
            rng or random.Random(),
            lambda: make_chat(settings.chat, settings.chat_dir),
        )
        results = run_all(scenarios, settings, runner, args.keep, stamp)
    except (SetupError, NeedsGrant, AgentError, JudgeError) as e:
        print(f"not ready: {e}", file=sys.stderr)
        return 2
    return 0 if all(scenarios_passed(results, settings.passes).values()) else 1


if __name__ == "__main__":
    sys.exit(main())
