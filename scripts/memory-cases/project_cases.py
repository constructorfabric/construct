#!/usr/bin/env python3
"""Turns a labelled project set (one JSON object a line) into cases of the memory check.

    python3 -I scripts/memory-cases/project_cases.py SET.jsonl OUT_DIR

Each line has `pm`, `session`, `expected_project` (a name, or null when the extract has no project)
and `excerpt_user_prompts` (the prompts, in order). Each PM becomes one case: the PM's extracts are its
steps in the order of the file, and the case expects the PM's labelled projects and nothing else. The
folder is the same neutral one for every case, so the folder never says which project it is. A PM with
no project expects no entity of the type `project` at all.

OUT_DIR gets `projects.json`, in the format of `agent/tests/eval/memory.json`. Point
`CONSTRUCT_EVAL_CASES_DIR` at it. It holds real prompts: keep it out of any repository (the
default place, `agent/tests/eval/local/`, is ignored by git). Only the standard library is used.
"""

import json
import re
import sys
from pathlib import Path

FOLDER = "/home/eval/workspace"
KIND = "project"


def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-") or "none"


def convert(lines):
    """The cases of the lines, one for each PM. Raises ValueError, naming the line, on a line that is not usable.

    A PM's extracts are the steps of its case, in the order of the file, and the case expects the PM's labelled
    projects and nothing else (a PM with none expects no project at all).
    """
    order = []
    by_pm = {}
    for number, line in enumerate(lines, 1):
        if not line.strip():
            continue
        try:
            row = json.loads(line)
            pm = row["pm"]
            prompts = row["excerpt_user_prompts"]
            project = row.get("expected_project")
            row["session"]
        except (ValueError, KeyError, TypeError) as error:
            raise ValueError(f"line {number}: not a labelled extract ({error!r})") from None
        if not isinstance(prompts, list) or not prompts or not all(
            isinstance(p, str) and p.strip() for p in prompts
        ):
            raise ValueError(f"line {number}: no prompts")
        if project is not None and (not isinstance(project, str) or not project.strip()):
            raise ValueError(f"line {number}: bad expected_project")
        if pm not in by_pm:
            order.append(pm)
            by_pm[pm] = {"steps": [], "projects": []}
        by_pm[pm]["steps"].append({"messages": prompts})
        if project and project not in by_pm[pm]["projects"]:
            by_pm[pm]["projects"].append(project)
    names = set()
    cases = []
    for pm in order:
        base, n = slug(pm), 1
        name = base
        while name in names:
            n += 1
            name = f"{base}-{n}"
        names.add(name)
        cases.append(
            {
                "name": name,
                "folder": FOLDER,
                "kinds": [KIND],
                "steps": by_pm[pm]["steps"],
                "expect": [{"type": KIND, "value": v} for v in by_pm[pm]["projects"]],
            }
        )
    return cases


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    source, out = Path(argv[1]), Path(argv[2])
    cases = convert(source.read_text(encoding="utf-8").splitlines())
    out.mkdir(parents=True, exist_ok=True)
    (out / "projects.json").write_text(
        json.dumps(cases, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    found = sum(1 for c in cases if c["expect"])
    print(f"{len(cases)} cases (one for each PM): {found} with projects, {len(cases) - found} with none")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
