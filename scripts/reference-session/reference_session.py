#!/usr/bin/env python3
"""A scripted session on a Mac, and the true time it gives.

The script plays a person at the computer for hours with nobody there: it keeps several real
Claude Code, Codex and Claude app chats open, switches between them (and a Chrome window) at
random moments, types a small prompt now and then, stays idle, and writes its own record of what
was in front and when. That record is the true time the agent's screenshot readers are measured
against (requirement 6 of ROL-18648).

    reference_session.py plan   --seed 7 --minutes 140      print the plan, touch nothing
    reference_session.py run    --seed 7 --minutes 140      play it on this Mac
    reference_session.py run    --profile smoke             a short run to check the setup
    reference_session.py run    --dry-run                   play it on a fake Mac, in no time
    reference_session.py report RECORD.jsonl                the time per chat and per app

Only the standard library is used. What it needs on the Mac:

* the grants of the program that starts it: Accessibility (to move the pointer, type, and raise
  and size windows) and Automation of System Events. A run cannot click the prompts, so when one
  is missing the script says which and stops;
* `claude` and `codex` signed in, Claude.app signed in, Google Chrome installed;
* an unlocked screen that stays on: the script holds it awake with `caffeinate`, and never locks
  it (unlocking needs a password).

What the script touches: windows it opens itself (Terminal windows named `refsess:<chat>` and a
Chrome with a profile of its own), the Claude app (one new session, a few prompts), and the
pointer and keyboard, as a person would. It stops at once, and tidies up, when it sees input it
did not make, or when something else holds the front for long.

The chats are real and cost quota, so the prompts are small and the Claude Code chats use Haiku.
No key is read or printed. The record holds what was in front and when, never what was on the
screen or in a chat.
"""

from __future__ import annotations

import argparse
import contextlib
import ctypes
import dataclasses
import datetime
import errno
import fcntl
import json
import os
import pty
import random
import re
import select
import shlex
import shutil
import signal
import socket
import struct
import subprocess
import sys
import termios
import time
import tty
from collections import defaultdict
from pathlib import Path
from typing import Callable, Iterable

# The sampler's idle limit (seconds): the person is away when the last input is older. An away
# segment is longer than this by a margin, a present one never lets the last input get that old.
IDLE_LIMIT_S = 120
NUDGE_EVERY_S = 20
TICK_S = 1.0
# A person's input that the script did not make: idle shorter than the script's own gap by this.
HUMAN_SLACK_S = 3.0
# How long something else may hold the front before the script raises its window again, and how
# many times it does that in a segment before it gives up.
FOCUS_LOST_TICKS = 4
FOCUS_RETRIES = 3
# Input that the script did not make, seen twice within this many seconds, is a person.
FOREIGN_WINDOW_S = 30.0
# The readings: at random moments the script keeps a screenshot, the text of the front window
# and the front app with its window title. The gaps are exponential around this mean, never
# shorter than the minimum and never longer than the maximum.
READING_MEAN_S = 40.0
READING_MIN_GAP_S = 10.0
READING_MAX_GAP_S = 160.0
# What the text reader may spend on one window: nodes of the accessibility tree, and seconds.
AX_MAX_NODES = 2500
AX_MAX_SECONDS = 4.0

HOME_ENV = "REFSESSION_HOME"
CLAUDE_APP_BUNDLE = "com.anthropic.claudefordesktop"
TERMINAL_BUNDLE = "com.apple.Terminal"
CHROME_BUNDLE = "com.google.Chrome"


# --------------------------------------------------------------------------------------------
# The chats and what is typed into them
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass(frozen=True)
class Chat:
    id: str
    tool: str  # "claude-code" | "codex" | "claude-app"
    app: str  # the application whose window shows it
    topic: str
    prompts: tuple[str, ...]


# Each chat has a topic of its own, so that what a screenshot shows tells the chats apart.
CHATS: dict[str, Chat] = {
    "cc-1": Chat(
        "cc-1",
        "claude-code",
        "Terminal",
        "tides and sailing",
        (
            "In two sentences: why are there two high tides a day?",
            "In two sentences: what is a spring tide?",
            "In two sentences: what does a tide table list?",
            "In two sentences: how do sailors use the tide to enter a harbour?",
            "In two sentences: what is slack water?",
            "In two sentences: why is the tide range in a bay larger than at open sea?",
        ),
    ),
    "cc-2": Chat(
        "cc-2",
        "claude-code",
        "Terminal",
        "sourdough baking",
        (
            "In two sentences: what is a sourdough starter?",
            "In two sentences: how long should a loaf proof?",
            "In two sentences: why does dough need salt?",
            "In two sentences: what is autolyse?",
            "In two sentences: why does a loaf get a crust in a hot pot?",
            "In two sentences: how do I know a starter is ready to use?",
        ),
    ),
    "cx-1": Chat(
        "cx-1",
        "codex",
        "Terminal",
        "chess openings",
        (
            "In two sentences: what is the Italian Game?",
            "In two sentences: what idea is behind the Sicilian Defence?",
            "In two sentences: why do players castle early?",
            "In two sentences: what is a gambit?",
            "In two sentences: what is the Queen's Gambit?",
            "In two sentences: what is a fianchetto?",
        ),
    ),
    "ca-1": Chat(
        "ca-1",
        "claude-app",
        "Claude",
        "vegetable gardening",
        (
            "In two sentences: when should tomatoes be planted out?",
            "In two sentences: why do gardeners rotate crops?",
            "In two sentences: what does mulch do for a bed?",
            "In two sentences: how deep should garlic cloves go?",
            "In two sentences: what is companion planting?",
            "In two sentences: how often should beans be watered?",
        ),
    ),
}
TERMINAL_CHATS = ("cc-1", "cc-2", "cx-1")
APPS = {"chrome": "Chrome"}

# What makes a chat's agent work for a long time without spending tokens: a command that waits.
# `sleep` alone is refused by Claude Code in the foreground, so Python does the waiting.
LONG_PROMPT = (
    "Run this with the Bash tool, with timeout 600000: "
    "python3 -c 'import time; time.sleep({n})'. When it ends, run it once more the same way. "
    "Then reply with the single word done."
)
LONG_WAIT_S = 440


# --------------------------------------------------------------------------------------------
# The plan
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass(frozen=True)
class Seg:
    """One stretch of the session: what is in front, how long, and what the person does."""

    i: int
    scene: str
    kind: str  # "chat" | "app" | "idle" | "lock"
    target: str  # a chat id or an app id; for idle and lock, what stays in front
    seconds: int
    person: str  # "present" | "away" | "locked"
    # (offset in the segment, prompt key): a number is the n-th prompt of the chat, "long" the
    # long-running one.
    prompts: tuple[tuple[int, str], ...] = ()


def _seg(scene: str, kind: str, target: str, seconds: int, prompts=()) -> Seg:
    person = {"idle": "away", "lock": "locked"}.get(kind, "present")
    return Seg(0, scene, kind, target, seconds, person, tuple(prompts))


def _scenes(rng: random.Random) -> list[list[Seg]]:
    """The stretches the story's acceptance asks for, each a few segments in a fixed shape."""
    away = rng.choice(["cx-1", "cc-2"])
    return [
        # Two Claude Code chats in turn on the screen, ten minutes each.
        [
            _seg("turns", "chat", "cc-1", 600, [(5, "next")]),
            _seg("turns", "chat", "cc-2", 600, [(5, "next")]),
        ],
        # The agent of one chat works for a quarter of an hour while the person is in another.
        [
            _seg("agent-away", "chat", "cc-1", 25, [(3, "long")]),
            _seg("agent-away", "chat", "cc-2", 900, [(10, "next"), (480, "next")]),
            _seg("agent-away", "chat", "cc-1", 90, []),
        ],
        # Chrome for five minutes.
        [_seg("chrome", "app", "chrome", 300)],
        # A chat stays in front while the person is away, and then the screen "locks".
        [
            _seg("away", "chat", away, 40, [(5, "next")]),
            _seg("away", "idle", away, 240),
            _seg("away", "lock", away, 240),
        ],
        # The Claude app.
        [_seg("claude-app", "chat", "ca-1", 480, [(8, "next"), (200, "next")])],
    ]


MIX_WEIGHTS = {"cc-1": 22, "cc-2": 22, "cx-1": 20, "ca-1": 12, "chrome": 16, "idle": 8}


def _mix(rng: random.Random, seconds: int, previous: str) -> list[Seg]:
    """Random switching: segments of random length among the chats and Chrome, for `seconds`.
    `previous` is what was in front before; the first segment is something else."""
    out: list[Seg] = []
    left = seconds
    while left >= 30:
        names = [k for k in MIX_WEIGHTS if k != previous]
        if left < IDLE_LIMIT_S + 60 or (out and out[-1].kind == "idle"):
            names.remove("idle")
        pick = rng.choices(names, [MIX_WEIGHTS[k] for k in names])[0]
        length = min(int(40 * (300 / 40) ** rng.random()), left)  # 40 s to 300 s, log-uniform
        if left - length < 30:
            length = left
        if pick == "idle":
            length = min(max(length, IDLE_LIMIT_S + 40), left)
            out.append(_seg("mix", "idle", previous, length))
            left -= length
            continue
        prompts: list[tuple[int, str]] = []
        if pick in CHATS:
            if rng.random() < 0.7:
                prompts.append((rng.randint(3, 10), "next"))
            if length >= 180 and rng.random() < 0.3:
                prompts.append((int(length * 0.6), "next"))
        out.append(_seg("mix", "app" if pick in APPS else "chat", pick, length, prompts))
        previous = pick
        left -= length
    return out


def make_plan(seed: int, minutes: int, profile: str = "full") -> list[Seg]:
    """The plan of a session: the same seed and length give the same plan."""
    rng = random.Random(seed)
    if profile == "smoke":
        parts = [
            _seg("smoke", "chat", "cc-1", 70, [(5, "long15")]),
            _seg("smoke", "chat", "cx-1", 45, [(5, "next")]),
            _seg("smoke", "chat", "ca-1", 50, [(8, "next")]),
            _seg("smoke", "app", "chrome", 30),
            _seg("smoke", "chat", "cc-2", 45, [(5, "next")]),
            _seg("smoke", "idle", "cc-2", IDLE_LIMIT_S + 20),
        ]
    else:
        scenes = _scenes(rng)
        rng.shuffle(scenes)
        planned = sum(s.seconds for scene in scenes for s in scene)
        spare = max(0, minutes * 60 - planned)
        cuts = sorted(rng.randint(0, spare) for _ in scenes)
        gaps = [b - a for a, b in zip([0, *cuts], [*cuts, spare])]
        parts = []
        previous = "cc-2"
        for gap, scene in zip(gaps, [*scenes, []]):
            filler = _mix(rng, gap, previous)
            parts += filler
            parts += scene
            if parts:
                previous = parts[-1].target
    return [dataclasses.replace(s, i=n) for n, s in enumerate(parts)]


def describe_plan(plan: Iterable[Seg]) -> str:
    lines, at = [], 0
    for s in plan:
        lines.append(
            f"{s.i:>3}  {at // 60:>3}:{at % 60:02d}  {s.seconds:>4}s  {s.scene:<10} "
            f"{s.kind:<5} {s.target:<7} {s.person:<7} {len(s.prompts)} prompts"
        )
        at += s.seconds
    lines.append(f"total {at // 60} min {at % 60} s, {len(lines)} segments")
    return "\n".join(lines)


# --------------------------------------------------------------------------------------------
# The record, and the true time read from it
# --------------------------------------------------------------------------------------------


class Record:
    """The script's own record: one JSON object a line, flushed as it is written."""

    def __init__(self, path: Path, clock: "Clock") -> None:
        path.parent.mkdir(parents=True, exist_ok=True)
        self.path = path
        self.clock = clock
        self.file = path.open("a", encoding="utf-8")

    def write(self, ev: str, **fields) -> None:
        line = {"t": round(self.clock.now(), 3), "ev": ev, **fields}
        self.file.write(json.dumps(line, separators=(",", ":"), sort_keys=False) + "\n")
        self.file.flush()
        os.fsync(self.file.fileno())

    def close(self) -> None:
        self.file.close()


def read_record(path: Path) -> list[dict]:
    events = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            events.append(json.loads(line))
    return events


@dataclasses.dataclass
class Stretch:
    """A segment as it was observed: from the moment its window was in front to the moment the
    script began to leave it."""

    i: int
    scene: str
    kind: str
    target: str
    person: str
    t0: float
    t1: float

    @property
    def seconds(self) -> float:
        return max(0.0, self.t1 - self.t0)


def stretches(events: list[dict]) -> list[Stretch]:
    """The observed stretches. A segment of an absent person begins with the time the sampler
    still counts as presence: the last input is younger than the idle limit."""
    open_: dict[int, dict] = {}
    out: list[Stretch] = []
    for e in events:
        if e["ev"] == "seg_start":
            open_[e["i"]] = e
        elif e["ev"] == "seg_end" and e["i"] in open_:
            s = open_.pop(e["i"])
            head = min(float(s.get("present_s", 0.0)), e["t"] - s["t"])
            cut = s["t"] + head
            if head > 0:
                out.append(Stretch(e["i"], s["scene"], s["kind"], s["target"], "present", s["t"], cut))
            out.append(Stretch(e["i"], s["scene"], s["kind"], s["target"], s["person"], cut, e["t"]))
    return out


def true_time(events: list[dict]) -> dict:
    """The person's time per chat and per application, and the time nobody was there."""
    per_chat: dict[str, dict[str, float]] = defaultdict(lambda: defaultdict(float))
    per_app: dict[str, dict[str, float]] = defaultdict(lambda: defaultdict(float))
    per_scene: dict[str, dict[str, float]] = defaultdict(lambda: defaultdict(float))
    total = defaultdict(float)
    for s in stretches(events):
        total[s.person] += s.seconds
        if s.target in CHATS:
            per_chat[s.target][s.person] += s.seconds
            app = CHATS[s.target].app
        else:
            app = APPS.get(s.target, s.target)
        per_app[app][s.person] += s.seconds
        per_scene[s.scene][f"{s.target}:{s.person}"] += s.seconds
    return {
        "chat": {k: dict(v) for k, v in per_chat.items()},
        "app": {k: dict(v) for k, v in per_app.items()},
        "scene": {k: dict(v) for k, v in per_scene.items()},
        "total": dict(total),
    }


def _mmss(seconds: float) -> str:
    s = round(seconds)
    return f"{s // 60}:{s % 60:02d}"


def _hms(seconds: float) -> str:
    s = round(seconds)
    return f"{s // 3600}:{s % 3600 // 60:02d}:{s % 60:02d}"


def table(header: list[str], rows: list[list[str]], right: frozenset[int] = frozenset()) -> str:
    """A Markdown table written the way mdformat writes it, so that the file is already formatted."""
    widths = [max(3, len(h), *(len(r[c]) for r in rows)) for c, h in enumerate(header)]

    def cell(c: int, text: str) -> str:
        return text.rjust(widths[c]) if c in right else text.ljust(widths[c])

    def rule(c: int) -> str:
        return ("-" * (widths[c] - 1) + ":") if c in right else "-" * widths[c]

    out = ["| " + " | ".join(cell(c, h) for c, h in enumerate(header)) + " |"]
    out.append("| " + " | ".join(rule(c) for c in range(len(header))) + " |")
    for r in rows:
        out.append("| " + " | ".join(cell(c, x) for c, x in enumerate(r)) + " |")
    return "\n".join(out)


def readings_section(readings: list[dict]) -> list[str]:
    """What the readings were: how many, how far apart, and of which application. Their content
    is in the run's folder; the record holds only sizes and times."""
    if not readings:
        return []
    gaps = [b["t"] - a["t"] for a, b in zip(readings, readings[1:])]
    shots = sum(1 for r in readings if r["shot_bytes"] > 0)
    texts = sum(1 for r in readings if r["text_chars"] > 0)
    per_app: dict[str, list[dict]] = defaultdict(list)
    for r in readings:
        per_app[r["app"]].append(r)
    rows = [
        [app, str(len(rs)), str(sum(1 for r in rs if r["shot_bytes"] > 0)),
         str(sum(1 for r in rs if r["text_chars"] > 0))]
        for app, rs in sorted(per_app.items())
    ]  # fmt: skip
    out = [
        "## Readings",
        "",
        f"At {len(readings)} random moments the script kept a screenshot, the text of the front "
        "window read through Accessibility, and the front application with its window title. "
        "They are in the run's folder and nowhere else: this record holds only their sizes and "
        f"times. The mean gap between two readings was {_mmss(sum(gaps) / len(gaps)) if gaps else '0:00'}"
        f" (minutes:seconds); {shots} screenshots and {texts} window texts were kept.",
        "",
        table(
            ["application in front", "readings", "screenshots", "window texts"],
            rows,
            right=frozenset({1, 2, 3}),
        ),
        "",
    ]
    return out


def render_report(events: list[dict]) -> str:
    """The reference report: the person's time per chat and per application for one run."""
    start = next((e for e in events if e["ev"] == "session"), None)
    end = next((e for e in reversed(events) if e["ev"] == "end"), None)
    t = true_time(events)
    segs = stretches(events)
    present = t["total"].get("present", 0.0)
    away = t["total"].get("away", 0.0)
    locked = t["total"].get("locked", 0.0)
    first = min((s.t0 for s in segs), default=0.0)
    last = max((s.t1 for s in segs), default=0.0)
    wall = last - first
    transition = max(0.0, wall - (present + away + locked))
    prompts = [e for e in events if e["ev"] == "prompt"]
    problems = [e for e in events if e["ev"] == "problem"]
    out = ["# Reference session: the true time", ""]
    if start:
        out += [
            f"Run `{start['run']}`, seed {start['seed']}, profile `{start['profile']}`, "
            f"macOS {start['host'].get('macos', '?')}.",
            "",
        ]
    out += [
        f"The script held the Mac for {_hms(wall)} in {len({s.i for s in segs})} segments and "
        f"typed {len(prompts)} prompts; it ended with `{end['reason'] if end else 'no end'}`. "
        f"A person was present for {_hms(present)} and absent for {_hms(away + locked)} "
        f"({_hms(away)} away, {_hms(locked)} locked). The remaining {_hms(transition)} is the "
        "time the script spent switching, which belongs to nobody.",
        "",
        "## Per chat",
        "",
        "A chat gets the person's time while it is the front window and the person is there: "
        f"the script moves the pointer at least every {NUDGE_EVERY_S} s, so the last input is "
        f"never older than the {IDLE_LIMIT_S} s idle limit. After the last input of an absent "
        "person, the first "
        f"{IDLE_LIMIT_S} s still count as present, as the agent's sampler counts them.",
        "",
    ]
    rows = []
    for cid, chat in CHATS.items():
        d = t["chat"].get(cid, {})
        rows.append(
            [
                cid,
                chat.tool,
                _mmss(d.get("present", 0)),
                _mmss(d.get("away", 0) + d.get("locked", 0)),
                str(len({s.i for s in segs if s.target == cid and s.kind == "chat"})),
            ]
        )
    out += [
        table(
            ["chat", "tool", "person's time", "in front, nobody there", "visits"],
            rows,
            right=frozenset({2, 3, 4}),
        ),
        "",
        "## Per application",
        "",
    ]
    rows = []
    for app, d in sorted(t["app"].items()):
        rows.append(
            [
                {"Claude": "Claude app"}.get(app, app),
                _mmss(d.get("present", 0)),
                _mmss(d.get("away", 0) + d.get("locked", 0)),
            ]
        )
    out += [
        table(
            ["application in front", "person present", "in front, nobody there"],
            rows,
            right=frozenset({1, 2}),
        ),
        "",
        "Chrome, and everything that is no chat, is no chat's time.",
        "",
        "## The scenes the story's acceptance asks for",
        "",
    ]
    rows = []
    for scene, d in sorted(t["scene"].items()):
        for key, sec in sorted(d.items()):
            target, person = key.split(":")
            rows.append([scene, target, person, _mmss(sec)])
    out += [table(["scene", "front", "person", "time"], rows, right=frozenset({3})), ""]
    out += readings_section([e for e in events if e["ev"] == "reading"])
    if problems:
        out += ["## Problems met", ""]
        out += [f"- `{p['step']}`: {p['what']}" for p in problems]
        out += [""]
    return "\n".join(out).rstrip("\n") + "\n"


# --------------------------------------------------------------------------------------------
# The clock
# --------------------------------------------------------------------------------------------


class Clock:
    def now(self) -> float:
        return time.time()

    def sleep(self, seconds: float) -> None:
        time.sleep(seconds)


class FakeClock(Clock):
    """A clock that moves only when it is slept on, so a dry run takes no time."""

    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self._now = start

    def now(self) -> float:
        return self._now

    def sleep(self, seconds: float) -> None:
        self._now += seconds


# --------------------------------------------------------------------------------------------
# The Mac
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass(frozen=True)
class Front:
    name: str
    bundle: str
    pid: int


class NeedsGrant(Exception):
    """A grant the script needs is missing; the text says which."""


def _run(cmd: list[str], timeout: float = 20.0) -> str:
    done = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
    if done.returncode != 0:
        raise RuntimeError(f"{cmd[0]} failed: {done.stderr.strip()[:200]}")
    return done.stdout


class Mac:
    """What the script needs of the machine: the signals, the input, the windows."""

    def __init__(self) -> None:
        cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
        ax = ctypes.CDLL(
            "/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices"
        )

        class Point(ctypes.Structure):
            _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]

        class Size(ctypes.Structure):
            _fields_ = [("w", ctypes.c_double), ("h", ctypes.c_double)]

        class Rect(ctypes.Structure):
            _fields_ = [("origin", Point), ("size", Size)]

        self.Point = Point
        self.cg, self.cf, self.ax = cg, cf, ax
        cg.CGEventSourceSecondsSinceLastEventType.restype = ctypes.c_double
        cg.CGEventSourceSecondsSinceLastEventType.argtypes = [ctypes.c_int32, ctypes.c_uint32]
        cg.CGEventCreate.restype = ctypes.c_void_p
        cg.CGEventCreate.argtypes = [ctypes.c_void_p]
        cg.CGEventGetLocation.restype = Point
        cg.CGEventGetLocation.argtypes = [ctypes.c_void_p]
        cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
        cg.CGEventCreateMouseEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            Point,
            ctypes.c_uint32,
        ]
        cg.CGEventCreateKeyboardEvent.restype = ctypes.c_void_p
        cg.CGEventCreateKeyboardEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_bool]
        cg.CGEventKeyboardSetUnicodeString.argtypes = [
            ctypes.c_void_p,
            ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_uint16),
        ]
        cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
        cg.CGMainDisplayID.restype = ctypes.c_uint32
        cg.CGDisplayIsAsleep.argtypes = [ctypes.c_uint32]
        cg.CGDisplayIsAsleep.restype = ctypes.c_int32
        cg.CGDisplayBounds.restype = Rect
        cg.CGDisplayBounds.argtypes = [ctypes.c_uint32]
        cg.CGSessionCopyCurrentDictionary.restype = ctypes.c_void_p
        cf.CFRelease.argtypes = [ctypes.c_void_p]
        cf.CFStringCreateWithCString.restype = ctypes.c_void_p
        cf.CFStringCreateWithCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
        cf.CFDictionaryGetValue.restype = ctypes.c_void_p
        cf.CFDictionaryGetValue.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        ax.AXIsProcessTrusted.restype = ctypes.c_bool
        cg.CGPreflightScreenCaptureAccess.restype = ctypes.c_bool
        cf.CFGetTypeID.restype = ctypes.c_ulong
        cf.CFGetTypeID.argtypes = [ctypes.c_void_p]
        cf.CFStringGetTypeID.restype = ctypes.c_ulong
        cf.CFArrayGetTypeID.restype = ctypes.c_ulong
        cf.CFStringGetLength.restype = ctypes.c_long
        cf.CFStringGetLength.argtypes = [ctypes.c_void_p]
        cf.CFStringGetCString.restype = ctypes.c_bool
        cf.CFStringGetCString.argtypes = [
            ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32,
        ]  # fmt: skip
        cf.CFArrayGetCount.restype = ctypes.c_long
        cf.CFArrayGetCount.argtypes = [ctypes.c_void_p]
        cf.CFArrayGetValueAtIndex.restype = ctypes.c_void_p
        cf.CFArrayGetValueAtIndex.argtypes = [ctypes.c_void_p, ctypes.c_long]
        cf.CFRetain.restype = ctypes.c_void_p
        cf.CFRetain.argtypes = [ctypes.c_void_p]
        ax.AXUIElementCreateApplication.restype = ctypes.c_void_p
        ax.AXUIElementCreateApplication.argtypes = [ctypes.c_int32]
        ax.AXUIElementCopyAttributeValue.restype = ctypes.c_int32
        ax.AXUIElementCopyAttributeValue.argtypes = [
            ctypes.c_void_p, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p),
        ]  # fmt: skip
        ax.AXUIElementSetAttributeValue.restype = ctypes.c_int32
        ax.AXUIElementSetAttributeValue.argtypes = [
            ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p,
        ]  # fmt: skip
        ax.AXUIElementSetMessagingTimeout.restype = ctypes.c_int32
        ax.AXUIElementSetMessagingTimeout.argtypes = [ctypes.c_void_p, ctypes.c_float]
        self.cf_true = ctypes.c_void_p.in_dll(cf, "kCFBooleanTrue")
        self.ax_on: set[int] = set()  # the processes whose accessibility tree was asked for
        self.chrome_pid = 0
        self.chrome_dir: Path | None = None

    # -- signals

    def idle_s(self) -> float:
        """Seconds since the last input of any kind: the reading the agent's sampler uses."""
        return self.cg.CGEventSourceSecondsSinceLastEventType(1, 0xFFFFFFFF)

    def locked_or_off(self) -> bool:
        if self.cg.CGDisplayIsAsleep(self.cg.CGMainDisplayID()):
            return True
        session = self.cg.CGSessionCopyCurrentDictionary()
        if not session:
            return True
        try:
            key = self.cf.CFStringCreateWithCString(None, b"CGSSessionScreenIsLocked", 0x08000100)
            try:
                return bool(self.cf.CFDictionaryGetValue(session, key))
            finally:
                self.cf.CFRelease(key)
        finally:
            self.cf.CFRelease(session)

    def front(self) -> Front | None:
        asn = _run(["lsappinfo", "front"]).strip()
        if not asn:
            return None
        info = _run(["lsappinfo", "info", "-only", "bundleid", "-only", "pid", "-only", "name", asn])
        name = re.search(r'^"([^"]*)"', info)
        bundle = re.search(r'bundleID="([^"]*)"', info)
        pid = re.search(r"pid = (\d+)", info)
        return Front(
            name.group(1) if name else "",
            bundle.group(1) if bundle else "",
            int(pid.group(1)) if pid else 0,
        )

    def check_grants(self, readings: bool = True) -> None:
        if not self.ax.AXIsProcessTrusted():
            raise NeedsGrant(
                "Accessibility is not granted to the program that starts this script "
                "(System Settings, Privacy and Security, Accessibility)"
            )
        if readings and not self.cg.CGPreflightScreenCaptureAccess():
            raise NeedsGrant(
                "Screen Recording is not granted to the program that starts this script "
                "(System Settings, Privacy and Security, Screen & System Audio Recording)"
            )
        try:
            self.osa('tell application "System Events" to get name of first process', [])
        except RuntimeError as e:
            raise NeedsGrant(
                f"Automation of System Events is not granted to the program that starts this "
                f"script ({e})"
            ) from e

    def screen(self) -> tuple[int, int]:
        b = self.cg.CGDisplayBounds(self.cg.CGMainDisplayID())
        return int(b.size.w), int(b.size.h)

    # -- the readings

    def screenshot(self, path: Path) -> int:
        """A PNG of the main display, silent. Returns its size in bytes."""
        _run(["screencapture", "-x", "-m", "-t", "png", str(path)], timeout=30)
        return path.stat().st_size

    def _cfstr(self, text: str) -> int:
        return self.cf.CFStringCreateWithCString(None, text.encode(), 0x08000100)

    def _py_str(self, ref: int | None) -> str | None:
        """The text of a CFString, None for anything else."""
        if not ref or self.cf.CFGetTypeID(ref) != self.cf.CFStringGetTypeID():
            return None
        size = self.cf.CFStringGetLength(ref) * 4 + 1
        buf = ctypes.create_string_buffer(size)
        if not self.cf.CFStringGetCString(ref, buf, size, 0x08000100):
            return None
        return buf.value.decode("utf-8", "replace")

    def _attr(self, element: int, name: str) -> int | None:
        """An attribute of an accessibility element; the caller releases it."""
        key = self._cfstr(name)
        try:
            out = ctypes.c_void_p()
            err = self.ax.AXUIElementCopyAttributeValue(element, key, ctypes.byref(out))
            return out.value if err == 0 else None
        finally:
            self.cf.CFRelease(key)

    def _attr_str(self, element: int, name: str) -> str | None:
        ref = self._attr(element, name)
        if ref is None:
            return None
        try:
            return self._py_str(ref)
        finally:
            self.cf.CFRelease(ref)

    def _children(self, element: int) -> list[int]:
        """The children of an element, each retained for the caller."""
        ref = self._attr(element, "AXChildren")
        if ref is None:
            return []
        try:
            if self.cf.CFGetTypeID(ref) != self.cf.CFArrayGetTypeID():
                return []
            return [
                self.cf.CFRetain(self.cf.CFArrayGetValueAtIndex(ref, i))
                for i in range(self.cf.CFArrayGetCount(ref))
            ]
        finally:
            self.cf.CFRelease(ref)

    def window_text(self, pid: int, tree: bool) -> tuple[str, str, int]:
        """What the accessibility interface says of the front window of a process: its title, the
        text it holds (every value, title and description, once, in the order of the tree), and
        how many elements were visited. `tree` asks an Electron app or Chrome to build its tree,
        which they do only for a client that asks."""
        app = self.ax.AXUIElementCreateApplication(pid)
        if not app:
            raise RuntimeError(f"no accessibility element for process {pid}")
        queue: list[int] = []
        try:
            self.ax.AXUIElementSetMessagingTimeout(app, 2.0)
            if tree and pid not in self.ax_on:
                for name in ("AXManualAccessibility", "AXEnhancedUserInterface"):
                    key = self._cfstr(name)
                    self.ax.AXUIElementSetAttributeValue(app, key, self.cf_true)
                    self.cf.CFRelease(key)
                self.ax_on.add(pid)
                time.sleep(1.0)  # the tree is built after the request
            window = self._attr(app, "AXFocusedWindow") or self._attr(app, "AXMainWindow")
            if window is None:
                raise RuntimeError(f"process {pid} has no front window to read")
            title = self._attr_str(window, "AXTitle") or ""
            queue.append(window)
            seen: set[str] = set()
            parts: list[str] = []
            nodes = 0
            deadline = time.monotonic() + AX_MAX_SECONDS
            while queue and nodes < AX_MAX_NODES and time.monotonic() < deadline:
                element = queue.pop(0)
                nodes += 1
                try:
                    for name in ("AXValue", "AXTitle", "AXDescription"):
                        text = self._attr_str(element, name)
                        if text and text.strip() and text not in seen:
                            seen.add(text)
                            parts.append(text)
                    queue.extend(self._children(element))
                finally:
                    self.cf.CFRelease(element)
            return title, "\n".join(parts), nodes
        finally:
            for element in queue:
                self.cf.CFRelease(element)
            self.cf.CFRelease(app)

    # -- input, as a person gives it

    def _post(self, event: int) -> None:
        self.cg.CGEventPost(0, event)  # the HID tap: counts as the person's input
        self.cf.CFRelease(event)

    def nudge(self) -> None:
        """Moves the pointer one point and back: input that changes nothing on the screen."""
        here = self.cg.CGEventGetLocation(self.cg.CGEventCreate(None))
        for dx in (1.0, 0.0):
            moved = self.Point(here.x + dx, here.y)
            self._post(self.cg.CGEventCreateMouseEvent(None, 5, moved, 0))  # mouse moved
            time.sleep(0.05)

    def type_text(self, text: str, delay: float = 0.03) -> None:
        for ch in text:
            units = (ctypes.c_uint16 * 2)(*struct.unpack("<2H", ch.encode("utf-16-le").ljust(4, b"\0")))
            n = len(ch.encode("utf-16-le")) // 2
            for down in (True, False):
                ev = self.cg.CGEventCreateKeyboardEvent(None, 0, down)
                self.cg.CGEventKeyboardSetUnicodeString(ev, n, units)
                self._post(ev)
            time.sleep(delay)

    def key_return(self) -> None:
        for down in (True, False):
            self._post(self.cg.CGEventCreateKeyboardEvent(None, 36, down))
            time.sleep(0.03)

    # -- windows

    def osa(self, script: str, args: list[str]) -> str:
        return _run(["osascript", "-e", script, *args], timeout=30).strip()

    def raise_terminal(self, title: str) -> str:
        return self.osa(
            'on run argv\n tell application "System Events" to tell process "Terminal"\n'
            "  set frontmost to true\n"
            "  set w to first window whose name contains (item 1 of argv)\n"
            '  perform action "AXRaise" of w\n  return name of w\n end tell\nend run',
            [title],
        )

    def front_terminal_window(self) -> str:
        return self.osa(
            'tell application "System Events" to tell process "Terminal" to get name of window 1',
            [],
        )

    def place_terminal(self, title: str, x: int, y: int, w: int, h: int) -> None:
        self.osa(
            'on run argv\n tell application "System Events" to tell process "Terminal"\n'
            "  set win to first window whose name contains (item 1 of argv)\n"
            "  set position of win to {(item 2 of argv) as integer, (item 3 of argv) as integer}\n"
            "  set size of win to {(item 4 of argv) as integer, (item 5 of argv) as integer}\n"
            " end tell\nend run",
            [title, str(x), str(y), str(w), str(h)],
        )

    def close_terminal(self, title: str) -> None:
        self.osa(
            'on run argv\n tell application "System Events" to tell process "Terminal"\n'
            "  set win to first window whose name contains (item 1 of argv)\n"
            '  click (first button of win whose subrole is "AXCloseButton")\n'
            " end tell\nend run",
            [title],
        )

    def open_terminal_script(self, path: Path) -> None:
        _run(["open", "-a", "Terminal", str(path)])

    def raise_pid(self, pid: int) -> None:
        self.osa(
            'on run argv\n tell application "System Events"\n'
            "  set frontmost of (first process whose unix id is (item 1 of argv as integer)) "
            "to true\n end tell\nend run",
            [str(pid)],
        )

    def open_claude_app(self) -> None:
        _run(["open", "-a", "Claude"])

    def claude_new_session(self) -> None:
        self.osa(
            'tell application "System Events" to tell process "Claude" to click menu item '
            '"New Session" of menu 1 of menu bar item "File" of menu bar 1',
            [],
        )

    def start_chrome(self, profile: Path, url: str, rect: tuple[int, int, int, int]) -> int:
        x, y, w, h = rect
        profile.mkdir(parents=True, exist_ok=True)
        subprocess.Popen(
            [
                "open", "-n", "-a", "Google Chrome", "--args",
                f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check",
                f"--window-position={x},{y}", f"--window-size={w},{h}", "--new-window", url,
            ]
        )  # fmt: skip
        for _ in range(40):
            time.sleep(0.5)
            found = subprocess.run(
                ["pgrep", "-f", f"user-data-dir={profile}"], capture_output=True, text=True
            ).stdout.split()
            for pid in map(int, found):
                cmd = subprocess.run(
                    ["ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True
                ).stdout
                if "--type=" not in cmd and "Google Chrome" in cmd:
                    self.chrome_pid, self.chrome_dir = pid, profile
                    return pid
        raise RuntimeError("Chrome did not start")

    def stop_chrome(self) -> None:
        if self.chrome_pid:
            with contextlib.suppress(ProcessLookupError):
                os.kill(self.chrome_pid, signal.SIGTERM)
        if self.chrome_dir:
            time.sleep(2)
            shutil.rmtree(self.chrome_dir, ignore_errors=True)


class FakeMac:
    """A Mac that does nothing, for a dry run and the tests: it only remembers what was asked."""

    def __init__(self, clock: Clock) -> None:
        self.clock = clock
        self.calls: list[tuple] = []
        self.in_front: Front = Front("", "", 0)
        self.last_input = clock.now()
        self.human_at: float | None = None
        self.chrome_pid = 300

    def idle_s(self) -> float:
        last = max(self.last_input, self.human_at or 0.0)
        return self.clock.now() - last

    def locked_or_off(self) -> bool:
        return False

    def front(self) -> Front | None:
        return self.in_front

    def check_grants(self, readings: bool = True) -> None:
        pass

    def screen(self) -> tuple[int, int]:
        return 1440, 932

    def screenshot(self, path: Path) -> int:
        self.calls.append(("screenshot", path.name))
        path.write_bytes(b"\x89PNG fake")
        return path.stat().st_size

    def window_text(self, pid: int, tree: bool) -> tuple[str, str, int]:
        self.calls.append(("window-text", pid))
        return f"window of {self.in_front.name}", f"text of {self.in_front.name}", 3

    def nudge(self) -> None:
        self.calls.append(("nudge",))
        self.last_input = self.clock.now()

    def type_text(self, text: str, delay: float = 0.03) -> None:
        self.calls.append(("type", len(text)))
        self.last_input = self.clock.now()

    def key_return(self) -> None:
        self.last_input = self.clock.now()

    def raise_terminal(self, title: str) -> str:
        self.calls.append(("raise", title))
        self.in_front = Front("Terminal", TERMINAL_BUNDLE, 100)
        return title

    def front_terminal_window(self) -> str:
        return next((c[1] for c in reversed(self.calls) if c[0] == "raise"), "")

    def place_terminal(self, title: str, x: int, y: int, w: int, h: int) -> None:
        self.calls.append(("place", title))

    def close_terminal(self, title: str) -> None:
        self.calls.append(("close", title))

    def open_terminal_script(self, path: Path) -> None:
        self.calls.append(("open-terminal", path.name))

    def raise_pid(self, pid: int) -> None:
        self.in_front = Front("Google Chrome", CHROME_BUNDLE, pid)

    def open_claude_app(self) -> None:
        self.in_front = Front("Claude", CLAUDE_APP_BUNDLE, 200)

    def claude_new_session(self) -> None:
        self.calls.append(("new-session",))

    def start_chrome(self, profile: Path, url: str, rect: tuple[int, int, int, int]) -> int:
        return 300

    def stop_chrome(self) -> None:
        pass


# --------------------------------------------------------------------------------------------
# The relay: a window that shows a chat and takes the prompts from a socket
# --------------------------------------------------------------------------------------------

TITLE_SEQ = re.compile(rb"\x1b\][012];[^\x07\x1b]*(?:\x07|\x1b\\)")
ANSI_SEQ = re.compile(rb"\x1b\[[0-9;?<>=]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][0-9A-B]")


def strip_titles(pending: bytes, data: bytes) -> tuple[bytes, bytes]:
    """Takes the window-title sequences out of what a chat prints (a chat sets a title of its
    own, which would hide the name the script finds the window by). Returns what to print and
    the unfinished end of a sequence to hold back until more comes."""
    buf = TITLE_SEQ.sub(b"", pending + data)
    cut = buf.rfind(b"\x1b]")
    if cut != -1 and len(buf) - cut < 512 and not re.search(rb"\x07|\x1b\\", buf[cut:]):
        return buf[:cut], buf[cut:]
    return buf, b""


def relay(
    sock_path: str, title: str, cwd: str, cmd: list[str], auto: list[tuple[str, str]]
) -> int:
    """Runs `cmd` in a pseudo-terminal in `cwd`, shows it in this terminal, and also types what
    arrives on the socket into it, as a person at the keyboard would. A line `{"send": text,
    "enter": true}` types the text and then Return; `{"tail": true}` answers with the last
    printed text (for the script's own log when a chat does not answer)."""
    listener = socket.socket(socket.AF_UNIX)
    with contextlib.suppress(FileNotFoundError):
        os.unlink(sock_path)
    listener.bind(sock_path)
    os.chmod(sock_path, 0o600)
    listener.listen(4)
    out = sys.stdout.buffer
    out.write(f"\x1b]0;{title}\x07".encode())
    out.flush()
    pid, master = pty.fork()
    if pid == 0:
        os.chdir(cwd)
        os.execvp(cmd[0], cmd)
    winch = {"now": True}
    signal.signal(signal.SIGWINCH, lambda *_: winch.update(now=True))

    def sync_size() -> None:
        try:
            size = fcntl.ioctl(0, termios.TIOCGWINSZ, b"\0" * 8)
        except OSError:
            # Started by another script, with no terminal: the size of a usual window, so that the
            # chat draws its screen.
            size = struct.pack("HHHH", 40, 120, 0, 0)
        with contextlib.suppress(OSError):
            fcntl.ioctl(master, termios.TIOCSWINSZ, size)

    saved = termios.tcgetattr(0) if os.isatty(0) else None
    if saved:
        tty.setraw(0)
    stdin_open = True
    pending_out = b""
    tail = b""
    later: list[tuple[float, bytes]] = []
    fired = [False] * len(auto)
    code = 0
    try:
        while True:
            if winch["now"]:
                winch["now"] = False
                sync_size()
            now = time.time()
            for item in [x for x in later if x[0] <= now]:
                later.remove(item)
                os.write(master, item[1])
            watch = [master, listener] + ([0] if stdin_open else [])
            readable, _, _ = select.select(watch, [], [], 0.25)
            if 0 in readable:
                data = os.read(0, 4096)
                if data:
                    os.write(master, data)
                else:
                    stdin_open = False
            if master in readable:
                try:
                    data = os.read(master, 65536)
                except OSError as e:
                    if e.errno != errno.EIO:
                        raise
                    data = b""
                if not data:
                    break
                shown, pending_out = strip_titles(pending_out, data)
                out.write(shown)
                out.flush()
                # A sequence can be cut between two reads, so the joined tail is stripped.
                tail = ANSI_SEQ.sub(b"", tail + data)[-6000:]
                text = tail.decode("utf-8", "replace").lower()
                for n, (pattern, answer) in enumerate(auto):
                    if not fired[n] and pattern.lower() in text:
                        fired[n] = True
                        later.append((time.time() + 1.0, answer.encode()))
            if listener in readable:
                conn, _ = listener.accept()
                with conn:
                    conn.settimeout(2)
                    try:
                        request = json.loads(conn.makefile("r").readline())
                    except (ValueError, OSError):
                        continue
                    if request.get("tail"):
                        conn.sendall(tail.decode("utf-8", "replace").encode())
                    elif "send" in request:
                        os.write(master, request["send"].encode())
                        if request.get("enter"):
                            later.append((time.time() + 0.8, b"\r"))
                        conn.sendall(b"ok")
    finally:
        if saved:
            termios.tcsetattr(0, termios.TCSADRAIN, saved)
        listener.close()
        with contextlib.suppress(FileNotFoundError):
            os.unlink(sock_path)
        with contextlib.suppress(ChildProcessError):
            _, status = os.waitpid(pid, 0)
            code = os.waitstatus_to_exitcode(status)
    return code


def ask_relay(sock_path: str, request: dict) -> str:
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(5)
        s.connect(sock_path)
        s.sendall(json.dumps(request).encode() + b"\n")
        s.shutdown(socket.SHUT_WR)
        chunks = []
        while chunk := s.recv(65536):
            chunks.append(chunk)
    return b"".join(chunks).decode("utf-8", "replace")


# --------------------------------------------------------------------------------------------
# The session
# --------------------------------------------------------------------------------------------


class Abort(Exception):
    def __init__(self, reason: str, detail: str = "") -> None:
        super().__init__(f"{reason}: {detail}")
        self.reason, self.detail = reason, detail


def claude_store_bytes() -> int:
    """The size of the Claude app's conversation store (an IndexedDB), 0 when there is none."""
    root = Path.home() / "Library/Application Support/Claude/IndexedDB/https_claude.ai_0.indexeddb.leveldb"
    try:
        return sum(f.stat().st_size for f in root.iterdir())
    except OSError:
        return 0


def agent_home() -> Path:
    return Path(os.environ.get(HOME_ENV, Path.home() / "agent" / "reference-session"))


def tilde(path: Path | str) -> str:
    """A path as the record keeps it: under `~`, so the record names no user."""
    p = str(path)
    home = str(Path.home())
    return "~" + p[len(home) :] if p.startswith(home) else p


def chat_command(chat: Chat, cwd: Path) -> list[str]:
    if chat.tool == "claude-code":
        return ["claude", "--model", "haiku", "--allowedTools", "Bash(python3:*)"]
    if chat.tool == "codex":
        return [
            "codex", "-a", "never", "-s", "read-only", "--no-alt-screen",
            "-c", 'model_reasoning_effort="low"',
            "-c", "check_for_update_on_startup=false",
            "-c", f'projects."{cwd}".trust_level="trusted"',
        ]  # fmt: skip
    raise ValueError(chat.tool)


class Session:
    def __init__(
        self,
        mac,
        clock: Clock,
        plan: list[Seg],
        run_id: str,
        seed: int,
        profile: str,
        home: Path,
        dry_run: bool = False,
        readings: bool = True,
    ) -> None:
        self.mac, self.clock, self.plan = mac, clock, plan
        self.run_id, self.seed, self.profile = run_id, seed, profile
        self.dry = dry_run
        self.readings_on = readings
        # Its own generator: the readings never change what the plan is for a seed.
        self.reading_rng = random.Random(seed ^ 0x5EED)
        self.reading_n = 0
        self.reading_problems: dict[str, int] = defaultdict(int)
        self.next_reading: float | None = None
        self.dir = home / "runs" / run_id
        self.work = home / "work"
        self.record = Record(self.dir / "record.jsonl", clock)
        self.sock_dir = Path(f"/tmp/refsess-{os.getpid()}")
        self.last_own_input = clock.now()
        self.foreign_at: float | None = None
        self.foreign_seen: list[float] = []
        self.used = defaultdict(int)  # prompts typed per chat
        self.busy_until: dict[str, float] = {}
        self.last_prompt: dict[str, float] = {}
        self.claude_app_started = False
        self.caffeinate: subprocess.Popen | None = None
        self.t_start = clock.now()
        self.shape = (1440, 932)

    # -- helpers

    def title(self, chat_id: str) -> str:
        return f"refsess:{chat_id}"

    def sock(self, chat_id: str) -> str:
        return str(self.sock_dir / f"{chat_id}.sock")

    def own_input(self) -> None:
        self.last_own_input = self.clock.now()

    def problem(self, step: str, what: str) -> None:
        self.record.write("problem", step=step, what=what)
        print(f"refsess: {step}: {what}", file=sys.stderr)

    # -- setup

    def preflight(self) -> None:
        self.mac.check_grants(self.readings_on)
        if self.mac.locked_or_off():
            raise Abort("locked", "the screen is locked or the display is off")
        if not self.dry:
            for tool in ("claude", "codex"):
                if not shutil.which(tool):
                    raise Abort("missing", f"`{tool}` is not on the PATH")
            for app in ("Claude", "Google Chrome"):
                if not Path(f"/Applications/{app}.app").exists():
                    raise Abort("missing", f"{app}.app is not installed")

    def open_chats(self) -> None:
        self.sock_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        width, height = self.mac.screen()
        self.shape = (width, height)
        for cid in TERMINAL_CHATS:
            chat = CHATS[cid]
            cwd = self.work / cid
            cwd.mkdir(parents=True, exist_ok=True)
            cmd = chat_command(chat, cwd)
            script = self.sock_dir / f"{cid}.command"
            args = [
                sys.executable, str(Path(__file__).resolve()), "relay",
                "--sock", self.sock(cid), "--title", self.title(cid), "--cwd", str(cwd),
                "--auto", "trust=\r", "--", *cmd,
            ]  # fmt: skip
            script.write_text("#!/bin/bash\nexec " + " ".join(shlex.quote(a) for a in args) + "\n")
            script.chmod(0o700)
            self.mac.open_terminal_script(script)
            self.wait_for(lambda cid=cid: self.has_window(cid), 30, f"the window of {cid}")
            self.mac.place_terminal(self.title(cid), 0, 38, width, height - 60)
            self.record.write(
                "chat_open", chat=cid, tool=chat.tool, topic=chat.topic, cwd=tilde(cwd)
            )
        chrome_page = self.dir / "page.html"
        chrome_page.write_text(CHROME_PAGE, encoding="utf-8")
        self.mac.start_chrome(
            self.dir / "chrome-profile", chrome_page.as_uri(), (0, 38, width, height - 60)
        )
        self.record.write("chat_open", chat="chrome", tool="chrome", topic="a page", cwd="")
        self.record.write("chat_open", chat="ca-1", tool="claude-app", topic=CHATS["ca-1"].topic)

    def has_window(self, cid: str) -> bool:
        try:
            self.mac.raise_terminal(self.title(cid))
            return True
        except RuntimeError:
            return False

    def wait_for(self, ready: Callable[[], bool], seconds: float, what: str) -> None:
        end = self.clock.now() + seconds
        while self.clock.now() < end:
            if ready():
                return
            self.clock.sleep(1)
        raise Abort("setup", f"{what} did not come up in {seconds:.0f} s")

    # -- the segments

    def bring_front(self, seg: Seg) -> Front | None:
        """Raises what the segment shows and checks, from what the system says, that it is in
        front. None when it could not be done."""
        want_bundle = {
            "Terminal": TERMINAL_BUNDLE,
            "Claude": CLAUDE_APP_BUNDLE,
            "Chrome": CHROME_BUNDLE,
        }
        target = seg.target
        app = CHATS[target].app if target in CHATS else APPS[target]
        for _ in range(3):
            try:
                if target in TERMINAL_CHATS:
                    self.mac.raise_terminal(self.title(target))
                elif target == "ca-1":
                    self.mac.open_claude_app()
                else:
                    self.mac.raise_pid(self.mac.chrome_pid)
            except RuntimeError as e:
                self.problem("raise", f"{target}: {e}")
            for _ in range(6):
                self.clock.sleep(0.5)
                front = self.mac.front()
                if not front or front.bundle != want_bundle[app]:
                    continue
                if app == "Chrome" and front.pid != self.mac.chrome_pid:
                    continue  # another Chrome, the person's own
                if app == "Terminal" and not self.terminal_window_is(target):
                    continue
                return front
        return None

    # -- the readings: kept in the run's folder, never in the record

    def reading_due(self) -> bool:
        if not self.readings_on:
            return False
        if self.next_reading is None:
            self.schedule_reading()
            return False
        return self.clock.now() >= self.next_reading

    def schedule_reading(self) -> None:
        gap = self.reading_rng.expovariate(1.0 / READING_MEAN_S)
        self.next_reading = self.clock.now() + min(READING_MAX_GAP_S, max(READING_MIN_GAP_S, gap))

    def reading_failed(self, kind: str, n: int, error: Exception) -> None:
        """A failed reading is counted in the record; the first few are also named."""
        self.reading_problems[kind] += 1
        if self.reading_problems[kind] <= 3:
            self.problem("reading", f"{n}: the {kind} failed: {error}")

    def take_reading(self, front: Front) -> None:
        """A screenshot, the text of the front window and the front app with its window title, kept
        in `readings/` of the run's folder. The record gets only the sizes and the times."""
        self.schedule_reading()
        self.reading_n += 1
        n = self.reading_n
        folder = self.dir / "readings"
        folder.mkdir(mode=0o700, parents=True, exist_ok=True)
        shot = folder / f"{n:04d}.png"
        fields: dict = {"n": n, "app": front.bundle, "shot_bytes": 0, "text_chars": 0, "nodes": 0}
        data: dict = {
            "n": n, "app": front.name, "bundle": front.bundle, "pid": front.pid,
            "t_shot": None, "t_text": None, "title": "", "text": "", "shot": shot.name,
        }  # fmt: skip
        data["t_shot"] = self.clock.now()
        began = time.perf_counter()
        try:
            fields["shot_bytes"] = self.mac.screenshot(shot)
        except (RuntimeError, OSError, subprocess.SubprocessError) as e:
            self.reading_failed("screenshot", n, e)
        fields["shot_ms"] = round((time.perf_counter() - began) * 1000)
        data["t_text"] = self.clock.now()
        began = time.perf_counter()
        try:
            title, text, nodes = self.mac.window_text(front.pid, front.bundle != TERMINAL_BUNDLE)
            data["title"], data["text"] = title, text
            fields["text_chars"], fields["nodes"] = len(text), nodes
        except (RuntimeError, OSError, subprocess.SubprocessError) as e:
            self.reading_failed("window text", n, e)
        fields["text_ms"] = round((time.perf_counter() - began) * 1000)
        path = folder / f"{n:04d}.json"
        path.write_text(json.dumps(data, ensure_ascii=False, indent=1), encoding="utf-8")
        path.chmod(0o600)
        self.record.write("reading", **fields)

    def terminal_window_is(self, cid: str) -> bool:
        try:
            return self.title(cid) in self.mac.front_terminal_window()
        except RuntimeError:
            return False

    def send_prompt(self, seg: Seg, key: str) -> None:
        cid = seg.target
        chat = CHATS[cid]
        now = self.clock.now()
        if self.busy_until.get(cid, 0) > now:
            self.record.write("prompt_skipped", chat=cid, why="its agent is still working")
            return
        if now - self.last_prompt.get(cid, -1e9) < 45:
            self.record.write("prompt_skipped", chat=cid, why="the last prompt is too recent")
            return
        if key.startswith("long"):
            wait = int(key[4:] or LONG_WAIT_S)
            text, label = LONG_PROMPT.format(n=wait), key
            self.busy_until[cid] = now + 2 * wait + 20
        else:
            n = self.used[cid]
            text, label = chat.prompts[n % len(chat.prompts)], str(n)
            self.used[cid] += 1
        extra = {}
        try:
            if chat.tool == "claude-app":
                before = claude_store_bytes()
                self.type_into_claude_app(text)
                self.clock.sleep(3.0)
                # The one sign from outside that the app took the prompt: its store grew.
                extra["store_delta"] = claude_store_bytes() - before
            elif not self.dry:
                # Through the window's own socket: no key is pressed, so no input is made.
                ask_relay(self.sock(cid), {"send": text, "enter": True})
        except (RuntimeError, OSError, subprocess.SubprocessError) as e:
            self.problem("prompt", f"{cid}: {e}")
            return
        self.last_prompt[cid] = self.clock.now()
        self.record.write("prompt", chat=cid, n=label, chars=len(text), **extra)

    def type_into_claude_app(self, text: str) -> None:
        front = self.mac.front()
        if not front or front.bundle != CLAUDE_APP_BUNDLE:
            raise RuntimeError("the Claude app is not in front, nothing is typed")
        if not self.claude_app_started:
            self.mac.claude_new_session()
            self.claude_app_started = True
            self.clock.sleep(2.0)
            front = self.mac.front()
            if not front or front.bundle != CLAUDE_APP_BUNDLE:
                raise RuntimeError("the Claude app left the front, nothing is typed")
        self.mac.type_text(text)
        self.own_input()
        self.clock.sleep(0.5)
        front = self.mac.front()
        if not front or front.bundle != CLAUDE_APP_BUNDLE:
            raise RuntimeError("the Claude app left the front before Return")
        self.mac.key_return()
        self.own_input()

    def foreign_input(self) -> bool:
        """True when input that the script did not make has just been seen. The idle time is
        the time since the last input of any kind; the script knows when it made its own."""
        now = self.clock.now()
        idle = self.mac.idle_s()
        if idle + HUMAN_SLACK_S >= now - self.last_own_input:
            return False
        at = now - idle
        if self.foreign_at is not None and abs(at - self.foreign_at) <= 1.5:
            return False  # the same one, seen again
        self.foreign_at = at
        self.foreign_seen = [t for t in self.foreign_seen if now - t <= FOREIGN_WINDOW_S] + [now]
        self.record.write("foreign_input", idle_s=round(idle, 1))
        return True

    def begin_stretch(self, seg: Seg, front: Front) -> None:
        # A moment that came while the window was being raised has passed: the sampler takes what
        # is in front at its moments and does not move them, so none is held over to the start of
        # the stretch, where it would count a little more for every window the script raises.
        if self.next_reading is not None and self.next_reading < self.clock.now():
            self.schedule_reading()
        # The sampler still sees a person until the last input is older than the idle limit.
        head = max(0.0, IDLE_LIMIT_S - self.mac.idle_s()) if seg.person == "away" else 0.0
        self.record.write(
            "seg_start", i=seg.i, scene=seg.scene, kind=seg.kind, target=seg.target,
            person=seg.person, planned_s=seg.seconds, app=front.name, pid=front.pid,
            present_s=round(head, 1),
        )  # fmt: skip

    def run_segment(self, seg: Seg) -> None:
        front = self.bring_front(seg)
        if front is None:
            raise Abort("front", f"{seg.target} could not be brought to the front")
        end = self.clock.now() + seg.seconds
        t0 = self.clock.now()
        self.begin_stretch(seg, front)
        due = sorted(seg.prompts)
        nudges = lost = retries = 0
        if seg.person == "present":
            self.mac.nudge()
            self.own_input()
            nudges += 1
        while self.clock.now() < end:
            self.clock.sleep(min(TICK_S, max(0.0, end - self.clock.now())))
            if self.foreign_input():
                # One blip is no one at the keyboard; a person who uses the computer makes input
                # again and again, and then the attempt is over.
                if len(self.foreign_seen) >= 2:
                    raise Abort("person", "input that the script did not make, again and again")
                if seg.person != "present":
                    # The idle time started over: the stretch is cut, and goes on from here.
                    self.record.write("seg_end", i=seg.i, nudges=nudges, cut="foreign",
                                      idle_s=round(self.mac.idle_s(), 1))  # fmt: skip
                    self.begin_stretch(seg, front)
            now = self.clock.now()
            if seg.person == "present":
                if due and now - t0 >= due[0][0]:
                    self.send_prompt(seg, due.pop(0)[1])
                if now - self.last_own_input >= NUDGE_EVERY_S:
                    self.mac.nudge()
                    self.own_input()
                    nudges += 1
            current = self.mac.front()
            if current and current.bundle == front.bundle and current.pid == front.pid:
                lost = 0
                if self.reading_due():
                    self.take_reading(current)
                continue
            lost += 1
            if lost >= FOCUS_LOST_TICKS:
                self.record.write("front_lost", i=seg.i, now=current.name if current else "")
                retries += 1
                if retries > FOCUS_RETRIES or self.bring_front(seg) is None:
                    raise Abort("focus", f"something else holds the front during {seg.target}")
                lost = 0
        self.record.write("seg_end", i=seg.i, nudges=nudges, idle_s=round(self.mac.idle_s(), 1))

    # -- the end

    def find_logs(self) -> None:
        """Records where the logs of the chats are, and copies them under the run's folder."""
        out = self.dir / "logs"
        t0 = self.t_start - 5
        found: dict[str, list[str]] = defaultdict(list)
        claude_root = Path.home() / ".claude" / "projects"
        for cid in ("cc-1", "cc-2"):
            slug = re.sub(r"[^A-Za-z0-9]", "-", str(self.work / cid))
            for f in sorted((claude_root / slug).glob("*.jsonl")) if (claude_root / slug).is_dir() else []:
                if f.stat().st_mtime >= t0:
                    found[cid].append(str(f))
        codex_root = Path.home() / ".codex" / "sessions"
        want = str(self.work / "cx-1")
        for f in sorted(codex_root.rglob("rollout-*.jsonl")) if codex_root.is_dir() else []:
            if f.stat().st_mtime < t0:
                continue
            with contextlib.suppress(OSError, ValueError, KeyError):
                with f.open(encoding="utf-8") as fh:
                    meta = json.loads(fh.readline())
                if meta.get("payload", {}).get("cwd") == want:
                    found["cx-1"].append(str(f))
        for cid, files in found.items():
            for f in files:
                dest = out / cid
                dest.mkdir(parents=True, exist_ok=True)
                shutil.copy2(f, dest / Path(f).name)
                self.record.write(
                    "chat_log", chat=cid, file=tilde(f), bytes=Path(f).stat().st_size,
                    copy=tilde(dest / Path(f).name),
                )  # fmt: skip
        cache = Path.home() / "Library" / "Application Support" / "Claude" / "IndexedDB"
        self.record.write(
            "chat_log", chat="ca-1", file=tilde(cache),
            note="the conversation sits in the IndexedDB of the app; the prompts typed are above",
        )  # fmt: skip

    def tidy(self) -> None:
        """Ends the chats, closes the windows the script opened, stops Chrome and caffeinate."""
        if not self.dry:
            for _ in range(2):  # a chat asks for a second Ctrl-C before it leaves
                for cid in TERMINAL_CHATS:
                    with contextlib.suppress(Exception):
                        ask_relay(self.sock(cid), {"send": "\x03", "enter": False})
                self.clock.sleep(1.0)
            self.clock.sleep(2.0)
            subprocess.run(["pkill", "-f", str(self.sock_dir)], check=False)
            self.clock.sleep(1.0)
        for cid in TERMINAL_CHATS:
            with contextlib.suppress(Exception):
                self.mac.close_terminal(self.title(cid))
        with contextlib.suppress(Exception):
            self.mac.stop_chrome()
        if self.caffeinate:
            self.caffeinate.terminate()
        shutil.rmtree(self.sock_dir, ignore_errors=True)

    def run(self) -> str:
        reason = "done"
        try:
            self.preflight()
            if not self.dry:
                self.caffeinate = subprocess.Popen(["caffeinate", "-d", "-i"])
            self.record.write(
                "session", run=self.run_id, seed=self.seed, profile=self.profile,
                planned_s=sum(s.seconds for s in self.plan), idle_limit_s=IDLE_LIMIT_S,
                nudge_every_s=NUDGE_EVERY_S, readings=self.readings_on,
                reading_mean_s=READING_MEAN_S, host=host_facts(),
            )  # fmt: skip
            self.open_chats()
            self.t_start = self.clock.now()
            for seg in self.plan:
                self.run_segment(seg)
        except Abort as a:
            reason = f"abort-{a.reason}"
            self.record.write("problem", step=a.reason, what=a.detail)
        except NeedsGrant as g:
            reason = "abort-grant"
            self.record.write("problem", step="grant", what=str(g))
        except KeyboardInterrupt:
            reason = "abort-interrupted"
        finally:
            with contextlib.suppress(Exception):
                self.find_logs()
            self.tidy()
            self.record.write(
                "end", reason=reason, elapsed_s=round(self.clock.now() - self.t_start, 1)
            )
            self.record.close()
        return reason


def host_facts() -> dict:
    def first_line(cmd: list[str]) -> str:
        try:
            return _run(cmd, 10).splitlines()[0].strip()
        except (RuntimeError, OSError, IndexError, subprocess.SubprocessError):
            return "?"

    return {
        "macos": first_line(["sw_vers", "-productVersion"]),
        "claude": first_line(["claude", "--version"]),
        "codex": first_line(["codex", "--version"]),
        "python": sys.version.split()[0],
    }


CHROME_PAGE = """<!doctype html>
<meta charset="utf-8">
<title>Reading list</title>
<body style="font: 18px/1.5 system-ui; max-width: 40em; margin: 3em auto">
<h1>Reading list</h1>
<p>A page that is no chat: a few headings and some text, for the time the person spends in the
browser between two chats.</p>
<h2>Harbours</h2>
<p>A harbour is a place where ships shelter, load and unload.</p>
<h2>Bread</h2>
<p>Bread is flour, water, salt and time.</p>
<h2>Gardens</h2>
<p>A garden is a plan for the next season.</p>
</body>
"""


# --------------------------------------------------------------------------------------------
# Command line
# --------------------------------------------------------------------------------------------


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    for name in ("plan", "run"):
        s = sub.add_parser(name)
        s.add_argument("--seed", type=int, default=7)
        s.add_argument("--minutes", type=int, default=130)
        s.add_argument("--profile", choices=["full", "smoke"], default="full")
        if name == "run":
            s.add_argument("--dry-run", action="store_true")
            s.add_argument("--home", type=Path, default=None, help=f"default: ${HOME_ENV}")
            s.add_argument(
                "--no-readings", action="store_true",
                help="keep no screenshots and window texts",
            )  # fmt: skip
            s.add_argument(
                "--quiet-s", type=int, default=0,
                help="start only when the Mac has had no input for this many seconds",
            )  # fmt: skip
            s.add_argument(
                "--attempts", type=int, default=1,
                help="when a person's input ends an attempt, drop everything it kept and wait "
                "for the next quiet time; this many attempts at most",
            )  # fmt: skip
            s.add_argument(
                "--wait-hours", type=float, default=12.0,
                help="give up waiting for a quiet Mac after this long",
            )  # fmt: skip
    r = sub.add_parser("report")
    r.add_argument("record", type=Path)
    r.add_argument("-o", "--output", type=Path)
    rel = sub.add_parser("relay", help="used by the script itself, inside a window")
    rel.add_argument("--sock", required=True)
    rel.add_argument("--title", required=True)
    rel.add_argument("--cwd", required=True)
    rel.add_argument("--auto", action="append", default=[], help="TEXT=ANSWER")
    rel.add_argument("chat_cmd", nargs=argparse.REMAINDER)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if args.command == "plan":
        print(describe_plan(make_plan(args.seed, args.minutes, args.profile)))
        return 0
    if args.command == "report":
        text = render_report(read_record(args.record))
        if args.output:
            args.output.write_text(text, encoding="utf-8")
        else:
            sys.stdout.write(text)
        return 0
    if args.command == "relay":
        cmd = args.chat_cmd[1:] if args.chat_cmd[:1] == ["--"] else args.chat_cmd
        auto = [tuple(a.split("=", 1)) for a in args.auto]
        return relay(args.sock, args.title, args.cwd, cmd, [(k, v.encode().decode("unicode_escape")) for k, v in auto])
    plan = make_plan(args.seed, args.minutes, args.profile)
    home = args.home or agent_home()
    if args.dry_run:
        clock: Clock = FakeClock()
        mac = FakeMac(clock)
    else:
        clock = Clock()
        mac = Mac()
    for attempt in range(1, max(1, args.attempts) + 1):
        if args.quiet_s and not wait_quiet(mac, clock, args.quiet_s, args.wait_hours * 3600):
            print("refsess: the Mac did not stay quiet in time, nothing was started", file=sys.stderr)
            return 2
        stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
        run_id = f"{args.profile}-s{args.seed}-{stamp}"
        session = Session(
            mac, clock, plan, run_id, args.seed, args.profile, home, args.dry_run,
            readings=not args.no_readings,
        )  # fmt: skip
        reason = session.run()
        if reason == "abort-person" and attempt < args.attempts:
            # A person came to the Mac: nothing of this attempt is kept, and the next one starts
            # at the next quiet time.
            shutil.rmtree(session.dir, ignore_errors=True)
            print(
                f"refsess: attempt {attempt} dropped: a person used the Mac; its folder is deleted",
                file=sys.stderr,
            )
            continue
        report = session.dir / "report.md"
        report.write_text(render_report(read_record(session.record.path)), encoding="utf-8")
        print(f"{reason}: {session.record.path}\n{report}")
        return 0 if reason == "done" else 1
    return 1


def wait_quiet(mac, clock: Clock, quiet_s: float, give_up_s: float) -> bool:
    """Waits until the Mac has had no input for `quiet_s` seconds. False when `give_up_s`
    passed first."""
    began = clock.now()
    while mac.idle_s() < quiet_s:
        if clock.now() - began > give_up_s:
            return False
        # The idle time is measured from the last input, so it can only fall from here when
        # someone uses the Mac; the wait ends no sooner than `quiet_s` after that input.
        clock.sleep(min(30.0, max(1.0, quiet_s - mac.idle_s())))
    return True


if __name__ == "__main__":
    sys.exit(main())
