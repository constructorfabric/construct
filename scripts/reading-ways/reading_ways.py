#!/usr/bin/env python3
"""Six ways of telling how long a person was in each AI chat, measured against a reference run.

The reference run (`scripts/reference-session`) plays a person at a Mac for hours and records
what was in front and when: that record is the true time per chat. The run also keeps the logs
of its chats and, at random moments, a screenshot, the text of the front window and the front
application with its window title (the "readings"). This script reads those and computes, for
every way, how long it says the person was in each chat:

  a  the logs alone, as `agent/src/activity/rules.rs` counts today
  b  focus plus the person's own events: a moment goes to a chat only while that tool's window
     is in front, and is shared among the tool's chats that have a prompt of the person or a
     final answer of the agent near it
  c  the text of the front window, read through Accessibility, matched with the stored chats
  d  the screenshot, read by Apple Vision, matched with the stored chats
  e  the Vision text sent to a model, the way chats are sent
  f  the screenshot sent to a vision model as an image

Only the standard library is used. What a reading shows is never written to a report: the
tables hold counts, times and money. See README.md.
"""

from __future__ import annotations

import argparse
import base64
import dataclasses
import datetime
import json
import math
import os
import random
import re
import resource
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from collections import defaultdict
from pathlib import Path
from typing import Iterable

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "reference-session"))
import reference_session as rs  # type: ignore[import-not-found]  # noqa: E402

# --------------------------------------------------------------------------------------------
# What the ways have in common
# --------------------------------------------------------------------------------------------

# The longest pause (silent minutes) that still joins two active minutes of a session into one
# block: `MAX_PAUSE` of `agent/src/activity/rules.rs`.
MAX_PAUSE = 5
# Way b: a session is active at a moment when a prompt of the person or a final answer of the
# agent lies within this many seconds of it (a window of five minutes around the moment).
ACTIVE_WINDOW_S = 300.0
# Ways c and d: the words of a screen are matched with the stored chats in runs of this many
# words, and a chat is named only when at least this many runs of the screen are in it and no
# other chat has as many.
SHINGLE_WORDS = 3
MIN_HITS = 3
# The log of a chat is written a little after the screen shows what it holds.
LOG_LAG_S = 120.0
# What a model is shown of each chat and of the screen.
SNIPPETS = 3
SNIPPET_CHARS = 160
SCREEN_CHARS = 8000
IMAGE_SIDE = 1568


def reading_mean_gap() -> float:
    """The mean of the gaps between the reading moments of the reference script: exponential
    around `READING_MEAN_S`, cut at the minimum and the maximum gap."""
    a, b, mu = rs.READING_MIN_GAP_S, rs.READING_MAX_GAP_S, rs.READING_MEAN_S
    return a + mu * (math.exp(-a / mu) - math.exp(-b / mu))


def iso_to_epoch(text: str) -> float:
    return datetime.datetime.fromisoformat(text.replace("Z", "+00:00")).timestamp()


def cpu_seconds() -> float:
    """The processor time this process and its finished children have used."""
    own = resource.getrusage(resource.RUSAGE_SELF)
    kids = resource.getrusage(resource.RUSAGE_CHILDREN)
    return own.ru_utime + own.ru_stime + kids.ru_utime + kids.ru_stime


# --------------------------------------------------------------------------------------------
# The chat logs
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass
class Log:
    """What one chat's log holds, as times (seconds since 1970) and the text that was said."""

    chat: str
    tool: str
    marks: list[float] = dataclasses.field(default_factory=list)  # every line with a time
    prompts: list[float] = dataclasses.field(default_factory=list)  # typed by the person
    ends: list[float] = dataclasses.field(default_factory=list)  # the agent's final answers
    texts: list[tuple[float, str]] = dataclasses.field(default_factory=list)


def _blocks_text(content) -> str:
    if isinstance(content, str):
        return content
    parts = []
    for b in content or []:
        if isinstance(b, dict):
            if b.get("type") in ("text", "input_text", "output_text"):
                parts.append(str(b.get("text", "")))
            elif b.get("type") == "tool_result":
                parts.append(_blocks_text(b.get("content")))
            elif b.get("type") == "tool_use":
                parts.append(json.dumps(b.get("input", {}), ensure_ascii=False))
    return " ".join(parts)


def read_claude_code(path: Path, chat: str) -> Log:
    """A Claude Code log: a line is a mark when it is a `user` or `assistant` line with a time
    (a tool result is a `user` line). A typed prompt is a `user` line that holds no tool result;
    the agent's turn ends with an `assistant` line whose `stop_reason` is `end_turn`."""
    log = Log(chat, "claude-code")
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            r = json.loads(line)
        except ValueError:
            continue
        if r.get("type") not in ("user", "assistant") or "timestamp" not in r:
            continue
        t = iso_to_epoch(r["timestamp"])
        log.marks.append(t)
        message = r.get("message") or {}
        content = message.get("content")
        text = _blocks_text(content)
        if text.strip():
            log.texts.append((t, text))
        if r["type"] == "user":
            tool_result = isinstance(content, list) and any(
                isinstance(b, dict) and b.get("type") == "tool_result" for b in content
            )
            if not tool_result and not r.get("isMeta"):
                log.prompts.append(t)
        elif message.get("stop_reason") == "end_turn":
            log.ends.append(t)
    return log


def read_codex(path: Path, chat: str) -> Log:
    """A Codex rollout: a line is a mark when it is a `response_item` or an `event_msg` with a
    time. A typed prompt is a user `message` that is not an injected context (`<...>`); the
    turn ends with the `event_msg` `task_complete`."""
    log = Log(chat, "codex")
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            r = json.loads(line)
        except ValueError:
            continue
        if "timestamp" not in r:
            continue
        kind, p = r.get("type"), r.get("payload") or {}
        if kind not in ("response_item", "event_msg"):
            continue
        t = iso_to_epoch(r["timestamp"])
        log.marks.append(t)
        if kind == "response_item" and p.get("type") == "message":
            text = _blocks_text(p.get("content"))
            injected = bool(re.match(r"\s*<[a-z_]+>", text))
            if p.get("role") == "user" and not injected:
                log.prompts.append(t)
            if text.strip() and not injected and p.get("role") in ("user", "assistant"):
                log.texts.append((t, text))
        elif kind == "event_msg" and p.get("type") == "task_complete":
            log.ends.append(t)
    return log


def read_dump(path: Path, chat: str, tool: str) -> Log:
    """A chat kept as lines of `{"t": <iso time>, "role": "human"|"assistant", "text": ...}`: the
    Claude app's chat, read out of its cache. The person's messages are prompts; an assistant
    message is a final answer."""
    log = Log(chat, tool)
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        t = iso_to_epoch(r["t"])
        log.marks.append(t)
        (log.prompts if r["role"] == "human" else log.ends).append(t)
        if r.get("text"):
            log.texts.append((t, r["text"]))
    return log


def read_logs(run: Path) -> dict[str, Log]:
    logs: dict[str, Log] = {}
    for folder in sorted((run / "logs").glob("*")):
        chat = folder.name
        if chat not in rs.CHATS:
            continue
        tool = rs.CHATS[chat].tool
        merged = Log(chat, tool)
        for f in sorted(folder.glob("*.jsonl")):
            part = {"claude-code": read_claude_code, "codex": read_codex}.get(tool)
            one = part(f, chat) if part else read_dump(f, chat, tool)
            for field in ("marks", "prompts", "ends", "texts"):
                getattr(merged, field).extend(getattr(one, field))
        merged.texts.sort()
        logs[chat] = merged
    return logs


# --------------------------------------------------------------------------------------------
# The reference and the readings
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass
class Reading:
    n: int
    t: float
    app: str
    bundle: str
    title: str
    text: str
    png: Path
    truth: str | None  # the chat in front when it was taken; None for anything else
    ocr: str = ""


@dataclasses.dataclass
class Reference:
    """The true time per chat and the readings taken while a person was there."""

    start: float
    end: float
    chat_s: dict[str, float]
    present_s: float
    readings: list[Reading]


def load_reference(run: Path) -> Reference:
    events = rs.read_record(run / "record.jsonl")
    stretches = rs.stretches(events)
    present = [s for s in stretches if s.person == "present"]
    chat_s: dict[str, float] = defaultdict(float)
    for s in present:
        if s.target in rs.CHATS:
            chat_s[s.target] += s.seconds
    readings = []
    for path in sorted((run / "readings").glob("*.json")):
        data = json.loads(path.read_text(encoding="utf-8"))
        t = data.get("t_shot")
        if t is None:
            continue
        # The app takes a screenshot only while a person is there: the stretches the sampler
        # counts as present. Readings taken in the rest of the segments are left out.
        inside = [s for s in present if s.t0 <= t < s.t1]
        if not inside:
            continue
        target = inside[0].target
        readings.append(
            Reading(
                n=data["n"], t=t, app=data.get("app", ""), bundle=data.get("bundle", ""),
                title=data.get("title", ""), text=data.get("text", ""),
                png=run / "readings" / data.get("shot", f"{data['n']:04d}.png"),
                truth=target if target in rs.CHATS else None,
            )  # fmt: skip
        )
    start = min(e["t"] for e in events)
    end = max(e["t"] for e in events)
    return Reference(start, end, dict(chat_s), sum(s.seconds for s in present), readings)


# --------------------------------------------------------------------------------------------
# Way a: the logs alone
# --------------------------------------------------------------------------------------------


def blocks(minutes: Iterable[int]) -> list[tuple[int, int]]:
    """The blocks of one session, as `(first, last)` minutes, both counted: a pause of up to
    `MAX_PAUSE` silent minutes joins two active minutes."""
    out: list[tuple[int, int]] = []
    for minute in sorted(set(minutes)):
        if out and minute - out[-1][1] - 1 <= MAX_PAUSE:
            out[-1] = (out[-1][0], minute)
        else:
            out.append((minute, minute))
    return out


def way_a(logs: dict[str, Log], start: float, end: float) -> dict[str, float]:
    """The time of each chat as the agent counts it from logs: a minute is active when the chat
    has a line in it; a block runs from its first to its last active minute; a minute is shared
    equally among the chats active in it. Only the minutes of the run count."""
    timeline: dict[int, list[str]] = defaultdict(list)
    for chat, log in logs.items():
        for first, last in blocks(int(t // 60) for t in log.marks):
            for minute in range(first, last + 1):
                timeline[minute].append(chat)
    lo, hi = int(start // 60), int(end // 60)
    seconds: dict[str, float] = defaultdict(float)
    for minute, active in timeline.items():
        if lo <= minute <= hi:
            for chat in active:
                seconds[chat] += 60.0 / len(active)
    return dict(seconds)


# --------------------------------------------------------------------------------------------
# Way b: focus plus the person's own events
# --------------------------------------------------------------------------------------------


def tool_in_front(reading: Reading) -> str | None:
    """The tool whose window is in front, from the application and the window title."""
    if reading.bundle == rs.CLAUDE_APP_BUNDLE:
        return "claude-app"
    if reading.bundle == rs.TERMINAL_BUNDLE:
        found = re.search(r"refsess:([a-z0-9-]+)", reading.title)
        if found and found.group(1) in rs.CHATS:
            return rs.CHATS[found.group(1)].tool
    return None


def active_sessions(logs: dict[str, Log], tool: str, t: float) -> list[str]:
    half = ACTIVE_WINDOW_S / 2
    return [
        chat
        for chat, log in sorted(logs.items())
        if log.tool == tool and any(abs(e - t) <= half for e in log.prompts + log.ends)
    ]


def label_b(reading: Reading, logs: dict[str, Log]) -> dict[str, float]:
    """The share of one reading that each chat gets: the tool in front, shared evenly among its
    active sessions. Empty when nothing is in front that is a tool, or no session is active."""
    tool = tool_in_front(reading)
    if tool is None:
        return {}
    chats = active_sessions(logs, tool, reading.t)
    return {c: 1.0 / len(chats) for c in chats}


# --------------------------------------------------------------------------------------------
# Ways c and d: a screen text matched with the stored chats
# --------------------------------------------------------------------------------------------

_WORD = re.compile(r"[a-z0-9]{3,}")
_MASK = re.compile(r"refsess:\S+|/work/(?:cc|cx|ca)-\d+")


def shingles(text: str, n: int = SHINGLE_WORDS) -> set[str]:
    words = _WORD.findall(_MASK.sub(" ", text.lower()))
    return {" ".join(words[i : i + n]) for i in range(len(words) - n + 1)}


def chat_shingles(log: Log, t: float) -> set[str]:
    out: set[str] = set()
    for when, text in log.texts:
        if when <= t + LOG_LAG_S:
            out |= shingles(text)
    return out


def match_text(text: str, logs: dict[str, Log], t: float) -> str | None:
    """The chat whose stored text has the most runs of words in common with the screen; None when
    no chat has `MIN_HITS` of them or two chats tie."""
    screen = shingles(text)
    hits = sorted(((len(screen & chat_shingles(log, t)), chat) for chat, log in logs.items()), reverse=True)
    if not hits or hits[0][0] < MIN_HITS:
        return None
    if len(hits) > 1 and hits[1][0] == hits[0][0]:
        return None
    return hits[0][1]


# --------------------------------------------------------------------------------------------
# Ways e and f: a model is shown the screen and the chats
# --------------------------------------------------------------------------------------------

TOOL_NAMES = {"claude-code": "Claude Code", "codex": "Codex", "claude-app": "Claude app"}

PROMPT = (
    "You are given what is on a person's screen, and the person's AI chats with their latest "
    "messages. Say which chat is in front on the screen. Answer none when the screen shows "
    "something else (another application, a website, a lock screen) or no chat of the list.\n"
    'Answer with one JSON object and nothing else: {"chat": "<letter or none>"}\n\n'
    "Chats:\n{chats}\n"
)


def chat_labels(logs: dict[str, Log]) -> dict[str, str]:
    """A letter for each chat, so that the model is not told the ids the script gave them."""
    return {chat: "ABCDEFGH"[i] for i, chat in enumerate(sorted(logs))}


def describe_chats(logs: dict[str, Log], t: float) -> str:
    lines = []
    for chat, letter in chat_labels(logs).items():
        log = logs[chat]
        said = [x for when, x in log.texts if when <= t + LOG_LAG_S][-SNIPPETS:]
        shown = " | ".join(re.sub(r"\s+", " ", s)[:SNIPPET_CHARS] for s in said) or "(nothing yet)"
        lines.append(f"{letter} ({TOOL_NAMES.get(log.tool, log.tool)}): {shown}")
    return "\n".join(lines)


def build_prompt(logs: dict[str, Log], t: float, screen_text: str | None) -> str:
    prompt = PROMPT.replace("{chats}", describe_chats(logs, t))
    if screen_text is not None:
        prompt += "\nScreen text, read from a screenshot:\n" + screen_text[:SCREEN_CHARS] + "\n"
    return prompt


def parse_answer(text: str, logs: dict[str, Log]) -> str | None:
    """The chat a model named: the letter in the JSON of its answer; None for `none` and for
    anything that is not a letter of the list."""
    found = re.search(r"\{[^{}]*\}", text or "")
    if not found:
        return None
    try:
        letter = str(json.loads(found.group(0)).get("chat", "")).strip().upper()
    except ValueError:
        return None
    by_letter = {v: k for k, v in chat_labels(logs).items()}
    return by_letter.get(letter)


@dataclasses.dataclass
class Answer:
    """What one model call gave: the text, what it cost and how long it took."""

    text: str = ""
    usd: float = 0.0
    tokens_in: int = 0
    tokens_out: int = 0
    wall_ms: int = 0
    cpu_ms: int = 0
    error: str = ""


@dataclasses.dataclass
class Ran:
    """What a child process did: its output, its exit code, and the time it took."""

    stdout: bytes
    code: int
    wall_s: float
    cpu_s: float  # the processor time of the child alone, from the kernel's count for it


def run_measured(cmd: list[str], stdin: bytes = b"", timeout: float = 180.0) -> Ran:
    """Run a command and count the processor time of that child alone, so that the count is true
    when several run at once. A child that outlives `timeout` is killed."""
    with tempfile.TemporaryFile() as fin, tempfile.TemporaryFile() as fout:
        fin.write(stdin)
        fin.seek(0)
        start = time.perf_counter()
        proc = subprocess.Popen(cmd, stdin=fin, stdout=fout, stderr=subprocess.DEVNULL)
        timer = threading.Timer(timeout, proc.kill)
        timer.start()
        try:
            _, status, usage = os.wait4(proc.pid, 0)
        finally:
            timer.cancel()
        fout.seek(0)
        return Ran(
            fout.read(), os.waitstatus_to_exitcode(status), time.perf_counter() - start,
            usage.ru_utime + usage.ru_stime,
        )  # fmt: skip


def shrink_image(png: Path, folder: Path) -> tuple[Path, float]:
    """A JPEG of the screenshot, no side longer than `IMAGE_SIDE`, for a model: made with `sips`,
    the tool the Mac has. Returns the file and the processor time it took."""
    out = folder / (png.stem + ".jpg")
    ran = run_measured(
        ["sips", "-Z", str(IMAGE_SIDE), "-s", "format", "jpeg", "-s", "formatOptions", "70", str(png), "--out", str(out)]
    )  # fmt: skip
    if ran.code != 0 or not out.exists():
        raise RuntimeError("sips could not shrink the screenshot")
    return out, ran.cpu_s


def ask_claude(prompt: str, image: Path | None, model: str = "haiku") -> Answer:
    """One call of `claude -p`, with the system prompt and the tools taken away so that the cost
    is that of the question. An image goes in the message, as base64."""
    content: list[dict] = []
    if image is not None:
        data = base64.b64encode(image.read_bytes()).decode()
        media = "image/jpeg" if image.suffix == ".jpg" else "image/png"
        content.append({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}})
    content.append({"type": "text", "text": prompt})
    message = {"type": "user", "message": {"role": "user", "content": content}}
    cmd = [
        "claude", "-p", "--model", model, "--input-format", "stream-json", "--output-format", "stream-json",
        "--verbose", "--system-prompt", "You answer questions about what is on a screen, briefly.",
        "--tools", "", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence",
    ]  # fmt: skip
    ran = run_measured(cmd, (json.dumps(message) + "\n").encode())
    answer = Answer(wall_ms=round(ran.wall_s * 1000), cpu_ms=round(ran.cpu_s * 1000))
    for line in ran.stdout.decode("utf-8", "replace").splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if d.get("type") == "result":
            u = d.get("usage") or {}
            answer.text = d.get("result") or ""
            answer.usd = float(d.get("total_cost_usd") or 0.0)
            answer.tokens_in = sum(
                int(u.get(k) or 0) for k in ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens")
            )
            answer.tokens_out = int(u.get("output_tokens") or 0)
            if d.get("is_error"):
                answer.error = "claude reported an error"
    if not answer.text and not answer.error:
        answer.error = f"no result (exit {ran.code})"
    return answer


def app_model_settings() -> tuple[str, str, str]:
    """The base URL, the model and the key the app has saved. The key is returned to the caller
    and used for one header; it is never printed, logged or put in an error."""
    path = Path.home() / "Library" / "Application Support" / "construct" / "settings.json"
    try:
        model = json.loads(path.read_text(encoding="utf-8")).get("model", {})
    except (OSError, ValueError):
        return "", "", ""
    return model.get("base_url", ""), model.get("model", ""), model.get("api_key") or ""


def ask_app_model(prompt: str, image: Path | None, model: str, price: tuple[float, float]) -> Answer:
    """One chat-completions call to the app's own model with its key, the way the app sends a
    chat. `price` is dollars per million tokens, in and out; the API does not return money."""
    base, _, key = app_model_settings()
    if not base or not key:
        return Answer(error="the app has no model or key set")
    content: list[dict] = [{"type": "text", "text": prompt}]
    if image is not None:
        data = base64.b64encode(image.read_bytes()).decode()
        content.append({"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{data}"}})
    body = json.dumps({"model": model, "messages": [{"role": "user", "content": content}]}).encode()
    request = urllib.request.Request(
        base.rstrip("/") + "/chat/completions", data=body,
        headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )  # fmt: skip
    wall, cpu = time.perf_counter(), time.thread_time()
    try:
        with urllib.request.urlopen(request, timeout=90) as response:
            reply = json.load(response)
    except urllib.error.HTTPError as e:
        # The refusal names its reason, never the key; only the code and its type are kept.
        try:
            kind = json.loads(e.read().decode()).get("error", {}).get("code", "")
        except ValueError:
            kind = ""
        return Answer(error=f"HTTP {e.code} {kind}".strip())
    except (urllib.error.URLError, OSError, ValueError) as e:
        return Answer(error=type(e).__name__)
    usage = reply.get("usage") or {}
    tin, tout = int(usage.get("prompt_tokens") or 0), int(usage.get("completion_tokens") or 0)
    return Answer(
        text=(reply.get("choices") or [{}])[0].get("message", {}).get("content") or "",
        usd=(tin * price[0] + tout * price[1]) / 1e6, tokens_in=tin, tokens_out=tout,
        wall_ms=round((time.perf_counter() - wall) * 1000), cpu_ms=round((time.thread_time() - cpu) * 1000),
    )  # fmt: skip


# --------------------------------------------------------------------------------------------
# Vision
# --------------------------------------------------------------------------------------------


def ocr_files(binary: Path, files: list[Path]) -> dict[str, dict]:
    """The text of each screenshot, read by the Vision tool (see `ocr.swift`), with the processor
    time it took."""
    out: dict[str, dict] = {}
    for start in range(0, len(files), 20):
        done = subprocess.run([str(binary), *map(str, files[start : start + 20])], capture_output=True, text=True, check=True)
        for line in done.stdout.splitlines():
            d = json.loads(line)
            out[d["file"]] = d
    return out


# --------------------------------------------------------------------------------------------
# Scoring
# --------------------------------------------------------------------------------------------


@dataclasses.dataclass
class Score:
    """How far a way is from the reference: per chat (seconds, estimate minus truth) and for
    the run."""

    way: str
    estimate_s: dict[str, float]
    error_s: dict[str, float]
    mean_abs_chat_error_s: float
    run_error_pct: float  # the sum of the absolute errors over the sum of the true times
    total_error_pct: float  # the error of the time given to chats altogether


def score(way: str, estimate: dict[str, float], truth: dict[str, float]) -> Score:
    chats = sorted(truth)
    error = {c: estimate.get(c, 0.0) - truth[c] for c in chats}
    total_truth = sum(truth.values())
    # A chat that is not in the truth but got time is an error too.
    extra = sum(v for c, v in estimate.items() if c not in truth)
    absolute = sum(abs(e) for e in error.values()) + extra
    return Score(
        way, {c: estimate.get(c, 0.0) for c in chats}, error,
        sum(abs(e) for e in error.values()) / max(1, len(chats)),
        100.0 * absolute / total_truth if total_truth else 0.0,
        100.0 * (sum(estimate.values()) - total_truth) / total_truth if total_truth else 0.0,
    )  # fmt: skip


def estimate_from_labels(labels: Iterable[dict[str, float]], gap: float) -> dict[str, float]:
    """Each reading stands for `gap` seconds; a reading's label gives its share to each chat."""
    seconds: dict[str, float] = defaultdict(float)
    for share in labels:
        for chat, part in share.items():
            seconds[chat] += part * gap
    return dict(seconds)


def single(label: str | None) -> dict[str, float]:
    return {label: 1.0} if label else {}


def thinned_error(
    shares: list[dict[str, float]], truth: dict[str, float],
    mean_gap: float, interval: float, rng: random.Random, rounds: int = 200,
) -> dict[str, float]:  # fmt: skip
    """The error of a way when the readings were fewer: each is kept with the chance that gives
    a mean gap of `interval` seconds, and the estimate is made again `rounds` times. Returns the
    median and the 90th percentile of the run error, in percent."""
    keep = min(1.0, mean_gap / interval)
    errors = []
    for _ in range(rounds):
        kept = [s for s in shares if rng.random() < keep]
        est = estimate_from_labels(kept, interval)
        errors.append(score("", est, truth).run_error_pct)
    errors.sort()
    return {"median": errors[len(errors) // 2], "p90": errors[int(len(errors) * 0.9)]}


# --------------------------------------------------------------------------------------------
# The model ways, over all readings
# --------------------------------------------------------------------------------------------

# Dollars per million tokens, input and output, of the model the app uses by default
# (`gpt-6-luna`): from OpenAI's page for the model, read on 2026-12-02.
APP_MODEL_PRICE = (0.10, 0.50)
APP_MODEL = "gpt-6-luna"
WORKERS = 4


@dataclasses.dataclass
class Called:
    """What a model said about one reading, and what it took."""

    n: int
    chat: str | None
    answer: Answer
    prep_cpu_ms: int = 0  # shrinking the screenshot, before the call

    def to_json(self) -> dict:
        return {"n": self.n, "chat": self.chat, "prep_cpu_ms": self.prep_cpu_ms, **dataclasses.asdict(self.answer)}

    @staticmethod
    def from_json(d: dict) -> "Called":
        d = dict(d)
        n, chat, prep = d.pop("n"), d.pop("chat"), d.pop("prep_cpu_ms", 0)
        return Called(n, chat, Answer(**d), prep)


def call_model(
    reading: Reading, logs: dict[str, Log], with_image: bool, backend: str, folder: Path,
) -> Called:  # fmt: skip
    """One model call about one reading. With an image the model is shown the screenshot; without
    one it is shown the text Vision read from it. Backend `haiku` is `claude -p`; `app` is the
    app's own model with its key."""
    prep = 0.0
    image = None
    text = None if with_image else reading.ocr
    if with_image:
        image, prep = shrink_image(reading.png, folder)
    prompt = build_prompt(logs, reading.t, text)
    if backend == "haiku":
        answer = ask_claude(prompt, image)
    else:
        answer = ask_app_model(prompt, image, APP_MODEL, APP_MODEL_PRICE)
    chat = None if answer.error else parse_answer(answer.text, logs)
    if image is not None:
        image.unlink(missing_ok=True)
    return Called(reading.n, chat, answer, round(prep * 1000))


def run_model_way(
    readings: list[Reading], logs: dict[str, Log], with_image: bool, backend: str,
    cache: Path, workers: int = WORKERS,
) -> dict[int, Called]:  # fmt: skip
    """The calls for every reading, kept in `cache` (a file of the run's folder) as they are made,
    so that a stopped job goes on where it was. Only a reading never called is called."""
    from concurrent.futures import ThreadPoolExecutor

    done: dict[int, Called] = {}
    if cache.exists():
        for line in cache.read_text(encoding="utf-8").splitlines():
            c = Called.from_json(json.loads(line))
            done[c.n] = c
    todo = [r for r in readings if r.n not in done]
    lock = threading.Lock()
    with tempfile.TemporaryDirectory() as tmp, cache.open("a", encoding="utf-8") as out:
        os.chmod(cache, 0o600)

        def one(r: Reading) -> None:
            c = call_model(r, logs, with_image, backend, Path(tmp))
            with lock:
                done[r.n] = c
                out.write(json.dumps(c.to_json()) + "\n")
                out.flush()

        with ThreadPoolExecutor(workers) as pool:
            list(pool.map(one, todo))
    return done


# --------------------------------------------------------------------------------------------
# One way after another: the labels of every reading
# --------------------------------------------------------------------------------------------


def exact_focus(ref: Reference, logs: dict[str, Log], present: list, step: float = 1.0) -> dict[str, float]:
    """Way b with the front window known at every second instead of at the readings: the best the
    way can do. `present` are the stretches a person was there, with the chat in front."""
    seconds: dict[str, float] = defaultdict(float)
    for s in present:
        tool = rs.CHATS[s.target].tool if s.target in rs.CHATS else None
        if tool is None:
            continue
        t = s.t0 + step / 2
        while t < s.t1:
            sessions = active_sessions(logs, tool, t)
            for c in sessions:
                seconds[c] += step / len(sessions)
            t += step
    return dict(seconds)


def reading_hit(truth: str | None, share: dict[str, float]) -> float:
    """How right one reading's label is: the share given to the true chat; for a reading of
    something that is no chat (truth None), 1 when nothing was given and 0 when anything was."""
    if truth is None:
        return 0.0 if share else 1.0
    return share.get(truth, 0.0)


# --------------------------------------------------------------------------------------------
# What a way costs
# --------------------------------------------------------------------------------------------

DAY_S = 8 * 3600  # a working day, for the cost per day


def median(values: list[float]) -> float:
    v = sorted(values)
    return v[len(v) // 2] if v else 0.0


def per_day(per_reading: float, interval_s: float) -> float:
    """What a day costs when a reading is taken every `interval_s` seconds on average."""
    return per_reading * DAY_S / interval_s


# --------------------------------------------------------------------------------------------
# The command line
# --------------------------------------------------------------------------------------------


def attach_ocr(ref: Reference, run: Path) -> None:
    path = run / "readings" / "ocr.json"
    if not path.exists():
        raise SystemExit("no ocr.json in the run: run the `ocr` command first")
    results = json.loads(path.read_text(encoding="utf-8"))
    # The Vision tool names each screenshot by its file name, as `ocr.swift` prints it.
    found = [r for r in ref.readings if r.png.name in results]
    if ref.readings and not found:
        raise SystemExit("ocr.json has the text of none of the screenshots of the run: run the `ocr` command again")
    for r in ref.readings:
        r.ocr = results.get(r.png.name, {}).get("text", "")


def command_ocr(args: argparse.Namespace) -> int:
    run = Path(args.run)
    ref = load_reference(run)
    files = [r.png for r in ref.readings if r.png.exists()]
    results = ocr_files(Path(args.binary), files)
    out = run / "readings" / "ocr.json"
    out.write_text(json.dumps(results, ensure_ascii=False), encoding="utf-8")
    out.chmod(0o600)
    cpu = [d["cpu_ms"] for d in results.values() if "error" not in d]
    print(f"{len(results)} screenshots; processor time per screenshot: median {median(cpu):.0f} ms, mean {sum(cpu) / len(cpu):.0f} ms")
    return 0


INTERVALS_S = (40.0, 80.0, 160.0, 320.0, 640.0, 1280.0)
BASELINE_PROMPT = 'Reply with {"chat": "none"}'


def claude_baseline() -> int:
    """The input tokens of a call with an empty question: what `claude -p` adds to every call
    on its own, to be taken off before a call's tokens are priced as the app's model would be."""
    a = ask_claude(BASELINE_PROMPT, None)
    return 0 if a.error else a.tokens_in


def app_model_estimate(called: list[Called], base_tokens: int) -> dict:
    """What the same calls would cost on the app's model, from the tokens a call of `claude -p`
    used (less its own overhead) and the price of the model."""
    tin = median([max(0, c.answer.tokens_in - base_tokens) for c in called])
    tout = median([c.answer.tokens_out for c in called])
    return {"tokens_in": tin, "tokens_out": tout, "usd_per_reading": (tin * APP_MODEL_PRICE[0] + tout * APP_MODEL_PRICE[1]) / 1e6}


def match_cpu_ms(readings: list[Reading], logs: dict[str, Log], text_of) -> float:
    """The median processor time, in milliseconds, of matching one reading's text with the chats."""
    spent = []
    for r in readings:
        before = time.process_time()
        match_text(text_of(r), logs, r.t)
        spent.append((time.process_time() - before) * 1000)
    return median(spent)


def without_app_chat(ref: Reference, logs: dict[str, Log], gap: float) -> dict[str, Score]:
    """Ways a, c and d when the Claude app has no stored chat at all, as on a Mac where the app
    keeps none that can be read: the ways that match a screen to stored chats cannot name its chat.
    The model ways (e, f) are shown the same stored chats, so they are in the same position."""
    kept = {c: log for c, log in logs.items() if log.tool != "claude-app"}
    return {
        "a": score("a", way_a(kept, ref.start, ref.end), ref.chat_s),
        "c": score("c", estimate_from_labels([single(match_text(r.text, kept, r.t)) for r in ref.readings], gap), ref.chat_s),
        "d": score("d", estimate_from_labels([single(match_text(r.ocr, kept, r.t)) for r in ref.readings], gap), ref.chat_s),
    }  # fmt: skip


def evaluate_run(run: Path, backends: list[str], seed: int = 1) -> dict:
    """Everything the report holds, as numbers: for each way the estimate, the error per chat and
    for the run, what a reading costs, and the error when the readings were fewer."""
    ref = load_reference(run)
    logs = read_logs(run)
    attach_ocr(ref, run)
    events = rs.read_record(run / "record.jsonl")
    present = [s for s in rs.stretches(events) if s.person == "present"]
    gap = ref.present_s / len(ref.readings)
    record_readings = [e for e in events if e["ev"] == "reading"]
    ocr_cpu = json.loads((run / "readings" / "ocr.json").read_text(encoding="utf-8"))
    ocr_cpu_ms = [d["cpu_ms"] for d in ocr_cpu.values() if "error" not in d]
    shares: dict[str, list[dict[str, float]]] = {}
    scored: dict[str, Score] = {}
    cost: dict[str, dict] = {}

    cpu0 = cpu_seconds()
    scored["a"] = score("a", way_a(logs, ref.start, ref.end), ref.chat_s)
    cost["a"] = {"cpu_ms_run": round((cpu_seconds() - cpu0) * 1000), "usd_per_reading": 0.0}
    shares["b"] = [label_b(r, logs) for r in ref.readings]
    shares["c"] = [single(match_text(r.text, logs, r.t)) for r in ref.readings]
    shares["d"] = [single(match_text(r.ocr, logs, r.t)) for r in ref.readings]
    cost["b"] = {"usd_per_reading": 0.0}
    match_c = match_cpu_ms(ref.readings, logs, lambda r: r.text)
    match_d = match_cpu_ms(ref.readings, logs, lambda r: r.ocr)
    cost["c"] = {"usd_per_reading": 0.0, "wall_ms": median([e["text_ms"] for e in record_readings]), "cpu_ms": match_c}
    cost["d"] = {
        "usd_per_reading": 0.0, "wall_ms": median([e["shot_ms"] for e in record_readings]), "cpu_ms": median(ocr_cpu_ms) + match_d,
    }  # fmt: skip
    base_tokens = claude_baseline() if "haiku" in backends else 0
    for way, with_image in (("e", False), ("f", True)):
        for backend in backends:
            name = f"{way}-{backend}"
            if backend == "app":
                probe = ask_app_model(BASELINE_PROMPT, None, APP_MODEL, APP_MODEL_PRICE)
                if probe.error:
                    cost[name] = {"error": probe.error}
                    continue
            calls = run_model_way(ref.readings, logs, with_image, backend, run / "readings" / f"calls-{name}.jsonl")
            ok = [c for c in calls.values() if not c.answer.error]
            cost[name] = {"calls": len(calls), "failed": len(calls) - len(ok)}
            if not ok:
                cost[name]["error"] = next(iter(calls.values())).answer.error
                continue
            shares[name] = [single(calls[r.n].chat) if r.n in calls and not calls[r.n].answer.error else {} for r in ref.readings]
            shoot = median([e["shot_ms"] for e in record_readings])
            own_cpu = median(ocr_cpu_ms) if not with_image else 0.0
            cost[name].update(
                usd_per_reading=sum(c.answer.usd for c in ok) / len(ok),
                tokens_in=median([c.answer.tokens_in for c in ok]), tokens_out=median([c.answer.tokens_out for c in ok]),
                cpu_ms=median([c.answer.cpu_ms + c.prep_cpu_ms for c in ok]) + own_cpu, wall_ms=median([c.answer.wall_ms for c in ok]) + shoot,
            )  # fmt: skip
            if backend == "haiku":
                cost[name]["on_app_model"] = app_model_estimate(ok, base_tokens)
    hits: dict[str, float] = {}
    for way, sh in shares.items():
        scored[way] = score(way, estimate_from_labels(sh, gap), ref.chat_s)
        hits[way] = sum(reading_hit(r.truth, x) for r, x in zip(ref.readings, sh)) / len(sh)
    scored["b-exact"] = score("b-exact", exact_focus(ref, logs, present), ref.chat_s)
    rng = random.Random(seed)
    thin = {w: {str(i): thinned_error(sh, ref.chat_s, gap, i, rng) for i in INTERVALS_S} for w, sh in shares.items()}
    return {
        "start": ref.start, "end": ref.end, "present_s": ref.present_s, "readings": len(ref.readings), "gap_s": gap,
        "truth_s": ref.chat_s, "hit": hits, "cost": cost, "thin": thin,
        "score": {w: dataclasses.asdict(sc) for w, sc in scored.items()},
        "without_app_chat": {w: dataclasses.asdict(sc) for w, sc in without_app_chat(ref, logs, gap).items()},
    }  # fmt: skip


WAY_NAMES = {
    "a": "a. logs only, as the agent counts today",
    "b": "b. focus and the person's own events",
    "b-exact": "b, front window known every second",
    "c": "c. front-window text, matched with the chats",
    "d": "d. screenshot read by Vision, matched with the chats",
    "e-haiku": "e. Vision text to a model (Haiku)",
    "e-app": f"e. Vision text to a model ({APP_MODEL})",
    "f-haiku": "f. screenshot to a vision model (Haiku)",
    "f-app": f"f. screenshot to a vision model ({APP_MODEL})",
}


def _min(seconds: float) -> str:
    return f"{seconds / 60:+.1f}"


def _in_order(names: Iterable[str]) -> list[str]:
    order = list(WAY_NAMES)
    return sorted(names, key=lambda w: order.index(w) if w in order else len(order))


def render_tables(res: dict, interval_s: float | None = None) -> str:
    """The tables of the report, as Markdown written the way mdformat writes it. The cost is given
    for a day at the interval of the run, and at `interval_s` when that is given."""
    chats = sorted(res["truth_s"])
    ways = _in_order(res["score"])
    mmss = rs._mmss  # noqa: SLF001
    out = [
        table_title("The reference"),
        rs.table(
            ["chat", "time a person was in it (m:ss)"],
            [[c, mmss(res["truth_s"][c])] for c in chats] + [["all", mmss(sum(res["truth_s"].values()))]],
            right=frozenset({1}),
        ),
        "",
        table_title("Accuracy: the way's time less the reference time, in minutes"),
        rs.table(
            ["way", *chats, "run error", "all chats", "readings right"],
            [
                [
                    WAY_NAMES.get(w, w), *[_min(res["score"][w]["error_s"][c]) for c in chats],
                    f"{res['score'][w]['run_error_pct']:.0f}%", f"{res['score'][w]['total_error_pct']:+.0f}%",
                    f"{100 * res['hit'][w]:.0f}%" if w in res["hit"] else "n/a",
                ]
                for w in ways
            ],
            right=frozenset(range(1, 4 + len(chats))),
        ),
        "",
        *_without_app_chat_table(res, chats),
        table_title("Cost"),
        rs.table(
            ["way", "money per reading", *[f"money per day at {x:.0f} s" for x in _day_intervals(res, interval_s)],
             "processor time per reading", "note"],
            cost_rows(res, interval_s),
            right=frozenset(range(1, 3 + len(_day_intervals(res, interval_s)))),
        ),
        "",
        table_title("Run error when the readings are fewer: median (90th percentile), in percent"),
        rs.table(
            ["way", *[f"{int(i)} s" for i in INTERVALS_S]],
            [
                [WAY_NAMES.get(w, w), *[f"{res['thin'][w][str(i)]['median']:.0f} ({res['thin'][w][str(i)]['p90']:.0f})" for i in INTERVALS_S]]
                for w in _in_order(res["thin"])
            ],
            right=frozenset(range(1, 1 + len(INTERVALS_S))),
        ),
        "",
    ]  # fmt: skip
    return "\n".join(out)


def _without_app_chat_table(res: dict, chats: list[str]) -> list[str]:
    """The accuracy table again, for the ways that need the stored chats, when the Claude app has
    none (absent from results made before the table existed)."""
    sc = res.get("without_app_chat")
    if not sc:
        return []
    return [
        table_title("Accuracy when the Claude app has no stored chat: the way's time less the reference time, in minutes"),
        rs.table(
            ["way", *chats, "run error", "all chats"],
            [
                [
                    WAY_NAMES.get(w, w), *[_min(sc[w]["error_s"][c]) for c in chats],
                    f"{sc[w]['run_error_pct']:.0f}%", f"{sc[w]['total_error_pct']:+.0f}%",
                ]
                for w in _in_order(sc)
            ],
            right=frozenset(range(1, 3 + len(chats))),
        ),
        "",
    ]  # fmt: skip


def table_title(text: str) -> str:
    return f"**{text}**\n"


def _day_intervals(res: dict, interval_s: float | None) -> list[float]:
    return [res["gap_s"]] + ([interval_s] if interval_s and abs(interval_s - res["gap_s"]) > 0.5 else [])


def cost_rows(res: dict, interval_s: float | None = None) -> list[list[str]]:
    """One row per way. A way that ran on the app's model is a row of its own; when the app's
    model could not be called, the same calls priced at its rates are a row marked as an estimate."""
    gaps = _day_intervals(res, interval_s)

    def row(name: str, usd: float | None, cpu: float | None, note: str) -> list[str]:
        if usd is None:
            return [name, *["n/a"] * (len(gaps) + 2), note]
        money = f"${usd:.6f}".rstrip("0").rstrip(".") if usd else "$0"
        spent = cpu or 0
        return [name, money, *[f"${per_day(usd, g):.2f}" for g in gaps], f"{spent:.0f} ms" if spent >= 10 else f"{spent:.1f} ms", note]

    rows = []
    for w in _in_order(set(res["score"]) | set(res["cost"])):
        c = res["cost"].get(w)
        if w == "b-exact" or c is None:
            continue
        name = WAY_NAMES.get(w, w)
        usd = c.get("usd_per_reading")
        if usd is None:
            rows.append(row(name, None, None, f"not measured: {c.get('error', 'no result')}"))
            continue
        note = ""
        if "cpu_ms_run" in c:
            note = f"{c['cpu_ms_run']} ms for the whole run, nothing per reading"
        elif w in ("c", "d"):
            what = "read the window" if w == "c" else "take the screenshot"
            note = f"{c['wall_ms']:.0f} ms of wall time to {what}, not counted; the processor time is {'the matching' if w == 'c' else 'Vision and the matching'}"
        elif "wall_ms" in c:
            note = f"{c['wall_ms'] / 1000:.1f} s from reading to answer"
        rows.append(row(name, usd, c.get("cpu_ms"), note))
        est = c.get("on_app_model")
        app = res["cost"].get(w.replace("haiku", "app"), {})
        if est and "usd_per_reading" not in app:
            rows.append(row(
                f"{name.split(' (')[0]} ({APP_MODEL}), estimate", est["usd_per_reading"], c.get("cpu_ms"),
                f"an estimate from the Haiku calls: {est['tokens_in']:.0f} tokens in, {est['tokens_out']:.0f} out, at the model's price",
            ))  # fmt: skip
    return rows


def command_evaluate(args: argparse.Namespace) -> int:
    result = evaluate_run(Path(args.run), args.backends)
    Path(args.out).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"wrote {args.out}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    o = sub.add_parser("ocr", help="read every screenshot of a run with Vision")
    o.add_argument("run")
    o.add_argument("--binary", default=str(HERE / "ocr"))
    o.set_defaults(func=command_ocr)
    e = sub.add_parser("evaluate", help="score the ways against the reference time of a run")
    e.add_argument("run")
    e.add_argument("--out", required=True, help="where to write the numbers (JSON)")
    e.add_argument("--backends", nargs="+", default=["haiku", "app"], choices=["haiku", "app"])
    e.set_defaults(func=command_evaluate)
    t = sub.add_parser("tables", help="write the tables of the report from the numbers `evaluate` wrote")
    t.add_argument("numbers")
    t.add_argument("--interval", type=float, help="also give the cost of a day at this mean interval, in seconds")
    t.set_defaults(func=lambda a: print(render_tables(json.loads(Path(a.numbers).read_text(encoding="utf-8")), a.interval)) or 0)
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
