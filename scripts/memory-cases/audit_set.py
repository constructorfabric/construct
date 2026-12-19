#!/usr/bin/env python3
"""Writes an audit file of random cases of the generated set, for a person to read.

    python3 -I scripts/memory-cases/audit_set.py [SET_DIR] OUT.md [--cases 30] [--seed 1]

For each case: the messages, the entities the plan expects (with the way each is mentioned; the implied ones
are marked), what the plan forbids, and what the blind reader listed. At least a fifth of the cases, and so
at least 6 of 30, come from each persona. The pick is the same for the same set and seed.
"""

import argparse
import json
import random
import sys
from collections import defaultdict
from pathlib import Path

IMPLIED = ("ticket_id", "request", "context")
DEFAULT_DIR = Path(__file__).resolve().parents[2] / "agent" / "tests" / "eval" / "generated"


def load(directory):
    meta = {}
    for line in (directory / "meta.jsonl").read_text(encoding="utf-8").splitlines():
        if line.strip():
            row = json.loads(line)
            meta[row["case"]] = row
    cases = defaultdict(list)
    for file in sorted(directory.glob("*.json")):
        for case in json.loads(file.read_text(encoding="utf-8")):
            cases[meta[case["name"]]["persona"]].append(case)
    return cases, meta


def pick(cases, total, seed):
    """`total` cases, the same number (rounded up) from each persona at least `total // 5`."""
    rng = random.Random(f"audit:{seed}")
    personas = sorted(cases)
    each = max(total // 5, total // len(personas))
    chosen = []
    for p in personas:
        chosen += rng.sample(sorted(cases[p], key=lambda c: c["name"]), min(each, len(cases[p])))
    rest = sorted((c for p in personas for c in cases[p] if c not in chosen), key=lambda c: c["name"])
    chosen += rng.sample(rest, max(0, total - len(chosen)))
    return sorted(chosen, key=lambda c: c["name"])[:total] if len(chosen) > total else chosen


def entry(number, case, row):
    out = [f"## {number}. {case['name']} ({row['persona']}, recipe {row['recipe']})", ""]
    for si, step in enumerate(case["steps"], 1):
        if len(case["steps"]) > 1:
            out.append(f"Step {si}:")
        for text in step["messages"]:
            out.append(f"> {text}")
        out.append("")
    ways = {(m["type"], m["value"]): m["ways"] for m in row["mentions"]}
    out.append("Planned entities:")
    for e in case["expect"]:
        w = ways.get((e["type"], e["value"]), [])
        implied = [x for x in w if x in IMPLIED]
        note = f"implied ({', '.join(implied)})" if implied and set(w) <= set(IMPLIED) else ", ".join(w) or "stated"
        out.append(f"- {e['type']}: {e['value']} — {note}")
    if not case["expect"]:
        out.append("- none")
    for e in case["forbid"]:
        out.append(f"- must NOT be held, {e['type']}: {e['value']}")
    out += ["", "Blind reader said:"]
    out += [f"- {r['type']}: {r['value']}" for r in row.get("reader", [])] or ["- nothing"]
    out.append("")
    return out


def main(argv):
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", nargs="+")
    parser.add_argument("--cases", type=int, default=30)
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args(argv[1:])
    directory, out = (Path(args.paths[0]), Path(args.paths[1])) if len(args.paths) > 1 else (DEFAULT_DIR, Path(args.paths[0]))
    cases, meta = load(directory)
    chosen = pick(cases, args.cases, args.seed)
    lines = [
        f"# Audit of the generated memory set: {len(chosen)} random cases",
        "",
        "Each case: what the person typed, the entities the plan says the memory must hold (the implied ones are named by "
        "no full name in the text: a ticket id, a request, a context), and what a blind reader of another model family "
        "listed from the text alone. The names are invented.",
        "",
    ]
    for i, case in enumerate(chosen, 1):
        lines += entry(i, case, meta[case["name"]])
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines), encoding="utf-8")
    counts = defaultdict(int)
    for c in chosen:
        counts[meta[c["name"]]["persona"]] += 1
    print(f"{len(chosen)} cases to {out}: {dict(sorted(counts.items()))}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
