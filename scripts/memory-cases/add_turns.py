#!/usr/bin/env python3
"""Puts the turns of a real log around the messages of a set of cases, and changes nothing else.

    python3 -I scripts/memory-cases/add_turns.py IN_DIR_OR_FILE OUT_DIR [--codex-share 6] [--jobs 3] [--model sonnet]

Every case keeps its folder, profile, messages, expected and forbidden entities and kinds exactly. Each step
gets `turns`: for each message, the prompt, then (for some cases) a tool call and its result, then a reply of
the assistant. The replies are written by the writer model from the messages alone; a reply may repeat the
names the person used, as real ones do, but it may not bring a name, a number or a date of its own. A reply
that does is written again, and then replaced by a fixed one. A case whose messages name a ticket gets a
ticket read (a tracker tool) whose result holds a project and a subproject; one case in four of the others
gets a shell call. About one case in `--codex-share` is written in the Codex log format.

The calls and results are made up from the case alone, with invented fields. The connectors drop the arguments
and results of tools, so they change the log's shape and size, not what the planner can read.
"""

import argparse
import hashlib
import json
import re
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import write_cases as wc  # noqa: E402

TICKET = re.compile(r"\b[A-Z][A-Z0-9]{1,9}-\d+\b")
WORD = re.compile(r"[A-Za-z0-9][A-Za-z0-9'’-]*")
FIXED = [
    "Done. I went through what you described and made the change; tell me if you want it adjusted.",
    "Understood. I looked at it and this is ready for you to check.",
    "Okay, that is in place now. Let me know what you would like next.",
]
TOOL_TOOLS = ("mcp__tracker__get_issue", "Bash")


def bucket(name, salt, modulo):
    """A number in range(modulo) that depends only on the case name and the salt."""
    return int(hashlib.sha256(f"{salt}:{name}".encode()).hexdigest(), 16) % modulo


def new_words(reply, messages):
    """The words of `reply` that bring a name, a number or a date the messages do not have."""
    known = {w.lower() for text in messages for w in WORD.findall(text)}
    starts = {m.end() for m in re.finditer(r"(?:^|[.!?]\s+)", reply)}
    out = []
    for m in WORD.finditer(reply):
        word = m.group()
        has_digit = any(c.isdigit() for c in word)
        capital = word[0].isupper() and m.start() not in starts and word != "I"
        if (has_digit or capital) and word.lower() not in known:
            out.append(word)
    return out


def reply_prompt(messages):
    shown = "\n".join(f"{i + 1}. {m}" for i, m in enumerate(messages))
    return (
        "A person talks to a coding assistant. Below are the messages they typed, in order. Write the "
        "assistant's reply to each message, as the assistant really would after doing the work: two to four "
        "sentences, plain, concrete. Use the names the person used where it is natural. Do not bring any name, "
        "number, date, ticket or team of your own, and do not ask what the project or product is.\n\n"
        f"{shown}\n\nAnswer with one JSON object only: {{\"replies\": [one string for each message]}}"
    )


def write_replies(messages, writer, attempts=2):
    """One reply for each message: the writer's, else a fixed one."""
    for _ in range(attempts):
        try:
            found = wc.extract_json(writer(reply_prompt(messages)))
        except wc.CallFailed:
            continue
        replies = found.get("replies") if found else None
        if (
            isinstance(replies, list) and len(replies) == len(messages)
            and all(isinstance(r, str) and r.strip() for r in replies)
            and not any(new_words(r, messages) for r in replies)
        ):
            return [r.strip() for r in replies]
    return [FIXED[i % len(FIXED)] for i in range(len(messages))]


def tool_turn(case, step_index, message):
    """A tool call and its result for a message, or None."""
    tickets = TICKET.findall(message)
    if tickets:
        expected = [e["value"] for e in case["expect"] if e["type"] == "project"]
        project = expected[0] if expected else "Platform"
        return {
            "role": "tool", "name": "mcp__tracker__get_issue", "input": {"id": tickets[0]},
            "result": json.dumps({
                "id": tickets[0], "summary": "Work item", "state": "Open", "project": project,
                "subproject": "Delivery",
            }),
        }
    if bucket(case["name"], f"shell{step_index}", 4) == 0:
        return {
            "role": "tool", "name": "Bash", "input": {"command": "git status --short"},
            "result": " M src/main.rs\n M README.md",
        }
    return None


def with_turns(case, writer, codex_share):
    out = dict(case)
    out["steps"] = []
    for index, step in enumerate(case["steps"]):
        replies = write_replies(step["messages"], writer)
        turns = []
        for message, reply in zip(step["messages"], replies, strict=True):
            turns.append({"role": "user", "text": message})
            tool = tool_turn(case, index, message)
            if tool:
                turns.append(tool)
            turns.append({"role": "assistant", "text": reply})
        out["steps"].append({**step, "turns": turns})
    if codex_share and bucket(case["name"], "format", codex_share) == 0:
        out["format"] = "codex"
    return out


def check_same(old, new):
    """Raises when `new` differs from `old` in anything but turns and format."""
    for key in old:
        if key != "steps" and old[key] != new[key]:
            raise ValueError(f"{old['name']}: {key} changed")
    for a, b in zip(old["steps"], new["steps"], strict=True):
        if {k: v for k, v in b.items() if k != "turns"} != a:
            raise ValueError(f"{old['name']}: a step changed")
        if [t["text"] for t in b["turns"] if t["role"] == "user"] != a["messages"]:
            raise ValueError(f"{old['name']}: the prompts changed")


def files_of(path):
    path = Path(path)
    return sorted(path.glob("*.json")) if path.is_dir() else [path]


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("source")
    parser.add_argument("out")
    parser.add_argument("--codex-share", type=int, default=6)
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--model", default="sonnet")
    args = parser.parse_args(argv[1:])
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    writer = lambda prompt: wc.run_claude(prompt, args.model)  # noqa: E731
    for file in files_of(args.source):
        cases = json.loads(file.read_text(encoding="utf-8"))
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            done = list(pool.map(lambda c: with_turns(c, writer, args.codex_share), cases))
        for old, new in zip(cases, done, strict=True):
            check_same(old, new)
        (out / file.name).write_text(json.dumps(done, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"{file.name}: {len(done)} cases, {sum(c.get('format') == 'codex' for c in done)} in the Codex format")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
