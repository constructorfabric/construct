#!/usr/bin/env python3
"""The suggestions, end to end, on a Mac, with one command.

Each scenario puts a request where the person would see it, waits for the suggestion Construct
makes of it, presses Do it the way the Suggestions page does, and checks that the run used the
skills the scenario expects. The script prints one table and exits non-zero when a scenario fails.

    suggestions_e2e.py list                     the scenarios, touch nothing
    suggestions_e2e.py check                    the settings, the grants and the agent, touch nothing
    suggestions_e2e.py run                      every scenario, on this Mac
    suggestions_e2e.py run --only NAME          one scenario

What a run needs and what it touches is in the README next to this file. The settings file holds
everything that belongs to one Mac and one person; the script holds no personal path or name.
Only the standard library is used.
"""

from __future__ import annotations

import argparse
import dataclasses
import datetime
import json
import random
import re
import socket
import subprocess
import sys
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
    poll_s: float = 2.0


@dataclasses.dataclass(frozen=True)
class Settings:
    words: dict[str, str]
    skills: dict[str, str]
    socket: Path
    away_app: str
    work_dir: Path
    waits: Waits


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
    known = {"words", "skills", "socket", "away_app", "work_dir", "waits"}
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
    return Settings(
        words={str(k): str(v) for k, v in raw["words"].items()},
        skills={str(k): str(v) for k, v in raw["skills"].items()},
        socket=Path(raw["socket"]).expanduser() if raw.get("socket") else agent_socket(),
        away_app=raw.get("away_app", "Finder"),
        work_dir=Path(raw["work_dir"]).expanduser(),
        waits=Waits(**{k: float(v) for k, v in waits.items()}),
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


def load_scenarios(path: Path = SCENARIOS) -> list[Scenario]:
    scenarios = []
    names = set()
    for raw in json.loads(path.read_text()):
        fields = {f.name for f in dataclasses.fields(Scenario)}
        if set(raw) != fields:
            raise SetupError(f"{path}: a scenario needs exactly {sorted(fields)}, got {sorted(raw)}")
        scenario = Scenario(**{**raw, "skills": tuple(raw["skills"])})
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
    got: str = ""
    skills: str = ""
    judge: str = "-"
    time: str = ""
    passed: bool = False
    # The id of the planted card, once it was listed.
    card: str = ""
    # The suggestion and its run, as the agent gave them; kept in the run's folder only.
    suggestion: dict | None = None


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
        self, settings: Settings, agent: Agent, desk: Desk, clock: Clock, rng: random.Random
    ) -> None:
        self.rng = rng
        self.settings = settings
        self.agent = agent
        self.desk = desk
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

    def run(self, scenario: Scenario, folder: Path) -> Result:
        result = Result(scenario.name, scenario.expect)
        wanted = wanted_skills(scenario, self.settings)
        asked_file = self.settings.work_dir / ASKED
        asked = set(asked_file.read_text().splitlines()) if asked_file.is_file() else set()
        per_run = run_words(self.rng, self.settings.words.get("person", ""), asked)
        with asked_file.open("a") as f:
            f.write(per_run["colleague"] + "\n")
        planted = fill(scenario.text, self.settings.words, per_run)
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
        result.passed, result.skills = check_skills(wanted, run.get("skills", []))
        return result


# --------------------------------------------------------------------------------------------
# The report
# --------------------------------------------------------------------------------------------

HEADER = ["scenario", "expected", "got", "skills", "judge", "time", "result"]


def render(results: list[Result]) -> str:
    rows = [
        [r.scenario, r.expected, r.got, r.skills, r.judge, r.time, "pass" if r.passed else "FAIL"]
        for r in results
    ]
    passed = sum(r.passed for r in results)
    return f"{table(HEADER, rows)}\n\n{passed} of {len(results)} passed"


def private_dir(path: Path) -> Path:
    path.mkdir(parents=True, exist_ok=True)
    path.chmod(0o700)
    return path


def keep(results: list[Result], folder: Path) -> None:
    """The table and the suggestions with their runs, in the run's own folder only: a final
    message can hold anything the run read."""
    (folder / "report.md").write_text(render(results) + "\n")
    (folder / "results.json").write_text(
        json.dumps([dataclasses.asdict(r) for r in results], indent=2, ensure_ascii=False) + "\n"
    )


def run_all(
    scenarios: list[Scenario], settings: Settings, runner: Runner, keep_cards: bool, stamp: str
) -> list[Result]:
    folder = private_dir(settings.work_dir / "runs" / stamp)
    results = []
    for scenario in scenarios:
        print(f"{scenario.name}: planting", flush=True)
        try:
            result = runner.run(scenario, folder)
        except AgentError as e:
            result = Result(scenario.name, scenario.expect, got=f"agent: {e}")
        results.append(result)
        print(f"{scenario.name}: {'pass' if result.passed else 'FAIL'}", flush=True)
        if result.card and not keep_cards:
            try:
                runner.agent.dismiss(result.card)
            except AgentError as e:
                print(f"{scenario.name}: the card is left in the list ({e})", flush=True)
    keep(results, folder)
    print(f"\n{render(results)}\n\nThe report and the final messages: {folder}")
    return results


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
    return parser


def main(
    argv: list[str] | None = None,
    make_agent=Agent,
    make_desk=lambda: Desk(Mac()),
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
        for s in scenarios:
            wanted_skills(s, settings)
            fill(s.text, settings.words)
            fill(s.title, settings.words)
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
        runner = Runner(settings, agent, desk, clock or Clock(), rng or random.Random())
        results = run_all(scenarios, settings, runner, args.keep, stamp)
    except (SetupError, NeedsGrant, AgentError) as e:
        print(f"not ready: {e}", file=sys.stderr)
        return 2
    return 0 if all(r.passed for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
