#!/usr/bin/env python3
"""Calibrates a blind reader on a labelled project set, and makes label-preserving variants of its extracts.

    python3 -I scripts/memory-cases/project_variants.py calibrate SET.jsonl OUT_DIR [--model opus] [--jobs 2]
    python3 -I scripts/memory-cases/project_variants.py variants  SET.jsonl OUT_DIR [--per-extract 6] [--model sonnet]

SET.jsonl is the format of `project_cases.py` (`pm`, `session`, `expected_project`, `excerpt_user_prompts`).
It holds real prompts: send them only to the vendor of the model that is checked (here Claude), never to
Codex or anyone else, and keep SET and OUT_DIR out of every repository.

`calibrate` runs the blind reader of `write_cases.py` (`claude -p`, no tool, no session, the flags of the agent)
on each extract without its label, and prints how far it agrees with the label, counts only. OUT_DIR gets
`reader.jsonl` (what the reader listed, for `variants`; it holds real names, so it stays local).

`variants` makes, from each extract, `--per-extract` variants, each a case of the memory check with one step and
the label of its extract:
  rename      every entity gets an invented name, the same one in all extracts of a PM and in the expected
              project, so the label is right by construction;
  paraphrase  a model (Claude) says the renamed messages again; the invented names must stay as they are;
  distractor  one more sentence: a similar-named thing that is not the project, or a routine sentence;
  typos       a few letters of ordinary words are swapped or dropped (never in a name).
A variant that still holds a real name is dropped. OUT_DIR gets `variants.json` (the format of
`agent/tests/eval/memory.json`; point `CONSTRUCT_EVAL_CASES_DIR` at OUT_DIR) and `variants-meta.jsonl` (the case,
its source row and recipe; no text). Only the standard library is used.
"""

import argparse
import json
import random
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project_cases as pc  # noqa: E402
import write_cases as wc  # noqa: E402

# A word, or an id such as ABC-12. A hyphen between letters splits the word, so `skill-progress` holds two.
TOKEN = re.compile(r"[^\W_]+-\d+\b|[^\W_](?:[\w'’]*\w)?")
ID = re.compile(r"^[^\W\d_]{2,}-\d+$")
# Words that say what a thing is, not which one it is: they stay when a name is changed.
GENERIC = frozenset(
    "app apps pilot research study interviews interview discovery mobile at of the and for in on to "
    "university college school offline access competitor competitive landscape codebase analysis project product "
    "desktop phone version team company mvp".split()
)
# Capitalised words that are no entity.
COMMON = frozenset(
    "i i'm i'll i've ok okay monday tuesday wednesday thursday friday saturday sunday january february march april may "
    "june july august september october november december html css json api ui ux ai sso pdf url faq prd mvp qa ci "
    "yes no please thanks the a an and or but if so also add make write use based then now what which this we you "
    "for at can give keep list move put run show take test update check build great hello hi hey sure now here there "
    "when how why who where let lets could would should do does did is are was were be have has had it its they".split()
)
NAMES = (
    "Orchid Lantern Quill Harvest Juniper Falcon Maple Cobalt Ember Willow Saffron Meadow Garnet Thistle Breeze "
    "Cinder Pebble Marlin Tundra Velvet Zephyr Basil Clover Dune Fennel Glacier Hazel Indigo Jasper Kestrel Lagoon "
    "Mosaic Nimbus Onyx Paddock Quartz Raven Sorrel Topaz Umber Vesper Wren Yarrow Alder Birch Cedar Dahlia Elm"
).split()
SUFFIX = ("Hub", "Notes", "Cloud", "Studio", "Desk", "Board")
ROUTINE = (
    "My weekly sync is every Tuesday at ten, the same as always.",
    "As usual I send the Friday summary at the end of the day.",
    "The monthly review stays on the first Monday, nothing changed there.",
)
RECIPES = (
    ("rename",),
    ("rename", "typos"),
    ("rename", "distractor"),
    ("rename", "paraphrase"),
    ("rename", "paraphrase", "distractor"),
    ("rename", "distractor", "typos"),
)


# ---- the blind reader on the real extracts --------------------------------------------------------------


def reader_for(model):
    return lambda prompt: wc.run_claude(prompt, model)


def calibrate(rows, reader, jobs=2):
    """The reader's list for each row (None: no verdict), in the order of the rows."""
    pool = ThreadPoolExecutor(max_workers=jobs)
    try:
        return list(pool.map(lambda row: wc.read_case([row["excerpt_user_prompts"]], reader), rows))
    finally:
        pool.shutdown()


def calibration_table(rows, readings):
    """Counts only: how the reader's projects meet the label, with a PM breakdown. Markdown."""
    stats = {}

    def bump(group, key):
        stats.setdefault(group, {}).setdefault(key, 0)
        stats[group][key] += 1

    for row, found in zip(rows, readings):
        label = row.get("expected_project")
        group = "with project" if label else "no project"
        bump(group, "extracts")
        if found is None:
            bump(group, "no reader verdict")
            continue
        projects = [f["value"] for f in found if f["type"] == "project"]
        if label:
            hit = any(wc.same_name(label, p) for p in projects)
            extra = [p for p in projects if not wc.same_name(label, p)]
            bump(group, "label found" if hit else "label missed")
            if hit and not extra:
                bump(group, "exact (label only)")
            if extra:
                bump(group, "also listed another project")
        else:
            bump(group, "none listed" if not projects else "listed a project")
    keys = ["extracts", "label found", "label missed", "exact (label only)", "also listed another project",
            "none listed", "listed a project", "no reader verdict"]
    shown = [k for k in keys[1:] if any(k in s for s in stats.values())]
    lines = ["| extracts | n | " + " | ".join(shown) + " |", "|---|---|" + "---|" * len(shown)]
    for group in ("with project", "no project"):
        s = stats.get(group, {})
        lines.append(f"| {group} | {s.get('extracts', 0)} | " + " | ".join(str(s.get(k, "-")) for k in shown) + " |")
    other = sum(1 for f in readings if f for x in f if x["type"] != "project")
    lines.append("")
    lines.append(f"Entities of other types the reader listed (no labels to compare): {other}.")
    return "\n".join(lines)


# ---- the variants ------------------------------------------------------------------------------------------


def possessive(token):
    """(base, suffix): `Dana's` is (`Dana`, `'s`)."""
    for tail in ("'s", "’s"):
        if token.endswith(tail):
            return token[: -len(tail)], tail
    return token, ""


def is_id(token):
    return bool(ID.match(token)) or (any(c.isdigit() for c in token) and any(c.isalpha() for c in token) and "-" in token)


def candidate_names(row, found, starters=frozenset()):
    """(strict, soft) names of an extract. Strict: the label and what the reader listed, which are names whatever
    the case. Soft: what looks like a name (an id such as ABC-12, a capitalised word inside a sentence, a
    capitalised word that starts a sentence and is followed by another one or by 's)."""
    strict = set()
    if row.get("expected_project"):
        strict.add(row["expected_project"])
    strict.update(f["value"] for f in found or [] if f["type"] != "context")
    soft = set()
    for prompt in row["excerpt_user_prompts"]:
        for sentence in re.split(r"(?<=[.!?:\n])\s+|\n", prompt):
            tokens = TOKEN.findall(sentence)
            for i, tok in enumerate(tokens):
                base, tail = possessive(tok)
                if is_id(base):
                    soft.add(base)
                elif base[0].isupper() and base.lower() not in COMMON and not base.isupper():
                    following = tokens[i + 1] if i + 1 < len(tokens) else ""
                    if i > 0 or tail or base.lower() in starters or following[:1].isupper() and not is_id(following):
                        soft.add(base)
    return strict, soft


def distinctive(name):
    """The words of a name that tell which thing it is."""
    return [w for w in TOKEN.findall(name) if w.lower() not in GENERIC and w.lower() not in COMMON and len(w) > 1]


def lowercase_words(rows):
    """Words that the set also writes in lower case: ordinary words, so only their capitalised forms count as a
    name, unless a word is part of the label or was listed by the reader."""
    seen = set()
    for row in rows:
        for prompt in row["excerpt_user_prompts"]:
            seen.update(w for w in TOKEN.findall(prompt) if w.islower())
    return seen


def ambiguous_words(rows):
    """The capitalised words that may be a name or an ordinary word: one that starts a sentence, and one inside a
    sentence that the set also writes in lower case. Common words and ids are not among them."""
    lower = lowercase_words(rows)
    words = set()
    for row in rows:
        for prompt in row["excerpt_user_prompts"]:
            for sentence in re.split(r"(?<=[.!?:\n])\s+|\n", prompt):
                for i, tok in enumerate(TOKEN.findall(sentence)):
                    base, _ = possessive(tok)
                    if base[0].isupper() and not base.isupper() and not is_id(base) and base.lower() not in COMMON:
                        if i == 0 or base.lower() in lower:
                            words.add(base)
    return words


def name_words(rows, model_call):
    """The lower-cased ambiguous words that are a name. A lone name that starts a sentence, or one the set also
    writes in lower case, looks like an ordinary word, so a model is asked about the bare words. Anything it
    does not answer is a name (the safe side: the variants that hold it are dropped)."""
    words = sorted(ambiguous_words(rows))
    if not words:
        return frozenset()
    prompt = (
        "Each word below was capitalised in a chat. Which of them are the name of a person, a company, a "
        "product, a project or a place, and not an ordinary word? Answer with ONE JSON object and nothing else: "
        "{\"names\": [...]} holding the words that are names, spelled as given.\n\n"
        + json.dumps(words, ensure_ascii=False)
    )
    try:
        data = wc.extract_json(model_call(prompt))
        names = data.get("names") if isinstance(data, dict) else None
        if not isinstance(names, list) or not all(isinstance(n, str) for n in names):
            raise wc.CallFailed("no list of names")
    except wc.CallFailed:
        return frozenset(w.lower() for w in words)
    return frozenset(n.lower() for n in names)


def build_map(rows, founds, rng, starters=frozenset()):
    """(mapping, strict): {real word: invented word} for the distinctive words of every name in the rows (one
    PM), and the set of lower-cased words that are names whatever their case. Ids keep their shape."""
    real, strict = [], set()
    for row, found in zip(rows, founds):
        names, soft = candidate_names(row, found, starters)
        for name in sorted(names):
            for w in distinctive(name):
                strict.add(w.lower())
                if w not in real:
                    real.append(w)
        for w in sorted(soft):
            if w not in real and w.lower() not in strict:
                real.append(w)
            if w.lower() in starters:
                strict.add(w.lower())
    text = " ".join(p for row in rows for p in row["excerpt_user_prompts"]).lower()
    pool = [n for n in NAMES if n.lower() not in text]
    rng.shuffle(pool)
    mapping, used = {}, set()
    for w in real:
        new = None
        if is_id(w):
            while new is None or new in used:
                new = f"{rng.choice(['KIT', 'WRK', 'NOV'])}-{rng.randint(100, 899)}"
        else:
            new = next((n for n in pool if n not in used), None)
            while new is None or new in used:
                new = f"{rng.choice(NAMES)}{rng.randint(2, 99)}"
        used.add(new)
        mapping[w] = new
    return mapping, strict


def rename(text, mapping, lower, strict=frozenset()):
    """The text with every mapped word replaced. A word that the set also writes in lower case is replaced only
    in its capitalised forms, unless it is `strict` (part of a label or listed by the reader)."""
    by_lower = {w.lower(): w for w in mapping}

    def swap(match):
        tok = match.group(0)
        base, tail = possessive(tok)
        key = base if base in mapping else by_lower.get(base.lower())
        if key is None:
            return tok
        if key != base and key.lower() not in strict and base.islower() and key.lower() in lower:
            return tok
        new = mapping[key]
        if key != base:
            new = new.upper() if base.isupper() and len(base) > 1 else new.lower() if base.islower() else new
        return new + tail

    return TOKEN.sub(swap, text)


def residue(sources, texts, mapping, strict, lower, starters=frozenset()):
    """The words of the sources that still stand in the texts, found without the detector: a word that looks like
    a name (capitalised in any script, other than an acronym, or an id) is a leak when it is still there, and so is every
    strict word in any case. A common word is let go. A word that starts a sentence is a name when `starters` has it."""
    flagged, loud = set(), set(strict)
    for text in sources:
        for sentence in re.split(r"(?<=[.!?:\n])\s+|\n", text):
            tokens = TOKEN.findall(sentence)
            for i, tok in enumerate(tokens):
                base, tail = possessive(tok)
                if base.lower() in COMMON:
                    continue
                if is_id(base):
                    loud.add(base.lower())
                elif base[0].isupper() and not base.isupper():
                    # inside a sentence a capitalised word is a name; at its start it is one only when `starters`
                    # (the words a model judged to be names, see `name_words`) says so
                    if base.lower() in starters or (i > 0 or tail) and base.lower() not in lower:
                        flagged.add(base.lower())
    out = set()
    for text in texts:
        for tok in TOKEN.findall(text):
            base, _ = possessive(tok)
            if base.lower() in flagged or base.lower() in loud:
                out.add(base)
    return out


def add_typos(text, protected, rng, count=2):
    spans = [m for m in TOKEN.finditer(text) if len(m.group(0)) >= 5 and m.group(0) not in protected and m.group(0).isalpha()]
    rng.shuffle(spans)
    out = text
    for m in sorted(spans[:count], key=lambda m: -m.start()):
        w = m.group(0)
        i = rng.randrange(1, len(w) - 2)
        bad = w[:i] + w[i + 1] + w[i] + w[i + 2:] if rng.random() < 0.6 else w[:i] + w[i + 1:]
        out = out[: m.start()] + bad + out[m.end():]
    return out


def distractor(has_project, new_project, rng):
    if has_project and new_project and distinctive(new_project):
        head = distinctive(new_project)[0]
        other = f"{head} {rng.choice(SUFFIX)}"
        return f"Separately, I keep my own notes in {other}, which has nothing to do with this work."
    return rng.choice(ROUTINE)


def paraphrase_prompt(messages):
    return (
        "Say each message below again in other words, as the same person would type it. Keep the meaning, the order, "
        "the language and every name, id and number exactly as written (they are placeholders). Do not add or drop "
        "a fact. Answer with ONE JSON object and nothing else: {\"messages\": [\"...\"]} with one entry for each message.\n\n"
        + json.dumps(messages, ensure_ascii=False, indent=1)
    )


def paraphrased(messages, names, model_call, attempts=2):
    """The messages said again, or None. Each name of a message must stand in its new form unchanged."""
    for _ in range(attempts):
        try:
            data = wc.extract_json(model_call(paraphrase_prompt(messages)))
        except wc.CallFailed:
            continue
        out = data.get("messages") if isinstance(data, dict) else None
        if not isinstance(out, list) or len(out) != len(messages) or not all(isinstance(x, str) and x.strip() for x in out):
            continue
        if all(n in new for old, new in zip(messages, out) for n in names if n in old):
            return out
    return None


def make_variants(rows, founds, per_extract, model_call, seed=1, starters=None):
    """(cases, meta, dropped): the variants of every row. `dropped` counts variants lost to a leak or a paraphrase
    that did not hold the names."""
    lower = lowercase_words(rows)
    if starters is None:  # not told which starters are names: every one is
        starters = frozenset(w.lower() for w in ambiguous_words(rows))
    order = []
    for row in rows:
        if row["pm"] not in order:
            order.append(row["pm"])
    cases, meta, dropped = [], [], {"leak": 0, "paraphrase": 0}
    for k in range(per_extract):
        recipe = RECIPES[k % len(RECIPES)]
        for pm in order:
            idx = [i for i, r in enumerate(rows) if r["pm"] == pm]
            rng = random.Random(f"{seed}:{k}:{pm}")
            mapping, strict = build_map([rows[i] for i in idx], [founds[i] for i in idx], rng, starters)
            for i in idx:
                row = rows[i]
                label = row.get("expected_project")
                sources = row["excerpt_user_prompts"] + ([label] if label else [])
                texts = [rename(p, mapping, lower, strict) for p in row["excerpt_user_prompts"]]
                new_label = rename(label, mapping, lower, strict) if label else None
                names = set(mapping.values()) | set(TOKEN.findall(new_label or ""))
                if "paraphrase" in recipe:
                    texts = paraphrased(texts, sorted(names), model_call)
                    if texts is None:
                        dropped["paraphrase"] += 1
                        continue
                if "distractor" in recipe:
                    texts = texts[:-1] + [texts[-1] + " " + distractor(bool(label), new_label, rng)]
                if "typos" in recipe:
                    texts = [add_typos(t, names, rng) for t in texts]
                if residue(sources, texts + [new_label or ""], mapping, strict, lower, starters) or (
                    label and re.search(re.escape(label), " ".join(texts), re.IGNORECASE)
                ):
                    dropped["leak"] += 1
                    continue
                name = f"{pc.slug(str(row.get('id') or row['pm'] + '-' + row['session']))}-v{k + 1}"
                cases.append({
                    "name": name, "folder": pc.FOLDER, "kinds": [pc.KIND], "steps": [{"messages": texts}],
                    "expect": [{"type": pc.KIND, "value": new_label}] if new_label else [],
                })
                meta.append({"case": name, "source": row.get("id") or f"{row['pm']}-{row['session']}", "recipe": list(recipe)})
    return cases, meta, dropped


# ---- the command line --------------------------------------------------------------------------------------


def load_rows(path):
    rows = []
    for number, line in enumerate(Path(path).read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            pc.convert([line])
        except ValueError as error:
            raise ValueError(f"{error} (line {number} of the set)") from None
        rows.append(json.loads(line))
    return rows


def in_unignored_work_tree(folder):
    """True when `folder` is inside a git work tree and git does not ignore it."""
    probe = folder
    while not probe.exists():
        probe = probe.parent
    inside = subprocess.run(["git", "-C", str(probe), "rev-parse", "--is-inside-work-tree"], capture_output=True, text=True, check=False)
    if inside.returncode != 0 or inside.stdout.strip() != "true":
        return False
    ignored = subprocess.run(["git", "-C", str(probe), "check-ignore", "-q", str(folder.resolve())], check=False)
    return ignored.returncode != 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("command", choices=["calibrate", "variants"])
    parser.add_argument("source")
    parser.add_argument("out")
    parser.add_argument("--model", default=None)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--per-extract", type=int, default=6)
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args(argv[1:])
    rows, out = load_rows(args.source), Path(args.out)
    if in_unignored_work_tree(out):
        parser.error("OUT_DIR is inside a git work tree and not ignored: real names would be one `git add` from a commit; "
                     "ignore it or choose another folder")
    out.mkdir(parents=True, exist_ok=True)
    reading = out / "reader.jsonl"
    if args.command == "calibrate":
        readings = calibrate(rows, reader_for(args.model or "opus"), args.jobs)
        reading.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in readings) + "\n", encoding="utf-8")
        print(calibration_table(rows, readings))
        return 0
    founds = [None] * len(rows)
    if not reading.exists():
        print("warning: no reader.jsonl in OUT_DIR (run `calibrate` first): only what looks like a name is renamed, "
              "so a lower-case name the detector cannot see is not renamed; variants that still hold one are "
              "dropped only when it is in the label", file=sys.stderr)
    else:
        founds = [json.loads(line) for line in reading.read_text(encoding="utf-8").splitlines()]
        if len(founds) != len(rows):
            parser.error("reader.jsonl does not match the set: run `calibrate` again")
    model = reader_for(args.model or "sonnet")
    cases, meta, dropped = make_variants(rows, founds, args.per_extract, model, args.seed, name_words(rows, model))
    (out / "variants.json").write_text(json.dumps(cases, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (out / "variants-meta.jsonl").write_text("\n".join(json.dumps(m) for m in meta) + "\n", encoding="utf-8")
    print(f"{len(cases)} variants of {len(rows)} extracts; dropped: {dropped['leak']} for a leaked name, {dropped['paraphrase']} for a paraphrase")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
