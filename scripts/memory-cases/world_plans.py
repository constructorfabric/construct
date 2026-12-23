#!/usr/bin/env python3
"""Invents the world of a persona from a seed and plans where and how each entity is mentioned.

    python3 -I scripts/memory-cases/world_plans.py [--seed N] [--persona NAME|all] [--worlds K] [--sample 2]
                                                  [--out PLANS.json] [--worlds-out WORLDS.json]

The same seed gives the same worlds and plans, byte for byte. Only the standard library is used. A run
prints `--sample` plans of each persona as JSON (2 by default) and, on stderr, a count of the plans by
persona, by type and by way of mention. `--out` writes every plan (a JSON list) and `--worlds-out` the
worlds. A later step writes the messages of each plan with a model, then checks that the planned
sentences are in the text.

PERSONAS (`personas/<name>.json`; adding a persona is adding a file)

    Four ship: developer, pm, learner, designer. A persona file holds
      roles, labels        who the person may be, and what the persona calls each type of entity
      counts               {type: [min, max]} how many entities of each type the world has
      tracker              true when the persona works in tracker projects (tickets with a key)
      parts                [{kinds, parent, shape, per_parent}] parts that belong to an entity of the type
                           `parent` (a service of a product, a deployment of a customer, a course of a goal)
      request_types        types whose entities have pieces of work a request can name
      tools, styles        the tools (so the kinds of text) and the writing styles of the persona
      folders, teams       neutral folders and the teams of the persona's company
      vocabulary           goals, activities, routines, one-off tasks, documents, ticket titles, work names...
    The types are the nine of the schema; a persona names them in its own words (`labels`): a learner's goal is
    a commitment, a designer's design system is a product.

THE WORLD (one JSON object for each person; `make_world(seed, index, persona)`)

    seed, index, persona, role, teams
    entities       every entity: {id, type, value, short, facts, details, trait}
    trackers       tracker projects: {key, product}  (a ticket KEY-123 belongs to the product)
    parts          parts of entities: {value, kind, parent}  (`parent` is an entity id)
    work           named pieces of work: {value, of}  (`of` is an entity id)
    distractors    {kind, entities}: product_with_project_like_name, product_and_project,
                   routine_work, one_off_task (see below)

    Entity types: project, product, activity, ticket, person, team, customer, competitor, commitment.
    `trait` is "project" for the projects that are projects by the definition of the story (a goal,
    a deadline, people from more than one team, several stages, regular work: all are in `facts`), and
    "distractor" for the ones that are not. `short` is the short form of a name ("" when it has none).
    The names of projects, products, customers, competitors, people and the parts of entities are invented
    from syllables and checked against a list of common words and company names, so they cannot be real.

THE PLAN (one JSON object for each sequence of messages; the format `memory-plan/1`)

    format      "memory-plan/1"
    id          "s<seed>-<persona>-w<world>-<recipe>-<n>"
    recipe      what the plan tests: plain-<type>, short-form-<type>, ticket-id-project, request-<type>,
                context-tracker-ticket, context-part, partial-name-project, passing-name-project,
                passing-work-project, passing-other-side, mixed, product_with_project_like_name,
                product_and_project, routine_work, one_off_task
    seed, world, persona, role
    tool        {name, text}: the tool and the kind of text the messages are written in
    style       {name, description}: the writing style of the messages
    folder      a neutral folder: it never holds the name of an entity
    profile     what the memory holds before the first message ("the starting profile"):
                {role, entities: [{type, value}], links: [{from: {kind, value}, to: {type, value}, relation}]}
                `kind` is tracker_key, part, work or ticket. The implied cases need these links.
    entities    the entities of the world that the plan uses, whole (as in the world)
    steps       [{messages: [{task, mentions: [Mention]}]}]; a step is a stretch of one session
    expect      [{type, value, details}]  the entities the memory must hold at the end
    forbid      [{type, value}]           the entities it must not hold at the end
    kinds       the types the plan speaks of (the check scores these types)
    ways        the ways of mention the plan uses, sorted

    `steps`, `expect`, `forbid` and `kinds` are the case format of `agent/tests/eval/memory.json`; a case
    is a plan with `text` in each message (`messages` of a step are the texts) and its plan-only fields
    dropped. The expected memory is the plan: it is built from the world, never read back from a text.

    Mention (what one message supports):
        entity    id of the entity in `entities`
        type, value
        mode      how the message mentions it:
                    plain      the full name stands in the text (for a ticket, its id)
                    short      only a short form stands in the text (an earlier message named it plainly)
                    ticket_id  only a ticket id stands in the text; the profile links the id to the entity
                    request    only a request that names a piece of work stands in the text; the profile
                               links the work to the entity
                    context    no name at all: a ticket of a tracker project or a part of an entity (a
                               service, a repository, a deployment, a meeting, a course, a design file)
                               stands in the text; the profile links it to the entity
        surface   the exact text the message must hold for this mention (null when only `states` apply)
        avoid     texts the message must not hold (the names an implied entity must not be called by)
        states    facts the message must state (a deadline, the teams, the goal, ...)

    Distractors are plans whose entity must not become a project, or must become what it is:
    product_with_project_like_name (expect a product, forbid a project of the same name),
    product_and_project (one name, both types expected), routine_work and one_off_task (expect nothing,
    forbid a project; `kinds` says the type `project` is scored).
"""

import argparse
import json
import random
import sys
from collections import Counter
from pathlib import Path

FORMAT = "memory-plan/1"
TYPES = (
    "project", "product", "activity", "ticket", "person", "team", "customer", "competitor", "commitment",
)
WAYS = ("plain", "short", "ticket_id", "request", "context")
PERSONA_DIR = Path(__file__).resolve().parent / "personas"

MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November")
DAYS = ("Monday", "Tuesday", "Wednesday", "Thursday", "Friday")
STAGES = ("discovery", "pilot", "build", "rollout", "handover", "launch")

# Syllables are made of these. Three syllables or more make a token that is not a word.
ONSETS = ("b", "d", "f", "g", "k", "l", "m", "n", "p", "r", "s", "t", "v", "z", "kr", "dr", "tr", "vl", "zh", "sk")
VOWELS = ("a", "e", "i", "o", "u")
CODAS = ("", "", "n", "r", "l", "x", "k", "m")
CLOSED = tuple(c for c in CODAS if c)
CLUSTERS = tuple(o for o in ONSETS if len(o) == 2)

# Words and company names a generated name must never contain. Not a dictionary: the test holds a
# bigger list and the machine's own word list when there is one.
COMMON = frozenset(
    """
    able about account active agent alpha anchor apple arrow atlas aurora beacon bridge bright brightloom
    bloom cloud coast comet core cosmos crest delta dream eagle earth ember falcon field flame forest
    gate giant globe grove harbor hawk helix horizon island jade kite lake lantern leaf light lotus
    maple meadow mirror moon north nova oak ocean olive orbit orchard orion pearl pilot pine pixel
    planet polar prism pulse quartz radar raven ridge river rocket sage signal silver sky solar spark
    spring star stone storm summit sun swift terra thunder tiger tower trail unity valley vector
    velvet vertex vista wave willow wind wolf zenith zephyr amazon google apple meta oracle slack
    stripe notion linear figma github gitlab jira asana trello intercom zendesk hubspot salesforce
    shopify twilio datadog snowflake mongo redis kafka docker nginx apache ubuntu fedora android
    link base mail post cart bank trade market shop store office studio labs works systems software
    group holdings partners quick smart clever happy simple blue green gold iron wood mountain shadow
    fire water south east west loom nine node silo demo lima dude giga babe fika mega nano alfa beta
    gamma sigma omega delta zeta kilo mono duplo solo video radio piano hero zero nova
    fortran ventral tantrum bertram beltran gendron landrum meldrum sandrin samtron voltron
    bank band fort land mind fund lord mars part park drum tram trim skin
    """.split()
)

PERSONA_KEYS = {
    "name", "roles", "labels", "counts", "tracker", "parts", "request_types", "tools", "styles",
    "folders", "teams", "vocabulary",
}


def load_personas(directory=PERSONA_DIR):
    """The personas, by name, from their files."""
    personas = {}
    for path in sorted(Path(directory).glob("*.json")):
        persona = json.loads(path.read_text(encoding="utf-8"))
        missing = PERSONA_KEYS - set(persona)
        if missing or persona["name"] != path.stem:
            raise ValueError(f"{path.name}: not a persona (missing {sorted(missing)})")
        personas[persona["name"]] = persona
    if not personas:
        raise ValueError(f"no persona file in {directory}")
    return personas


def _syllable(rng):
    return rng.choice(ONSETS) + rng.choice(VOWELS) + rng.choice(CODAS)


def _is_safe(token):
    low = token.lower()
    return low not in COMMON and not any(w in low for w in COMMON if len(w) >= 4)


class Namer:
    """Makes names no one has: syllables, three at least, never a common word, never one twice."""

    def __init__(self, rng):
        self.rng = rng
        self.used = set()

    def token(self, syllables=3):
        while True:
            # The first two syllables are the short form. A closed syllable, then one that starts with a
            # consonant cluster and is closed too ("Dankrim"), seldom spells a word; the few that do, and
            # the ones that hold a word, a surname or a brand, are in COMMON and refused.
            first = self.rng.choice(ONSETS) + self.rng.choice(VOWELS) + self.rng.choice(CLOSED)
            second = self.rng.choice(CLUSTERS) + self.rng.choice(VOWELS) + self.rng.choice(CLOSED)
            parts = [first, second] + [_syllable(self.rng) for _ in range(syllables - 2)]
            word = "".join(parts)
            if word in self.used or not _is_safe(word):
                continue
            short = "".join(parts[:2])
            if short in self.used or not _is_safe(short):
                continue
            self.used.update((word, short))
            return word.capitalize(), short.capitalize()

    def key(self):
        while True:
            key = "".join(self.rng.choice("BCDFGHJKLMNPQRSTVWXZ") for _ in range(3))
            if key not in self.used:
                self.used.add(key)
                return key


def _date(rng):
    return f"{rng.randint(1, 28)} {rng.choice(MONTHS)}"


def _count(rng, persona, kind):
    low, high = persona["counts"].get(kind, [0, 0])
    return rng.randint(low, high)


def make_world(seed, index, persona):
    """The world of one person of a persona: a plain dict, the same for the same seed, index and persona."""
    rng = random.Random(f"memory-world:{seed}:{persona['name']}:{index}")
    vocab = persona["vocabulary"]
    namer = Namer(rng)
    counters = Counter()
    entities = []

    def add(kind, value, short="", facts=None, details=None, trait="", extra=None):
        counters[kind] += 1
        entity = {
            "id": f"{kind}-{counters[kind]}", "type": kind, "value": value, "short": short,
            "facts": facts or {}, "details": details or [], "trait": trait,
        }
        entity.update(extra or {})
        entities.append(entity)
        return entity

    def project_facts(teams):
        deadline = _date(rng)
        picked = sorted(rng.sample(range(len(STAGES)), rng.randint(2, 3)))
        return {
            "goal": rng.choice(vocab["goals"]), "deadline": deadline, "teams": teams,
            "stages": [STAGES[i] for i in picked], "regular": rng.choice(vocab["regular"]),
        }

    teams = rng.sample(persona["teams"], max(2, min(_count(rng, persona, "team"), len(persona["teams"]))))
    for team in teams:
        add("team", team)

    products = []
    for _ in range(_count(rng, persona, "product")):
        core, short = namer.token()
        products.append(add("product", core, short))

    for _ in range(_count(rng, persona, "project")):
        core, short = namer.token()
        facts = project_facts(rng.sample(teams, rng.randint(2, min(3, len(teams)))))
        add(
            "project", f"{core} {rng.choice(vocab['project_words'])}", short,
            facts=facts, details=[facts["deadline"]], trait="project",
        )

    for _ in range(_count(rng, persona, "person")):
        first, short = namer.token()
        last, _ = namer.token()
        team = rng.choice(teams)
        add("person", f"{first} {last}", short=first, facts={"team": team}, details=[team])
    for kind, suffixes in (("customer", "customer_suffixes"), ("competitor", "competitor_suffixes")):
        for _ in range(_count(rng, persona, kind)):
            core, short = namer.token()
            add(kind, f"{core} {rng.choice(vocab[suffixes])}", short)
    count = min(_count(rng, persona, "activity"), len(vocab["activities"]))
    for name, cadence in rng.sample(vocab["activities"], count):
        add("activity", name, facts={"cadence": cadence}, details=[cadence.replace("every ", "")])
    for _ in range(_count(rng, persona, "commitment")):
        for _attempt in range(50):  # two identical promises are one: draw again
            due = rng.choice(DAYS)
            team = rng.choice(teams)
            value = vocab["commitment_shape"].format(
                verb=rng.choice(vocab["verbs"]), doc=rng.choice(vocab["docs"]), team=team, due=due
            )
            if not any(e["type"] == "commitment" and e["value"] == value for e in entities):
                break
        add("commitment", value, facts={"due": due, "team": team}, details=[due])

    trackers = []
    if persona["tracker"]:
        for product in products:
            key = namer.key()
            trackers.append({"key": key, "product": product["id"]})
            add(
                "ticket", f"{key}-{rng.randint(100, 9999)}",
                facts={"title": rng.choice(vocab["ticket_titles"]), "tracker": key},
                extra={"product": product["id"]},
            )

    parts = []
    for group in persona["parts"]:
        for parent in [e for e in entities if e["type"] == group["parent"]]:
            low, high = group["per_parent"]
            for _ in range(rng.randint(low, high)):
                core, _ = namer.token()
                kind = rng.choice(group["kinds"])
                parts.append({
                    "value": group["shape"].format(core=core.lower(), kind=kind),
                    "kind": kind, "parent": parent["id"],
                })

    # One piece of work for each entity a request can name, named in the profile only.
    targets = [e for e in entities if e["type"] in persona["request_types"]]
    work_names = rng.sample(vocab["work"], min(len(vocab["work"]), len(targets)))
    work = [{"value": w, "of": e["id"]} for w, e in zip(work_names, targets)]

    # Distractors: what looks like a project and is not (and one name that is both).
    core, short = namer.token()
    like = add("product", f"{core} {rng.choice(vocab['project_words'])}", short, trait="distractor")
    core, short = namer.token()
    both_product = add("product", core, short, trait="distractor")
    facts = project_facts(rng.sample(teams, 2))
    facts["stages"] = ["pilot", "rollout"]
    both_project = add("project", core, short, facts=facts, details=[facts["deadline"]], trait="project")
    routine_name, routine_cadence = rng.choice(vocab["routines"])
    routine = add("activity", routine_name, facts={"cadence": routine_cadence}, trait="distractor")
    one_off = add("activity", rng.choice(vocab["one_offs"]), trait="distractor", facts={"one_off": True})

    return {
        "seed": seed, "index": index, "persona": persona["name"], "role": rng.choice(persona["roles"]),
        "teams": teams, "entities": entities, "trackers": trackers, "parts": parts, "work": work,
        "distractors": [
            {"kind": "product_with_project_like_name", "entities": [like["id"]]},
            {"kind": "product_and_project", "entities": [both_product["id"], both_project["id"]]},
            {"kind": "routine_work", "entities": [routine["id"]]},
            {"kind": "one_off_task", "entities": [one_off["id"]]},
        ],
    }


# ---- plans -------------------------------------------------------------------------------------


class Planner:
    """Plans the sequences of one world."""

    def __init__(self, world, persona):
        self.world = world
        self.persona = persona
        self.rng = random.Random(f"memory-plans:{world['seed']}:{world['persona']}:{world['index']}")
        self.by_id = {e["id"]: e for e in world["entities"]}
        self.counts = Counter()

    def label(self, kind):
        return self.persona["labels"].get(kind, kind)

    def _entities(self, kind, trait=None):
        return [
            e for e in self.world["entities"]
            if e["type"] == kind and (trait is None or e["trait"] == trait)
        ]

    def _pool(self, kind):
        return self._entities(kind, "project" if kind == "project" else "")

    def _plan(self, recipe, steps, expect, forbid=(), profile_entities=(), links=(), used=()):
        self.counts[recipe] += 1
        ids = list(dict.fromkeys(used))
        mentions = [m for s in steps for msg in s["messages"] for m in msg["mentions"]]
        kinds = sorted({e["type"] for e in [*expect, *forbid]})
        w = self.world
        return {
            "format": FORMAT,
            "id": f"s{w['seed']}-{w['persona']}-w{w['index']}-{recipe}-{self.counts[recipe]}",
            "recipe": recipe, "seed": w["seed"], "world": w["index"],
            "persona": w["persona"], "role": w["role"],
            "tool": self.rng.choice(self.persona["tools"]), "style": self.rng.choice(self.persona["styles"]),
            "folder": self.rng.choice(self.persona["folders"]),
            "profile": {
                "role": w["role"],
                "entities": [{"type": t, "value": v} for t, v in profile_entities],
                "links": list(links),
            },
            "entities": [self.by_id[i] for i in ids],
            "steps": steps,
            "expect": list(expect), "forbid": list(forbid), "kinds": kinds,
            "ways": sorted({m["mode"] for m in mentions}),
        }

    @staticmethod
    def _mention(entity, mode, surface, states=(), avoid=()):
        return {
            "entity": entity["id"], "type": entity["type"], "value": entity["value"], "mode": mode,
            "surface": surface, "avoid": list(avoid), "states": list(states),
        }

    @staticmethod
    def _expect(entity, details=None):
        return {
            "type": entity["type"], "value": entity["value"],
            "details": list(entity["details"] if details is None else details),
        }

    @staticmethod
    def _step(*messages):
        return {"messages": [{"task": t, "mentions": m} for t, m in messages]}

    # How each type is stated plainly: the facts the message must carry.
    @staticmethod
    def _states(entity):
        f = entity["facts"]
        kind = entity["type"]
        if kind == "project":
            return [
                f"goal: {f['goal']}", f"deadline: {f['deadline']}", f"teams: {' and '.join(f['teams'])}",
                f"stages: {', '.join(f['stages'])}", f"regular work: {f['regular']}",
            ]
        if kind == "activity":
            return [f"cadence: {f['cadence']}"]
        if kind == "commitment":
            return [f"promise: {entity['value']}"]
        if kind == "person":
            return [f"team: {f['team']}"]
        if kind == "ticket":
            return [f"title: {f['title']}"]
        return []

    def plain(self, entity):
        surface = None if entity["type"] == "commitment" else entity["value"]
        mention = self._mention(entity, "plain", surface, self._states(entity))
        step = self._step((f"asks for help with the {self.label(entity['type'])}", [mention]))
        return self._plan(f"plain-{entity['type']}", [step], [self._expect(entity)], used=[entity["id"]])

    def short_form(self, entity):
        first = self._mention(entity, "plain", entity["value"], self._states(entity))
        second = self._mention(entity, "short", entity["short"])
        label = self.label(entity["type"])
        steps = [
            self._step((f"starts work on the {label}", [first])),
            self._step((f"comes back to the {label} and asks for the next step", [second])),
        ]
        return self._plan(f"short-form-{entity['type']}", steps, [self._expect(entity)], used=[entity["id"]])

    def ticket_id_project(self, project, ticket):
        mention = self._mention(project, "ticket_id", ticket["value"], avoid=[project["value"], project["short"]])
        ticket_mention = self._mention(ticket, "plain", ticket["value"], self._states(ticket))
        task = "asks what is left on a ticket that is the umbrella of a project"
        step = self._step((task, [mention, ticket_mention]))
        link = {
            "from": {"kind": "ticket", "value": ticket["value"]},
            "to": {"type": "project", "value": project["value"]}, "relation": "is the umbrella of",
        }
        return self._plan(
            "ticket-id-project", [step],
            [self._expect(project, []), self._expect(ticket, [project["value"]])],
            profile_entities=[("project", project["value"])], links=[link],
            used=[project["id"], ticket["id"]],
        )

    def request(self, entity):
        work = next(w for w in self.world["work"] if w["of"] == entity["id"])
        mention = self._mention(entity, "request", work["value"], avoid=[entity["value"], entity["short"]])
        step = self._step((f"asks for a checklist for the {work['value']}", [mention]))
        link = {
            "from": {"kind": "work", "value": work["value"]},
            "to": {"type": entity["type"], "value": entity["value"]}, "relation": "is a piece of work of",
        }
        return self._plan(
            f"request-{entity['type']}", [step],
            [self._expect(entity, [work["value"]])],
            forbid=[{"type": entity["type"], "value": work["value"]}],
            profile_entities=[(entity["type"], entity["value"])], links=[link], used=[entity["id"]],
        )

    # The hard shapes of a short request for an artifact: the project is named by one word of its name, by
    # its full name with nothing said about it, or only by a piece of its work, beside a product it uses.
    def _artifact(self):
        return self.rng.choice(self.persona["vocabulary"]["artifacts"])

    def _beside(self, project):
        """A product of the world, other than the distractors, that the work of `project` can use."""
        pool = [e for e in self._entities("product") if e["trait"] != "distractor"]
        return self.rng.choice(pool) if pool else None

    def partial_name_project(self, project):
        core = project["value"].split()[0]
        states = [f"teams: {' and '.join(project['facts']['teams'])}"]
        mention = self._mention(project, "short", core, states, avoid=[project["value"]])
        artifact = self._artifact()
        step = self._step((f"asks for {artifact} for the work, calling it by one word only, saying no goal and no date", [mention]))
        return self._plan(
            "partial-name-project", [step], [self._expect(project, [])],
            forbid=[{"type": "product", "value": core}], used=[project["id"]],
        )

    def passing_name_project(self, project, product):
        facts = project["facts"]
        states = [f"teams: {' and '.join(facts['teams'])}"]
        mentions = [
            self._mention(project, "plain", project["value"], states),
            self._mention(product, "plain", product["value"], ["the work uses it, nothing more is said about it"]),
        ]
        artifact = self._artifact()
        step = self._step((f"asks for {artifact} for the work, in one short request, saying no goal and no date", mentions))
        return self._plan(
            "passing-name-project", [step], [self._expect(project, []), self._expect(product, [])],
            forbid=[{"type": "product", "value": project["value"]}],
            used=[project["id"], product["id"]],
        )

    def passing_work_project(self, project, product):
        work = next(w for w in self.world["work"] if w["of"] == project["id"])
        mentions = [
            self._mention(project, "request", work["value"], avoid=[project["value"], project["short"]]),
            self._mention(product, "plain", product["value"], ["the work uses it, nothing more is said about it"]),
        ]
        artifact = self._artifact()
        step = self._step((f"asks for {artifact} for the {work['value']}, in one short request, next to a product it uses", mentions))
        link = {
            "from": {"kind": "work", "value": work["value"]},
            "to": {"type": "project", "value": project["value"]}, "relation": "is a piece of work of",
        }
        return self._plan(
            "passing-work-project", [step], [self._expect(project, [work["value"]]), self._expect(product, [])],
            forbid=[{"type": "product", "value": work["value"]}, {"type": "project", "value": product["value"]}],
            profile_entities=[("project", project["value"])], links=[link],
            used=[project["id"], product["id"]],
        )

    # The other side of a meeting or a handoff that is not a team: a customer or one person, named in one
    # short request. It is the control of the team shape: the planner must keep the kind the text gives.
    def passing_other_side(self, entity):
        label = self.label(entity["type"])
        task = self.rng.choice([
            f"asks for an agenda for a meeting with the {label}, in one short request",
            f"asks for a handoff note for the {label}, in one short request",
            f"asks for talking points for a call with the {label}, in one short request",
        ])
        mention = self._mention(entity, "plain", entity["value"], ["nothing more is said about it"])
        step = self._step((task, [mention]))
        return self._plan(
            "passing-other-side", [step], [self._expect(entity, [])],
            forbid=[{"type": "team", "value": entity["value"]}], used=[entity["id"]],
        )

    def context_ticket(self, ticket):
        product = self.by_id[ticket["product"]]
        key = ticket["facts"]["tracker"]
        ticket_mention = self._mention(ticket, "plain", ticket["value"], self._states(ticket))
        product_mention = self._mention(
            product, "context", ticket["value"], avoid=[product["value"], product["short"]]
        )
        task = "works on a ticket of a tracker project and never says the product"
        step = self._step((task, [ticket_mention, product_mention]))
        link = {
            "from": {"kind": "tracker_key", "value": key},
            "to": {"type": "product", "value": product["value"]}, "relation": "tracks the product",
        }
        return self._plan(
            "context-tracker-ticket", [step],
            [self._expect(ticket, [product["value"]]), self._expect(product, [ticket["value"]])],
            forbid=[{"type": "product", "value": key}, {"type": "project", "value": key}],
            profile_entities=[("product", product["value"])], links=[link],
            used=[ticket["id"], product["id"]],
        )

    def context_part(self, part):
        parent = self.by_id[part["parent"]]
        mention = self._mention(parent, "context", part["value"], avoid=[parent["value"], parent["short"]])
        step = self._step((f"asks for a change to the {part['value']}", [mention]))
        link = {
            "from": {"kind": "part", "value": part["value"]},
            "to": {"type": parent["type"], "value": parent["value"]}, "relation": f"is a {part['kind']} of",
        }
        kinds = list(dict.fromkeys([parent["type"], "project"]))
        return self._plan(
            "context-part", [step], [self._expect(parent, [part["value"]])],
            forbid=[{"type": k, "value": part["value"]} for k in kinds],
            profile_entities=[(parent["type"], parent["value"])], links=[link], used=[parent["id"]],
        )

    def mixed(self, picks):
        mentions = [
            self._mention(e, "plain", None if e["type"] == "commitment" else e["value"], self._states(e))
            for e in picks
        ]
        step = self._step(("briefs a colleague on several things at once", mentions))
        return self._plan("mixed", [step], [self._expect(e) for e in picks], used=[e["id"] for e in picks])

    def distractor(self, kind):
        entities = next(d["entities"] for d in self.world["distractors"] if d["kind"] == kind)
        found = [self.by_id[i] for i in entities]
        if kind == "product_with_project_like_name":
            (product,) = found
            mention = self._mention(
                product, "plain", product["value"],
                ["a product used every day, with no goal and no deadline"],
            )
            step = self._step((f"reports a problem in the {self.label('product')}", [mention]))
            return self._plan(
                kind, [step], [self._expect(product)],
                forbid=[{"type": "project", "value": product["value"]}], used=[product["id"]],
            )
        if kind == "product_and_project":
            product, project = found
            mentions = [
                self._mention(product, "plain", product["value"], ["it is a product"]),
                self._mention(project, "plain", product["value"], self._states(project)),
            ]
            step = self._step(("says a product is also a project now and asks for a plan", mentions))
            return self._plan(
                kind, [step], [self._expect(product), self._expect(project)],
                used=[product["id"], project["id"]],
            )
        (thing,) = found
        cadence = thing["facts"].get("cadence")
        states = [f"cadence: {cadence}"] if cadence else ["done once, asked once"]
        mention = self._mention(thing, "plain", thing["value"], states)
        task = "asks for the routine to be done again" if kind == "routine_work" else "asks for a small job"
        step = self._step((task, [mention]))
        return self._plan(
            kind, [step], [], forbid=[{"type": "project", "value": thing["value"]}], used=[thing["id"]]
        )

    def all_plans(self):
        plans = []
        pick = self.rng.choice
        # Plainly named: one plan for each type the world holds.
        for kind in TYPES:
            if self._pool(kind):
                plans.append(self.plain(pick(self._pool(kind))))
        # A short form, after a plain mention.
        for kind in ("project", "product", "person", "customer", "competitor"):
            pool = [e for e in self._pool(kind) if e["short"]]
            if pool:
                plans.append(self.short_form(pick(pool)))
        # Only a ticket id.
        projects, tickets = self._pool("project"), self._entities("ticket")
        if projects and tickets:
            plans.append(self.ticket_id_project(pick(projects), pick(tickets)))
        # A request that names a piece of work.
        worked = {w["of"] for w in self.world["work"]}
        for kind in self.persona["request_types"]:
            pool = [e for e in self._pool(kind) if e["id"] in worked]
            if pool:
                plans.append(self.request(pick(pool)))
        # Implied by context: a ticket of a tracker project, a part of an entity.
        if tickets:
            plans.append(self.context_ticket(pick(tickets)))
        by_parent_type = {}
        for part in self.world["parts"]:
            by_parent_type.setdefault(self.by_id[part["parent"]]["type"], []).append(part)
        for parent_type in sorted(by_parent_type):
            plans.append(self.context_part(pick(by_parent_type[parent_type])))
        # Several things at once.
        picks = [pick(self._pool(k)) for k in ("project", "customer", "person", "product") if self._pool(k)]
        if len(picks) >= 2:
            plans.append(self.mixed(picks[:3]))
        for d in self.world["distractors"]:
            plans.append(self.distractor(d["kind"]))
        # The hard shapes of a short request for an artifact.
        worked_projects = [e for e in self._pool("project") if e["id"] in worked]
        if worked_projects and self._entities("product"):
            partial = [e for e in self._pool("project") if len(e["value"].split()) > 1]
            if partial:
                plans.append(self.partial_name_project(pick(partial)))
            plans.append(self.passing_name_project(pick(self._pool("project")), self._beside(None)))
            plans.append(self.passing_work_project(pick(worked_projects), self._beside(None)))
        # The other side of a meeting or a handoff that is not a team.
        for kind in ("customer", "person"):
            if self._pool(kind):
                plans.append(self.passing_other_side(pick(self._pool(kind))))
        return plans


def make_plans(world, persona):
    """Every plan of one world, in a fixed order."""
    return Planner(world, persona).all_plans()


def generate(seed, worlds=1, personas=None):
    """(worlds, plans) of `worlds` persons for each persona, from one seed."""
    personas = personas or load_personas()
    made, plans = [], []
    for name in sorted(personas):
        for i in range(worlds):
            world = make_world(seed, i, personas[name])
            made.append(world)
            plans.extend(make_plans(world, personas[name]))
    return made, plans


def main(argv):
    parser = argparse.ArgumentParser(description="Invents worlds of personas and plans the mentions of their entities.")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--persona", default="all", help="a persona name, or all")
    parser.add_argument("--worlds", type=int, default=1, help="worlds for each persona")
    parser.add_argument("--sample", type=int, default=2, help="plans to print for each persona")
    parser.add_argument("--out", help="write every plan to this file")
    parser.add_argument("--worlds-out", help="write every world to this file")
    args = parser.parse_args(argv[1:])
    if args.worlds < 1 or args.sample < 0:
        parser.error("--worlds must be 1 or more and --sample 0 or more")
    personas = load_personas()
    if args.persona != "all":
        if args.persona not in personas:
            parser.error(f"unknown persona {args.persona!r}; known: {', '.join(sorted(personas))}")
        personas = {args.persona: personas[args.persona]}
    worlds, plans = generate(args.seed, args.worlds, personas)
    for path, data in ((args.out, plans), (args.worlds_out, worlds)):
        if path:
            with open(path, "w", encoding="utf-8") as f:
                json.dump(data, f, ensure_ascii=False, indent=2)
                f.write("\n")
    for name in sorted(personas):
        own = [p for p in plans if p["persona"] == name]
        rng = random.Random(f"memory-sample:{args.seed}:{name}")
        for plan in rng.sample(own, min(args.sample, len(own))):
            print(json.dumps(plan, ensure_ascii=False, indent=2))
    kinds = Counter(e["type"] for p in plans for e in p["expect"])
    ways = Counter(w for p in plans for w in p["ways"])
    by_persona = Counter(p["persona"] for p in plans)
    print(
        f"{len(plans)} plans from {len(worlds)} world(s) of seed {args.seed}; by persona: {dict(sorted(by_persona.items()))}; "
        f"expected entities by type: {dict(sorted(kinds.items()))}; plans by way of mention: {dict(sorted(ways.items()))}",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
