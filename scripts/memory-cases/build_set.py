#!/usr/bin/env python3
"""Picks the committed generated set from the output folders of `write_cases.py`, and marks its smoke subset.

    python3 -I scripts/memory-cases/build_set.py OUT_DIR RUN_DIR [RUN_DIR ...] [--per-persona 75] [--smoke 12]

Only the cases the blind reader agreed on are taken (`ambiguous/`, `unread/` and the cases it disagreed on are
left out). For each persona the pick is stratified and the same for the same input:
  1. every type the persona has gets at least `MIN_TYPE` cases;
  2. at least `INTERESTING_SHARE` of the cases are interesting (a short form, a ticket id, a request or a
     context stands for an entity), then some have several steps and some state no entity;
  3. the rest is filled at random (seeded) from the recipes that are least used.
The smoke subset is a stratified pick of the same kind from the chosen cases.

OUT_DIR gets `<persona>.json` (the cases, the format of `agent/tests/eval/memory.json`), `meta.jsonl` (for each
case: persona, recipe, ways, steps, the expected entities with their ways, the types, what the blind reader
listed), `smoke.txt` (the names of the smoke cases) and `VERSION` (the version of the set and its counts).
"""

import argparse
import json
import random
import sys
from collections import Counter, defaultdict
from pathlib import Path

MIN_TYPE = 5
INTERESTING = frozenset({"short", "ticket_id", "request", "context"})
INTERESTING_SHARE = 0.4
VERSION = 1


def load_runs(run_dirs):
    """(cases, meta) of the agreed cases of the run folders: {persona: [case]}, {case name: meta line}."""
    cases, meta = defaultdict(list), {}
    for run in map(Path, run_dirs):
        lines = {}
        for line in (run / "meta.jsonl").read_text(encoding="utf-8").splitlines():
            if line.strip():
                row = json.loads(line)
                lines[row["case"]] = row
        for file in sorted(run.glob("*.json")):
            for case in json.loads(file.read_text(encoding="utf-8")):
                row = lines.get(case["name"])
                if row is None or row["verdict"] != "agree":
                    continue
                if case["name"] in meta:
                    raise SystemExit(f"the case {case['name']} is in two runs")
                meta[case["name"]] = row
                cases[row["persona"]].append(case)
    return cases, meta


def types_of(case):
    return {e["type"] for e in case["expect"] + case["forbid"]} | set(case.get("kinds", []))


def is_interesting(row):
    return bool(set(row["ways"]) & INTERESTING)


def stratified(cases, meta, size, seed, min_type=MIN_TYPE, boost=None):
    """`size` cases of `cases`, the same pick for the same input."""
    rng = random.Random(seed)
    pool = sorted(cases, key=lambda c: c["name"])
    rng.shuffle(pool)
    chosen, names = [], set()

    def take(case):
        if len(chosen) >= size:
            return
        chosen.append(case)
        names.add(case["name"])

    def pick(predicate, count):
        for case in pool:
            if count <= 0 or len(chosen) >= size:
                return
            if case["name"] not in names and predicate(case):
                take(case)
                count -= 1

    held = Counter(t for c in pool for t in types_of(c))
    if min_type:
        for kind in sorted(held, key=lambda t: (held[t], t)):
            have = sum(kind in types_of(c) for c in chosen)
            # Interesting cases first, so the quota of the next step is met on the way.
            for want_interesting in (True, False):
                need = min(max(min_type, (boost or {}).get(kind, 0)), held[kind]) - have
                pick(lambda c: kind in types_of(c) and is_interesting(meta[c["name"]]) == want_interesting, need)
                have = sum(kind in types_of(c) for c in chosen)
    interesting = sum(is_interesting(meta[c["name"]]) for c in chosen)
    pick(lambda c: is_interesting(meta[c["name"]]), int(size * INTERESTING_SHARE + 0.999) - interesting)
    pick(lambda c: len(c["steps"]) > 1, max(0, size // 8 - sum(len(c["steps"]) > 1 for c in chosen)))
    pick(lambda c: not c["expect"], max(0, size // 12 - sum(not c["expect"] for c in chosen)))
    # Fill from the recipes that are used least.
    while len(chosen) < min(size, len(pool)):
        used = Counter(meta[c["name"]]["recipe"].rsplit("-", 1)[0] for c in chosen)
        rest = [c for c in pool if c["name"] not in names]
        take(min(rest, key=lambda c: used[meta[c["name"]]["recipe"].rsplit("-", 1)[0]]))
    return sorted(chosen, key=lambda c: c["name"])


TOTAL_TYPE = 24


def boosts(cases, total=TOTAL_TYPE):
    """The least cases of each type a persona gives, so that all personas together reach `TOTAL_TYPE`: a type that
    only some personas have is asked for more of those that have it."""
    having = Counter(t for cs in cases.values() for t in {t for c in cs for t in types_of(c)})
    return {t: -(-total // n) for t, n in having.items()}


def build(run_dirs, per_persona=75, smoke=12, seed=1, total_type=TOTAL_TYPE):
    cases, meta = load_runs(run_dirs)
    boost = boosts(cases, total_type)
    chosen = {p: stratified(cs, meta, per_persona, f"set:{seed}:{p}", boost=boost) for p, cs in sorted(cases.items())}
    smoke_names = []
    for p, cs in chosen.items():
        smoke_names += [c["name"] for c in stratified(cs, meta, smoke, f"smoke:{seed}:{p}", min_type=1)]
    return chosen, meta, sorted(smoke_names)


def summary(chosen, meta, smoke_names):
    by_type = Counter(t for cs in chosen.values() for c in cs for t in types_of(c))
    return {
        "version": VERSION,
        "cases": sum(len(cs) for cs in chosen.values()),
        "by_persona": {p: len(cs) for p, cs in chosen.items()},
        "by_type": dict(sorted(by_type.items())),
        "interesting": sum(is_interesting(meta[c["name"]]) for cs in chosen.values() for c in cs),
        "several_steps": sum(len(c["steps"]) > 1 for cs in chosen.values() for c in cs),
        "state_none": sum(not c["expect"] for cs in chosen.values() for c in cs),
        "smoke": len(smoke_names),
    }


def write(out, chosen, meta, smoke_names):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    for old in out.glob("*.json"):
        old.unlink()
    for persona, cs in chosen.items():
        (out / f"{persona}.json").write_text(json.dumps(cs, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    rows = []
    for cs in chosen.values():
        for c in cs:
            row = dict(meta[c["name"]])
            row["types"] = sorted(types_of(c))
            row.pop("problems", None)
            row.pop("verdict", None)
            rows.append(json.dumps(row, ensure_ascii=False, sort_keys=True))
    (out / "meta.jsonl").write_text("\n".join(rows) + "\n", encoding="utf-8")
    (out / "smoke.txt").write_text("\n".join(smoke_names) + "\n", encoding="utf-8")
    (out / "VERSION").write_text(json.dumps(summary(chosen, meta, smoke_names), indent=2) + "\n", encoding="utf-8")


def main(argv):
    parser = argparse.ArgumentParser(description="Picks the committed generated set.")
    parser.add_argument("out")
    parser.add_argument("runs", nargs="+")
    parser.add_argument("--per-persona", type=int, default=75)
    parser.add_argument("--smoke", type=int, default=12)
    args = parser.parse_args(argv[1:])
    chosen, meta, smoke_names = build(args.runs, args.per_persona, args.smoke)
    write(args.out, chosen, meta, smoke_names)
    print(json.dumps(summary(chosen, meta, smoke_names), indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
