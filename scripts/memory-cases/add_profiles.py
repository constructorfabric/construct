#!/usr/bin/env python3
"""Adds the starting profile to the committed generated cases that need one, from each case's own `expect`.

    python3 -I scripts/memory-cases/add_profiles.py [SET_DIR]

The plans of the set are not committed, so the profile is rebuilt from what a case expects: the entity the
text only implies, and the key, part or piece of work that the text names for it. No text, expected entity
or level changes; a case that has no starting profile in its plan is left as it is. Running it twice gives
the same files."""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from write_cases import profile_facts  # noqa: E402

PERSONAS = ("designer", "developer", "pm", "learner")


def links_of(recipe, case):
    """(entities, links) of the starting profile for a case of this recipe, or None."""
    expect = case["expect"]
    if recipe == "context-tracker-ticket":
        ticket = next(e for e in expect if e["type"] == "ticket")
        product = next(e for e in expect if e["type"] == "product")
        return [product], [{"from": {"kind": "tracker_key", "value": ticket["value"].rsplit("-", 1)[0]}, "to": product}]
    if recipe == "ticket-id-project":
        ticket = next(e for e in expect if e["type"] == "ticket")
        project = next(e for e in expect if e["type"] == "project")
        return [project], [{"from": {"kind": "ticket", "value": ticket["value"]}, "to": project}]
    if recipe in ("context-part", "request-project", "request-product", "passing-work-project"):
        parent = expect[0]
        kind = "part" if recipe == "context-part" else "work"
        return [parent], [{"from": {"kind": kind, "value": parent["details"][0]}, "to": parent}]
    return None


def main(directory):
    directory = Path(directory)
    recipes = {}
    for line in (directory / "meta.jsonl").read_text().splitlines():
        meta = json.loads(line)
        recipes[meta["case"]] = meta["recipe"]
    changed = 0
    for persona in PERSONAS:
        path = directory / f"{persona}.json"
        cases = json.loads(path.read_text())
        for case in cases:
            found = links_of(recipes[case["name"]], case)
            if found is None:
                continue
            entities = [{"type": e["type"], "value": e["value"]} for e in found[0]]
            links = [{"from": l["from"], "to": {"type": l["to"]["type"], "value": l["to"]["value"]}} for l in found[1]]
            case["profile"] = profile_facts(entities, links)
            changed += 1
        path.write_text(json.dumps(cases, ensure_ascii=False, indent=2) + "\n")
    print(f"{changed} cases have a starting profile")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parents[2] / "agent/tests/eval/generated")
