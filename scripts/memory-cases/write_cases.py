#!/usr/bin/env python3
"""Writes the messages of the plans with a model, checks them, and has a blind reader of another family read them.

    python3 -I scripts/memory-cases/write_cases.py OUT_DIR [--seed N] [--worlds K] [--persona NAME|all]
                                                  [--writer-jobs 2] [--reader-jobs 2] [--model sonnet]

For each plan of `world_plans.py` (the plans are made here, from the seed):
  1. the writer (`claude -p`, no tool, no session, the flags of agent/src/claude_model.rs) gets the plan and
     its persona and returns the messages and, for each planned mention, the sentence that supports it;
  2. a program checks that each supporting sentence is a verbatim part of its message, holds the text the
     plan asks for (`surface`), that no message holds a text the plan forbids (`avoid`), and that every
     mention is supported. A plan that fails is written once more, then dropped;
  3. the blind reader (`codex exec`, inside `bwrap`: it sees an empty folder, no $HOME and no /tmp) gets the messages only, never the plan, and lists the entities by type
     with the sentence it relied on. A call that fails is tried once more; then the case has NO verdict,
     which is never an agreement. It is read once more; if there is still none, it goes to `unread/` and
     never into the committed set;
  4. a program compares the list with the plan, by type and then by name. A planned project not found, or a
     project found that is not planned, is a clear disagreement: the case goes to `ambiguous/` and is not
     counted. Entities the text only implies (a ticket id, a request, a context) cannot be named by a blind
     reader and are not compared; a reader that lists a forbidden entity disagrees.

OUT_DIR gets `<persona>.json` (cases in the format of `agent/tests/eval/memory.json`; the file name and the
case name, which starts with the persona, mark the persona), `ambiguous/<persona>.json`, `unread/<persona>.json`, `meta.jsonl` (one
line for each case: persona, recipe, verdict) and `report.md` (the agreement by type and by persona, and
how the personas read). Point `CONSTRUCT_EVAL_CASES_DIR` at OUT_DIR. Only generated text is sent to either
model; the names are invented. Only the standard library is used.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import world_plans as wp  # noqa: E402

TYPES = wp.TYPES
IMPLIED = {"ticket_id", "request", "context"}
CLAUDE_FLAGS = [
    "-p", "--output-format", "json", "--tools", "", "--permission-mode", "dontAsk", "--strict-mcp-config",
    "--setting-sources", "project", "--disable-slash-commands", "--no-session-persistence",
]
TIMEOUT = 300


class CallFailed(Exception):
    """A model call that gave no usable answer."""


# ---- the models ----------------------------------------------------------------------------------


def run_claude(prompt, model="sonnet"):
    """One `claude -p` turn in an empty folder; the prompt goes in on stdin."""
    with tempfile.TemporaryDirectory(prefix="writer-") as folder:
        try:
            done = subprocess.run(
                ["claude", *CLAUDE_FLAGS, "--model", model], input=prompt, capture_output=True, text=True,
                cwd=folder, timeout=TIMEOUT, check=False,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise CallFailed(f"claude: {type(error).__name__}") from None
    try:
        result = json.loads(done.stdout)
    except ValueError:
        raise CallFailed("claude: no JSON result") from None
    if done.returncode != 0 or result.get("is_error") or not isinstance(result.get("result"), str):
        raise CallFailed("claude: the run failed")
    return result["result"]


def sandboxed(command, folder, home=None, binaries=()):
    """`command` run inside `bwrap`: no network namespace other than the host's, and a filesystem that holds only
    the system programs (read-only), `folder` (the working folder), an empty /tmp, the `binaries` and, when
    given, `home` (a folder made for the run). The real $HOME, /tmp, /home and /mnt are not there at all, so a
    shell of the reader cannot read a session, an extract or any other file of the box."""
    argv = [
        "bwrap", "--unshare-all", "--share-net", "--die-with-parent", "--clearenv",
        "--setenv", "PATH", "/usr/bin:/bin", "--setenv", "HOME", "/nonexistent",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
        "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp",
        "--ro-bind", "/etc/ssl", "/etc/ssl", "--ro-bind", "/etc/ca-certificates", "/etc/ca-certificates",
        "--ro-bind", "/etc/hosts", "/etc/hosts", "--ro-bind", "/etc/nsswitch.conf", "/etc/nsswitch.conf",
        "--ro-bind", "/etc/resolv.conf", "/etc/resolv.conf",
        "--bind", str(folder), "/work", "--chdir", "/work",
    ]
    if home is not None:
        argv += ["--bind", str(home), "/codexhome", "--setenv", "CODEX_HOME", "/codexhome"]
    for path in binaries:
        argv += ["--ro-bind", str(path), f"/opt/{Path(path).name}"]
    return argv + command


LOGIN_LOCK = threading.Lock()


def keep_refreshed_login(real, copy, snapshot):
    """Codex may refresh its token in its copy of the login, and the old token may then be dead. A copy that
    changed from `snapshot` (the bytes it started with) goes back, but only while the real file still holds
    `snapshot` (no other run has put a newer login there) and only when it is a login of the same shape."""
    try:
        with LOGIN_LOCK:
            if not copy.exists() or not real.exists():
                return
            new, current = copy.read_bytes(), real.read_bytes()
            if new == snapshot or current != snapshot:
                return
            old, fresh = json.loads(snapshot), json.loads(new)
            if not isinstance(old, dict) or not isinstance(fresh, dict) or set(old) != set(fresh):
                print("write_cases: the login copy changed shape, so it was not kept", file=sys.stderr)
                return
            fd, name = tempfile.mkstemp(dir=real.parent, prefix=real.name + ".")
            with os.fdopen(fd, "wb") as handle:
                handle.write(new)
            os.chmod(name, 0o600)
            os.replace(name, real)
    except (OSError, ValueError) as error:
        print(f"write_cases: the refreshed login was not kept ({type(error).__name__})", file=sys.stderr)


def run_codex(prompt):
    """One `codex exec` turn, hard-guarded: inside `sandboxed`, so it sees an empty working folder and a home
    that holds only the login of this box. Without `bwrap` or `codex` there is no call. No session is kept."""
    binary = shutil.which("codex")
    if binary is None or shutil.which("bwrap") is None:
        raise CallFailed("codex: no codex or no bwrap, and the reader never runs unguarded")
    binary = os.path.realpath(binary)
    auth = Path.home() / ".codex" / "auth.json"
    with tempfile.TemporaryDirectory(prefix="reader-") as folder, tempfile.TemporaryDirectory(prefix="reader-home-") as home:
        try:
            snapshot = auth.read_bytes() if auth.exists() else None
            if snapshot is not None:
                (Path(home) / "auth.json").write_bytes(snapshot)
                os.chmod(Path(home) / "auth.json", 0o600)
            answer = Path(folder) / "answer.txt"
            done = subprocess.run(
                sandboxed(
                    [
                        f"/opt/{Path(binary).name}", "exec", "--ephemeral", "--ignore-user-config", "--ignore-rules",
                        "--skip-git-repo-check", "--sandbox", "danger-full-access", "--color", "never",
                        "-C", "/work", "-o", "/work/answer.txt", "-",
                    ],
                    folder, home, [binary],
                ),
                input=prompt, capture_output=True, text=True, timeout=TIMEOUT, check=False,
                # bwrap itself must not hold the secrets of this host: /proc/1/environ would show them.
                env={"PATH": "/usr/bin:/bin"},
            )
            text = answer.read_text(encoding="utf-8") if answer.exists() else ""
            if snapshot is not None:
                keep_refreshed_login(auth, Path(home) / "auth.json", snapshot)
        except (OSError, UnicodeDecodeError, subprocess.TimeoutExpired) as error:
            raise CallFailed(f"codex: {type(error).__name__}") from None
    if done.returncode != 0 or not text.strip():
        raise CallFailed("codex: the run failed")
    return text


# ---- the writer ------------------------------------------------------------------------------------

WRITER_RULES = """You write test data: what one person types to an AI assistant at work.

The person: {role}, who works in {tool_name} ({tool_text}). Writing style: {style_name}, {style_description}.
The work folder the assistant is open in: {folder}.

Write exactly the messages below, as that person would type them to an assistant, in the voice and the
vocabulary of that role. Real people write like this; they do not explain their world to the assistant.
Rules:
- Use no label words such as "project", "product", "customer", "competitor" or "ticket" to say what a thing
  is, unless the person would really type them. Never write "this is a project".
- When a mention has a `surface`, that exact text (same letters, same case) must stand in the message.
- Each mention has a `kind`: what the named thing is. The message must make that kind clear and never take
  one kind for another (a competitor is another company whose product or work the person looks at or
  compares with their own; a customer is a company the person works for or sells to).
- When a mention has `avoid`, none of those texts may stand anywhere in the message. The thing is then
  meant by the surface alone, and the message must still make sense.
- Every `states` item must be stated in the message, in the person's own words.
- A mention of mode `short` uses only the short form (the surface), not the full name.
- The message must show what kind of thing each named entity is, by what the person says about it and in
  their own words, without announcing it: a company they build for or sell to (their client, their account),
  a rival they compare with (the other vendor, their app against ours), something they build or run, a
  person or team they work with, something they promised and by when. A bare name with nothing around it
  is not enough.
- Use the names exactly as given; never invent other names for the same thing, and never use a real company
  or product name.
- Each message is a few sentences at most. Several mentions of one message go in that message.

The plan (JSON). For each step, each message has a `task` (what the person does) and `mentions`:
{plan}

Answer with ONE JSON object and nothing else:
{{"steps": [{{"messages": [{{"text": "the message", "support": [{{"entity": "<entity id of the mention>", "sentence": "the sentence of the message that holds this mention, copied exactly"}}]}}]}}]}}
There is one entry in `steps` for each step and one in `messages` for each message, in the order of the plan,
and one `support` entry for each mention of the message. A `sentence` is copied letter for letter from
`text` (a whole sentence or a part of one, and it holds the `surface` when there is one)."""


def kind_of(plan, mention):
    """What the entity is, for the writer: its type, and the persona's own word for it when it has one."""
    label = wp.load_personas().get(plan["persona"], {}).get("labels", {}).get(mention["type"], mention["type"])
    return mention["type"] if label == mention["type"] else f"{mention['type']} (this person says: {label})"


def writer_prompt(plan):
    view = {
        "steps": [
            {
                "messages": [
                    {
                        "task": m["task"],
                        "mentions": [
                            {**{k: x[k] for k in ("entity", "mode", "surface", "avoid", "states")}, "kind": kind_of(plan, x)}
                            for x in m["mentions"]
                        ],
                    }
                    for m in step["messages"]
                ]
            }
            for step in plan["steps"]
        ]
    }
    return WRITER_RULES.format(
        role=plan["role"], tool_name=plan["tool"]["name"], tool_text=plan["tool"]["text"],
        style_name=plan["style"]["name"], style_description=plan["style"]["description"],
        folder=plan["folder"], plan=json.dumps(view, ensure_ascii=False, indent=1),
    )


def extract_json(text):
    """The first JSON object in a model's answer (it may be fenced or have words around it), or None."""
    start = text.find("{")
    while start != -1:
        try:
            value, _ = json.JSONDecoder().raw_decode(text[start:])
            if isinstance(value, dict):
                return value
        except ValueError:
            pass
        start = text.find("{", start + 1)
    return None


def check_written(plan, answer):
    """(messages, problems): the texts for each step, and what is wrong with the answer ([] when it is right)."""
    if not isinstance(answer, dict) or not isinstance(answer.get("steps"), list):
        return None, ["no steps"]
    if len(answer["steps"]) != len(plan["steps"]):
        return None, ["the steps do not match the plan"]
    problems, texts = [], []
    for si, (step, given) in enumerate(zip(plan["steps"], answer["steps"])):
        messages = given.get("messages") if isinstance(given, dict) else None
        if not isinstance(messages, list) or len(messages) != len(step["messages"]):
            return None, [f"step {si}: the messages do not match the plan"]
        step_texts = []
        for mi, (planned, message) in enumerate(zip(step["messages"], messages)):
            where = f"step {si} message {mi}"
            text = message.get("text") if isinstance(message, dict) else None
            if not isinstance(text, str) or not text.strip():
                return None, [f"{where}: no text"]
            step_texts.append(text)
            support = message.get("support")
            by_entity = defaultdict(list)
            for item in support if isinstance(support, list) else []:
                if isinstance(item, dict) and isinstance(item.get("sentence"), str):
                    by_entity[item.get("entity")].append(item["sentence"])
            for mention in planned["mentions"]:
                sentences = by_entity.get(mention["entity"], [])
                if not sentences:
                    problems.append(f"{where}: {mention['entity']} has no supporting sentence")
                    continue
                if any(s not in text for s in sentences):
                    problems.append(f"{where}: a sentence for {mention['entity']} is not in the message")
                    continue
                surface = mention["surface"]
                if surface and not any(surface in s for s in sentences):
                    problems.append(f"{where}: no sentence for {mention['entity']} holds {surface!r}")
                if surface and surface not in text:
                    problems.append(f"{where}: {surface!r} is not in the message")
                for banned in mention["avoid"]:
                    if banned and banned.lower() in text.lower():
                        problems.append(f"{where}: the message holds {banned!r}")
        texts.append(step_texts)
    return (None if problems else texts), problems


def write_plan(plan, writer, attempts=2):
    """(texts, note): the messages of a plan that passed the check, or (None, why) after two tries."""
    note = ""
    for _ in range(attempts):
        try:
            answer = extract_json(writer(writer_prompt(plan)))
        except CallFailed as error:
            note = str(error)
            continue
        texts, problems = check_written(plan, answer)
        if texts is not None:
            return texts, ""
        note = "; ".join(problems[:3])
    return None, note


def profile_facts(entities, links):
    """The facts of a starting profile, as the check adds them (`{property, value, links}`).

    A tracker key and a ticket are held as a ticket of the entity: an earlier ticket of the key (`KEY-1`)
    or the ticket itself, with a `belongs_to` link (`links` names the place of the entity's fact, which
    comes first). A part or a piece of work has no node in the schema: it is stated in the entity's
    `summary`; a commitment is seeded under an activity of its name that holds that summary.
    `entities` is [{type, value}], `links` is [{from: {kind, value}, to: {type, value}}]."""
    facts = []
    place = {}
    for entity in entities:
        said = []
        for link in links:
            if link["to"] != {"type": entity["type"], "value": entity["value"]}:
                continue
            kind, value = link["from"]["kind"], link["from"]["value"]
            if kind in LINKED_KINDS:
                continue
            said.append({
                "work": f"The {value} is a piece of its work.",
                "part": f"It includes the {value}.",
            }[kind])
        value = {"name": entity["value"], "summary": " ".join(said)} if said else {"name": entity["value"]}
        # A commitment hangs on a thing: the activity holds the context, the commitment sits under it.
        place[(entity["type"], entity["value"])] = len(facts)
        if entity["type"] == "commitment":
            facts.append({"property": "activity", "value": value})
            facts.append({
                "property": "commitment",
                "value": {"kind": "action", "text": entity["value"]},
                "owner": entity["value"],
            })
        else:
            facts.append({"property": entity["type"], "value": value})
    for link in links:
        kind, value = link["from"]["kind"], link["from"]["value"]
        if kind not in LINKED_KINDS:
            continue
        target = place[(link["to"]["type"], link["to"]["value"])]
        ticket = f"{value}-1" if kind == "tracker_key" else value
        facts.append({"property": "ticket", "value": {"id": ticket}, "links": [{"kind": "belongs_to", "to": target}]})
    return facts


LINKED_KINDS = ("tracker_key", "ticket")


def to_case(plan, texts):
    """The case of the check (`agent/tests/eval/memory.json`): the plan with text in each message.
    A plan with a starting profile gives the case a `profile`; one without gives it none."""
    case = {
        "name": plan["id"], "folder": plan["folder"], "kinds": plan["kinds"],
        "steps": [{"messages": t} for t in texts],
        "expect": plan["expect"], "forbid": plan["forbid"],
    }
    profile = plan.get("profile") or {}
    if profile.get("links"):
        case["profile"] = profile_facts(profile["entities"], profile["links"])
    return case


# ---- the blind reader ----------------------------------------------------------------------------------

READER_RULES = """Below are the messages a person typed to an AI assistant at work, in order. Read them and list every
entity of these types that the text names:
project (a goal with a deadline, people from more than one team, stages or regular work), product (something
that is used, built or sold), activity (regular work or a routine), ticket (an id of a tracker issue),
person, team, customer, competitor, commitment (something the writer promised someone, with a due day).
List only things the text names with a proper name (or ids, or states as a promise or a routine). Never list a
generic noun such as "the mock-up", "the checkout screens", "the diff" or "the navigation bar". When a name
stands in the text but the text does not say what it is, give the type that fits best. A company the writer
builds for or sells to is a customer; a company the writer compares their own work with is a competitor.
Do not guess what the text does not say. You have no tools and no
files: answer from the text alone.

Answer with ONE JSON object and nothing else:
{{"entities": [{{"type": "<one of the types>", "value": "<the name as the text gives it>", "sentence": "<the sentence you relied on, copied exactly>"}}]}}

Messages:
{messages}"""


def reader_prompt(texts):
    numbered = [t for step in texts for t in step]
    return READER_RULES.format(messages="\n".join(f"[{i}] {t}" for i, t in enumerate(numbered, 1)))


def parse_reader(answer, texts):
    """The entities a reader listed, [{type, value, sentence}], or None when the answer is no list."""
    data = extract_json(answer)
    if not data or not isinstance(data.get("entities"), list):
        return None
    flat = " ".join(t for step in texts for t in step)
    found = []
    for item in data["entities"]:
        if not isinstance(item, dict) or item.get("type") not in TYPES or not isinstance(item.get("value"), str):
            continue
        if not item["value"].strip():
            continue
        sentence = item.get("sentence") if isinstance(item.get("sentence"), str) else ""
        found.append({"type": item["type"], "value": item["value"].strip(), "sentence": sentence, "cited": sentence in flat})
    return found


def read_case(texts, reader, attempts=2):
    """The reader's list for a case, or None: a call that fails all its attempts is no verdict."""
    for _ in range(attempts):
        try:
            found = parse_reader(reader(reader_prompt(texts)), texts)
        except CallFailed:
            continue
        if found is not None:
            return found
    return None


def _norm(text):
    return re.sub(r"\s+", " ", text.casefold()).strip()


def same_name(planned, found):
    """The reader's name is the planned one, or a form of it (a short form, or one more word)."""
    a, b = _norm(planned), _norm(found)
    return a == b or a.startswith(b + " ") or b.startswith(a + " ") or a.startswith(b) and len(b) >= 4


STOP = frozenset("a an the to for by of on in at i it my me we our and or that this with from owe promised told".split())


def same_promise(planned, found, due, team):
    """A promise is worded again by the writer, so it is the same when it has the planned day, the same
    owner of the other side and most of the planned content words, in the value or the sentence."""
    text = _norm(found["value"] + " " + found.get("sentence", ""))
    words = {w for w in re.findall(r"[a-z0-9']+", _norm(planned)) if w not in STOP}
    words -= {_norm(due), _norm(team)}
    kept = sum(w in text for w in words)
    # The other side counts only when the promise names it: a promise to oneself names nobody.
    named = _norm(team) in _norm(planned)
    return _norm(due) in text and (not named or _norm(team) in text) and kept * 2 >= len(words)


def compare(plan, found):
    """The verdict of a case from the reader's list `found` (None: no verdict).

    {verdict: agree|disagree|ambiguous|none, types: {type: agree|disagree}, problems: [...]}
    `ambiguous` is a clear disagreement: a planned project not found, or a project found that is not planned.
    """
    if found is None:
        return {"verdict": "none", "types": {}, "problems": ["the reader gave no answer"]}
    implied = defaultdict(set)
    plain = defaultdict(set)
    for step in plan["steps"]:
        for message in step["messages"]:
            for m in message["mentions"]:
                (implied if m["mode"] in IMPLIED else plain)[m["entity"]].add(m["mode"])
    by_value = {e["value"]: e["id"] for e in plan["entities"]}
    nameable = [e for e in plan["expect"] if by_value.get(e["value"]) not in implied or by_value[e["value"]] in plain]
    # A ticket stated by id in a message that is only the umbrella of a project is plain for the ticket.
    types, problems = {}, []
    for kind in plan["kinds"]:
        planned = [e["value"] for e in nameable if e["type"] == kind]
        listed = [f["value"] for f in found if f["type"] == kind]
        forbidden = [e["value"] for e in plan["forbid"] if e["type"] == kind]
        if kind == "commitment":
            facts = {e["value"]: e for e in plan["entities"]}

            def hit(p, f):
                fact = facts[p]["facts"]
                return same_promise(p, f, fact["due"], fact["team"])
            items = [f for f in found if f["type"] == kind]
            missing = [p for p in planned if not any(hit(p, f) for f in items)]
            known = [e["value"] for e in plan["expect"] if e["type"] == kind]
            extra = [f["value"] for f in items if not any(hit(p, f) for p in known)]
        else:
            missing = [p for p in planned if not any(same_name(p, f) for f in listed)]
            known = [e["value"] for e in plan["expect"] if e["type"] == kind]
            extra = [f for f in listed if not any(same_name(p, f) for p in known)]
        bad = [f for f in listed if any(same_name(x, f) for x in forbidden)]
        types[kind] = "agree" if not (missing or extra or bad) else "disagree"
        problems += [f"{kind}: planned {m!r} not found" for m in missing]
        problems += [f"{kind}: found {x!r}, not planned" for x in extra]
        problems += [f"{kind}: found forbidden {x!r}" for x in bad if x not in extra]
    # Types the plan does not score but the reader listed are not compared: the check does not score them.
    clear = types.get("project") == "disagree"
    verdict = "ambiguous" if clear else ("agree" if all(v == "agree" for v in types.values()) else "disagree")
    return {"verdict": verdict, "types": types, "problems": problems}


# ---- the run --------------------------------------------------------------------------------------------


def run(plans, writer, reader, writer_jobs=2, reader_jobs=2):
    """The outcome of every plan, in the order of the plans. Writers and readers run at most as asked."""
    reader_pool = ThreadPoolExecutor(max_workers=reader_jobs)
    with ThreadPoolExecutor(max_workers=writer_jobs) as writers:
        def one(plan):
            texts, note = write_plan(plan, writer)
            if texts is None:
                return {"plan": plan, "case": None, "note": note, "result": None}
            found = reader_pool.submit(read_case, texts, reader, 1).result()
            if found is None:  # no verdict: read it once more (two reads in all) before it is given up
                found = reader_pool.submit(read_case, texts, reader, 1).result()
            return {"plan": plan, "case": to_case(plan, texts), "note": "", "result": compare(plan, found), "found": found}

        outcomes = list(writers.map(one, plans))
    reader_pool.shutdown()
    return outcomes


def rate(counter):
    total = counter["agree"] + counter["disagree"]
    return f"{counter['agree']}/{total} ({100 * counter['agree'] / total:.0f}%)" if total else "-"


def how_they_read(cases):
    """Plain numbers on how the personas write, and the words each uses most against the others."""
    texts = defaultdict(list)
    for persona, case in cases:
        texts[persona] += [m for s in case["steps"] for m in s["messages"]]
    words = {p: Counter(w for t in ts for w in re.findall(r"[a-z']{4,}", t.lower())) for p, ts in texts.items()}
    total = Counter()
    for c in words.values():
        total.update(c)
    lines = ["| persona | messages | words a message | questions | digits a message | typical words |", "|---|---|---|---|---|---|"]
    for p in sorted(texts):
        ts = texts[p]
        size = sum(words[p].values()) or 1
        score = {
            w: n / size / ((total[w] - n + 1) / max(1, sum(total.values()) - size))
            for w, n in words[p].items() if n >= 3
        }
        top = ", ".join(sorted(score, key=score.get, reverse=True)[:6])
        lines.append(
            f"| {p} | {len(ts)} | {sum(len(t.split()) for t in ts) / len(ts):.1f} | {sum('?' in t for t in ts) / len(ts):.0%} "
            f"| {sum(c.isdigit() for t in ts for c in t) / len(ts):.1f} | {top} |"
        )
    return "\n".join(lines)


def report(outcomes):
    by_type, by_persona = defaultdict(Counter), defaultdict(Counter)
    verdicts, dropped = Counter(), Counter()
    for o in outcomes:
        persona = o["plan"]["persona"]
        if o["result"] is None:
            dropped[persona] += 1
            continue
        verdicts[(persona, o["result"]["verdict"])] += 1
        if o["result"]["verdict"] in ("agree", "disagree"):
            by_persona[persona][o["result"]["verdict"]] += 1
            for kind, v in o["result"]["types"].items():
                by_type[kind][v] += 1
                by_type[kind + "|" + persona][v] += 1
    personas = sorted({o["plan"]["persona"] for o in outcomes})
    out = ["# Agreement of the blind reader with the plan", ""]
    out += ["Cases that the reader agreed on, by persona (ambiguous cases and cases with no verdict are not counted)", ""]
    out += ["| persona | cases | agree | ambiguous | no reader verdict | writer dropped | agreement |", "|---|---|---|---|---|---|---|"]
    for p in personas:
        n = sum(1 for o in outcomes if o["plan"]["persona"] == p)
        out.append(
            f"| {p} | {n} | {verdicts[(p, 'agree')]} | {verdicts[(p, 'ambiguous')]} | {verdicts[(p, 'none')]} "
            f"| {dropped[p]} | {rate(by_persona[p])} |"
        )
    out += ["", "By type (a case counts for each type it scores)", ""]
    out += ["| type | all personas | " + " | ".join(personas) + " |", "|---|---|" + "---|" * len(personas)]
    for kind in TYPES:
        if by_type[kind]:
            out.append(f"| {kind} | {rate(by_type[kind])} | " + " | ".join(rate(by_type[f'{kind}|{p}']) for p in personas) + " |")
    cases = [(o["plan"]["persona"], o["case"]) for o in outcomes if o["case"]]
    out += ["", "How the personas read", "", how_they_read(cases) if cases else "no case"]
    return "\n".join(out) + "\n"


def mentions_of(plan):
    """How each expected entity is mentioned: [{type, value, ways}], the ways of every mention of it."""
    by_id = {e["id"]: e for e in plan["entities"]}
    ways = defaultdict(set)
    for step in plan["steps"]:
        for message in step["messages"]:
            for m in message["mentions"]:
                ways[m["entity"]].add(m["mode"])
    expected = {(e["type"], e["value"]) for e in plan["expect"]}
    return [
        {"type": by_id[i]["type"], "value": by_id[i]["value"], "ways": sorted(w)}
        for i, w in sorted(ways.items()) if (by_id[i]["type"], by_id[i]["value"]) in expected
    ]


def write_outputs(outcomes, out):
    out = Path(out)
    (out / "ambiguous").mkdir(parents=True, exist_ok=True)
    (out / "unread").mkdir(parents=True, exist_ok=True)
    kept, ambiguous, unread = defaultdict(list), defaultdict(list), defaultdict(list)
    meta = []
    for o in outcomes:
        plan, result = o["plan"], o["result"]
        meta.append(json.dumps({
            "case": plan["id"], "persona": plan["persona"], "recipe": plan["recipe"],
            "ways": plan["ways"], "steps": len(plan["steps"]), "mentions": mentions_of(plan),
            "verdict": result["verdict"] if result else "dropped",
            "reader": [{"type": f["type"], "value": f["value"]} for f in o.get("found") or []],
            "problems": result["problems"] if result else [o["note"]],
        }, ensure_ascii=False))
        if o["case"] is None:
            continue
        group = {"ambiguous": ambiguous, "none": unread}.get(result["verdict"], kept)
        group[plan["persona"]].append(o["case"])
    for folder, groups in ((out, kept), (out / "ambiguous", ambiguous), (out / "unread", unread)):
        for persona, cases in groups.items():
            (folder / f"{persona}.json").write_text(json.dumps(cases, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    (out / "meta.jsonl").write_text("\n".join(meta) + "\n", encoding="utf-8")
    (out / "report.md").write_text(report(outcomes), encoding="utf-8")


def main(argv):
    parser = argparse.ArgumentParser(description="Writes the messages of the plans and has a blind reader check them.")
    parser.add_argument("out")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--worlds", type=int, default=1, help="worlds for each persona")
    parser.add_argument("--persona", default="all")
    parser.add_argument("--writer-jobs", type=int, default=2)
    parser.add_argument("--reader-jobs", type=int, default=2)
    parser.add_argument("--model", default="sonnet")
    parser.add_argument("--only-ids", help="a file with a plan id on each line: write only these plans")
    args = parser.parse_args(argv[1:])
    if not (1 <= args.writer_jobs and 1 <= args.reader_jobs <= 2 and args.worlds >= 1):
        parser.error("--worlds and --writer-jobs must be 1 or more, --reader-jobs 1 or 2")
    for tool in ("claude", "codex"):
        if not shutil.which(tool):
            parser.error(f"{tool} is not on the PATH")
    personas = wp.load_personas()
    if args.persona != "all":
        if args.persona not in personas:
            parser.error(f"unknown persona {args.persona!r}")
        personas = {args.persona: personas[args.persona]}
    _, plans = wp.generate(args.seed, args.worlds, personas)
    if args.only_ids:
        wanted = set(Path(args.only_ids).read_text(encoding="utf-8").split())
        plans = [p for p in plans if p["id"] in wanted]
    outcomes = run(plans, lambda p: run_claude(p, args.model), run_codex, args.writer_jobs, args.reader_jobs)
    write_outputs(outcomes, args.out)
    print((Path(args.out) / "report.md").read_text(encoding="utf-8"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
