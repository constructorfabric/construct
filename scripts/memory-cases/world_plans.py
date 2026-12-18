#!/usr/bin/env python3
"""Invents a person's world from a seed and plans where and how each entity is mentioned.

    python3 -I scripts/memory-cases/world_plans.py [--seed N] [--worlds K] [--sample 5] [--out PLANS.json] [--worlds-out WORLDS.json]

The same seed gives the same worlds and plans, byte for byte. Only the standard library is used. A run
prints `--sample` plans as JSON (5 by default) and a count of the plans by type and by way of mention;
`--out` writes every plan (a JSON list) and `--worlds-out` the worlds. A later step writes the messages
of each plan with a model, then checks that the planned sentences are in the text.

THE WORLD (one JSON object for each person; `make_world(seed, index)`)

    seed, index, role      who the person is (a role, never a name of a real person)
    teams                  the teams of the person's company (generic names)
    entities               every entity: {id, type, value, short, facts, details, trait}
    trackers               tracker projects: {key, product}  (a ticket KEY-123 belongs to the product)
    parts                  parts of products: {value, kind: service|repository, product}
    work                   named pieces of work: {value, of}  (`of` is an entity id)
    distractors            {kind, entities}: product_with_project_like_name, product_and_project,
                           routine_work, one_off_task (see below)

    Entity types: project, product, activity, ticket, person, team, customer, competitor, commitment.
    `trait` is "project" for the projects that are projects by the definition of the story (a goal,
    a deadline, people from more than one team, several stages, regular work: all are in `facts`), and
    "distractor" for the ones that are not. `short` is the short form of a name ("" when it has none).
    The names of projects, products, customers, competitors, people and the parts of products are invented
    from syllables and checked against a list of common words and company names, so they cannot be real.

THE PLAN (one JSON object for each sequence of messages; the format `memory-plan/1`)

    format      "memory-plan/1"
    id          "s<seed>-w<world>-<recipe>-<n>"
    recipe      what the plan tests: plain-<type>, short-form-<type>, ticket-id-project, request-<type>,
                context-tracker-ticket, context-part, mixed, product-with-project-like-name,
                product-and-project, routine-work, one-off-task
    seed, world, role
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
                    context    no name at all: a ticket of a tracker project or a part of a product (a
                               service, a repository) stands in the text; the profile links it to the entity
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

FORMAT = "memory-plan/1"
TYPES = (
    "project", "product", "activity", "ticket", "person", "team", "customer", "competitor", "commitment",
)
WAYS = ("plain", "short", "ticket_id", "request", "context")

ROLES = (
    "product manager", "engineering manager", "support lead", "data analyst", "designer",
    "operations manager", "solutions architect",
)
TEAMS = ("Finance", "Support", "Marketing", "Engineering", "Legal", "Sales", "Security", "Operations")
FOLDERS = ("/home/eval/workspace", "/home/eval/notes", "/home/eval/work", "/home/eval/second-brain")
MONTHS = ("January", "February", "March", "April", "May", "June", "July", "September", "October", "November")
DAYS = ("Monday", "Tuesday", "Wednesday", "Thursday", "Friday")
STAGES = ("discovery", "pilot", "build", "rollout", "handover", "launch")
GOALS = (
    "replace the old import flow", "bring the partner portal to every region",
    "cut the support backlog in half", "launch self-service onboarding",
    "move every account to the new engine", "give every team one reporting tool",
)
REGULAR = ("a weekly status review", "a fortnightly demo for the stakeholders", "a weekly planning session")
PROJECT_WORDS = ("migration", "rollout", "pilot", "relaunch", "study")
ACTIVITIES = (
    ("Architecture review", "every Tuesday"), ("Backlog grooming", "every Thursday"),
    ("Release notes", "every second Friday"), ("Customer call prep", "every Monday"),
    ("Incident review", "every Wednesday"), ("Roadmap sync", "every Monday"),
)
ROUTINES = (
    ("Keeping the shared knowledge base up to date", "every week"),
    ("Weekly sales report", "every Monday"), ("Updating the onboarding checklist", "every month"),
)
ONE_OFFS = (
    "Rename the exported files with a small script", "Fix the typo on the pricing page",
    "Convert the old slides to the new template",
)
DOCS = ("pricing sheet", "release summary", "audit checklist", "budget draft", "onboarding guide")
VERBS = ("Send", "Review", "Prepare", "Share")
TICKET_TITLES = (
    "export fails for large accounts", "login page loses the session", "report totals do not add up",
    "search is slow for long queries", "email digest repeats items",
)
WORK = (
    "invoice export", "tenant import", "access report", "billing sync", "onboarding emails",
    "audit trail", "partner API", "usage dashboard",
)
PART_KINDS = ("service", "repository")
CUSTOMER_SUFFIXES = ("Group", "Holdings", "Partners")
COMPETITOR_SUFFIXES = ("Systems", "Cloud", "Software")

# Syllables are made of these. Three syllables or more make a token that is not a word.
ONSETS = ("b", "d", "f", "g", "k", "l", "m", "n", "p", "r", "s", "t", "v", "z", "kr", "dr", "tr", "vl", "zh", "sk")
VOWELS = ("a", "e", "i", "o", "u")
CODAS = ("", "", "n", "r", "l", "x", "k", "m")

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
    """.split()
)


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
            parts = [_syllable(self.rng) for _ in range(syllables)]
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


def make_world(seed, index):
    """The world of one person: a plain dict, the same for the same seed and index."""
    rng = random.Random(f"memory-world:{seed}:{index}")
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

    teams = rng.sample(TEAMS, 4)
    for team in teams:
        add("team", team)

    products = []
    for _ in range(3):
        core, short = namer.token()
        products.append(add("product", core, short))

    trackers, parts = [], []
    for product in products:
        trackers.append({"key": namer.key(), "product": product["id"]})
        for kind in rng.sample(PART_KINDS, rng.randint(1, 2)):
            core, _ = namer.token()
            parts.append({"value": f"{core.lower()}-{kind}", "kind": kind, "product": product["id"]})

    projects = []
    for _ in range(3):
        core, short = namer.token()
        project_teams = rng.sample(teams, rng.randint(2, 3))
        picked = sorted(rng.sample(range(len(STAGES)), rng.randint(2, 3)))
        stages = [STAGES[i] for i in picked]
        deadline = _date(rng)
        projects.append(add(
            "project", f"{core} {rng.choice(PROJECT_WORDS)}", short,
            facts={
                "goal": rng.choice(GOALS), "deadline": deadline, "teams": project_teams,
                "stages": stages, "regular": rng.choice(REGULAR),
            },
            details=[deadline], trait="project",
        ))

    for _ in range(2):
        first, short = namer.token()
        last, _ = namer.token()
        add("person", f"{first} {last}", short=first, facts={"team": rng.choice(teams)}, details=[])
        entities[-1]["details"] = [entities[-1]["facts"]["team"]]
    for _ in range(2):
        core, short = namer.token()
        add("customer", f"{core} {rng.choice(CUSTOMER_SUFFIXES)}", short)
    for _ in range(2):
        core, short = namer.token()
        add("competitor", f"{core} {rng.choice(COMPETITOR_SUFFIXES)}", short)
    for name, cadence in rng.sample(ACTIVITIES, 3):
        add("activity", name, facts={"cadence": cadence}, details=[cadence.replace("every ", "")])
    for tracker in trackers:
        add(
            "ticket", f"{tracker['key']}-{rng.randint(100, 9999)}",
            facts={"title": rng.choice(TICKET_TITLES), "tracker": tracker["key"]},
            extra={"product": tracker["product"]},
        )
    for _ in range(3):
        due = rng.choice(DAYS)
        team = rng.choice(teams)
        doc = rng.choice(DOCS)
        add(
            "commitment", f"{rng.choice(VERBS)} the {doc} to {team} by {due}",
            facts={"due": due, "team": team}, details=[due],
        )

    # One piece of work for each project and each product, named in the profile only.
    work_names = rng.sample(WORK, len(projects) + len(products))
    work = [{"value": w, "of": e["id"]} for w, e in zip(work_names, projects + products)]

    # Distractors: what looks like a project and is not (and one name that is both).
    core, short = namer.token()
    like = add("product", f"{core} {rng.choice(PROJECT_WORDS)}", short, trait="distractor")
    core, short = namer.token()
    both_product = add("product", core, short, trait="distractor")
    both_project = add(
        "project", core, short, trait="project",
        facts={
            "goal": rng.choice(GOALS), "deadline": _date(rng), "teams": rng.sample(teams, 2),
            "stages": ["pilot", "rollout"], "regular": rng.choice(REGULAR),
        },
    )
    both_project["details"] = [both_project["facts"]["deadline"]]
    routine_name, routine_cadence = rng.choice(ROUTINES)
    routine = add("activity", routine_name, facts={"cadence": routine_cadence}, trait="distractor")
    one_off = add("activity", rng.choice(ONE_OFFS), trait="distractor", facts={"one_off": True})

    return {
        "seed": seed, "index": index, "role": rng.choice(ROLES), "teams": teams,
        "entities": entities, "trackers": trackers, "parts": parts, "work": work,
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

    def __init__(self, world):
        self.world = world
        self.rng = random.Random(f"memory-plans:{world['seed']}:{world['index']}")
        self.by_id = {e["id"]: e for e in world["entities"]}
        self.counts = Counter()

    def _entities(self, kind, trait=None):
        return [
            e for e in self.world["entities"]
            if e["type"] == kind and (trait is None or e["trait"] == trait)
        ]

    def _tracker_key(self, product_id):
        return next(t["key"] for t in self.world["trackers"] if t["product"] == product_id)

    def _plan(self, recipe, steps, expect, forbid=(), profile_entities=(), links=(), used=()):
        self.counts[recipe] += 1
        ids = list(dict.fromkeys(list(used)))
        wanted = [*expect, *forbid]
        mentions = [m for s in steps for msg in s["messages"] for m in msg["mentions"]]
        kinds = sorted({e["type"] for e in wanted})
        return {
            "format": FORMAT,
            "id": f"s{self.world['seed']}-w{self.world['index']}-{recipe}-{self.counts[recipe]}",
            "recipe": recipe, "seed": self.world["seed"], "world": self.world["index"],
            "role": self.world["role"], "folder": self.rng.choice(FOLDERS),
            "profile": {
                "role": self.world["role"],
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
    def _states(self, entity):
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
        step = self._step((f"asks for help with the {entity['type']}", [mention]))
        return self._plan(
            f"plain-{entity['type']}", [step], [self._expect(entity)], used=[entity["id"]]
        )

    def short_form(self, entity):
        first = self._mention(entity, "plain", entity["value"], self._states(entity))
        second = self._mention(entity, "short", entity["short"])
        steps = [
            self._step((f"starts work on the {entity['type']}", [first])),
            self._step((f"comes back to the {entity['type']} and asks for the next step", [second])),
        ]
        return self._plan(
            f"short-form-{entity['type']}", steps, [self._expect(entity)], used=[entity["id"]]
        )

    def ticket_id_project(self, project, ticket):
        mention = self._mention(project, "ticket_id", ticket["value"], avoid=[project["value"], project["short"]])
        ticket_mention = self._mention(ticket, "plain", ticket["value"], self._states(ticket))
        step = self._step(("asks what is left on a ticket that is the umbrella of a project", [mention, ticket_mention]))
        link = {
            "from": {"kind": "ticket", "value": ticket["value"]},
            "to": {"type": "project", "value": project["value"]}, "relation": "is the umbrella of",
        }
        return self._plan(
            "ticket-id-project", [step],
            [self._expect(project), self._expect(ticket, [project["value"]])],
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

    def context_ticket(self, ticket):
        product = self.by_id[ticket["product"]]
        key = ticket["facts"]["tracker"]
        avoid = [product["value"], product["short"]]
        ticket_mention = self._mention(ticket, "plain", ticket["value"], self._states(ticket))
        product_mention = self._mention(product, "context", ticket["value"], avoid=avoid)
        step = self._step(("works on a ticket of a tracker project and never says the product", [ticket_mention, product_mention]))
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
        product = self.by_id[part["product"]]
        mention = {
            "entity": product["id"], "type": "product", "value": product["value"], "mode": "context",
            "surface": part["value"], "avoid": [product["value"], product["short"]], "states": [],
        }
        step = self._step((f"asks for a change to the {part['value']} {part['kind']}", [mention]))
        link = {
            "from": {"kind": "part", "value": part["value"]},
            "to": {"type": "product", "value": product["value"]}, "relation": f"is a {part['kind']} of",
        }
        return self._plan(
            "context-part", [step], [self._expect(product, [part["value"]])],
            forbid=[{"type": "product", "value": part["value"]}, {"type": "project", "value": part["value"]}],
            profile_entities=[("product", product["value"])], links=[link], used=[product["id"]],
        )

    def mixed(self):
        project = self._entities("project", "project")[0]
        customer = self._entities("customer")[0]
        person = self._entities("person")[0]
        mentions = [
            self._mention(project, "plain", project["value"], self._states(project)),
            self._mention(customer, "plain", customer["value"]),
            self._mention(person, "plain", person["value"], self._states(person)),
        ]
        step = self._step(("briefs a colleague on a project, a customer and the person who owns the contact", mentions))
        return self._plan(
            "mixed", [step], [self._expect(e) for e in (project, customer, person)],
            used=[project["id"], customer["id"], person["id"]],
        )

    def distractor(self, kind):
        entities = next(d["entities"] for d in self.world["distractors"] if d["kind"] == kind)
        found = [self.by_id[i] for i in entities]
        if kind == "product_with_project_like_name":
            (product,) = found
            mention = self._mention(
                product, "plain", product["value"],
                ["a product used every day by customers, with no goal and no deadline"],
            )
            step = self._step(("reports a bug in a product", [mention]))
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
                kind, [step], [self._expect(product), self._expect(project)], used=[product["id"], project["id"]]
            )
        (thing,) = found
        states = [f"cadence: {thing['facts']['cadence']}"] if "cadence" in thing["facts"] else ["done once, asked once"]
        mention = self._mention(thing, "plain", thing["value"], states)
        step = self._step(("asks for the routine to be done again" if kind == "routine_work" else "asks for a small job", [mention]))
        return self._plan(
            kind, [step], [], forbid=[{"type": "project", "value": thing["value"]}],
            used=[thing["id"]],
        )

    def all_plans(self):
        plans = []
        # Plainly named: one plan for each type, from the first entity of the type.
        for kind in TYPES:
            pool = self._entities(kind, "project" if kind == "project" else "")
            plans.append(self.plain(self.rng.choice(pool)))
        # A short form, after a plain mention.
        for kind in ("project", "product", "person", "customer", "competitor"):
            pool = self._entities(kind, "project" if kind == "project" else "")
            plans.append(self.short_form(self.rng.choice([e for e in pool if e["short"]])))
        # Only a ticket id.
        projects = self._entities("project", "project")
        tickets = self._entities("ticket")
        plans.append(self.ticket_id_project(self.rng.choice(projects), self.rng.choice(tickets)))
        # A request that names a piece of work.
        worked = {w["of"] for w in self.world["work"]}
        plans.append(self.request(self.rng.choice([p for p in projects if p["id"] in worked])))
        plans.append(self.request(self.rng.choice([p for p in self._entities("product", "") if p["id"] in worked])))
        # Implied by context.
        plans.append(self.context_ticket(self.rng.choice(tickets)))
        plans.append(self.context_part(self.rng.choice(self.world["parts"])))
        plans.append(self.mixed())
        for d in self.world["distractors"]:
            plans.append(self.distractor(d["kind"]))
        return plans


def make_plans(world):
    """Every plan of one world, in a fixed order."""
    return Planner(world).all_plans()


def generate(seed, worlds=1):
    """(worlds, plans) of `worlds` persons from one seed."""
    made = [make_world(seed, i) for i in range(worlds)]
    return made, [p for w in made for p in make_plans(w)]


def main(argv):
    parser = argparse.ArgumentParser(description="Invents worlds and plans the mentions of their entities.")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--worlds", type=int, default=1)
    parser.add_argument("--sample", type=int, default=5, help="plans to print")
    parser.add_argument("--out", help="write every plan to this file")
    parser.add_argument("--worlds-out", help="write every world to this file")
    args = parser.parse_args(argv[1:])
    if args.worlds < 1 or args.sample < 0:
        parser.error("--worlds must be 1 or more and --sample 0 or more")
    worlds, plans = generate(args.seed, args.worlds)
    for path, data in ((args.out, plans), (args.worlds_out, worlds)):
        if path:
            with open(path, "w", encoding="utf-8") as f:
                json.dump(data, f, ensure_ascii=False, indent=2)
                f.write("\n")
    rng = random.Random(f"memory-sample:{args.seed}")
    for plan in rng.sample(plans, min(args.sample, len(plans))):
        print(json.dumps(plan, ensure_ascii=False, indent=2))
    kinds = Counter(e["type"] for p in plans for e in p["expect"])
    ways = Counter(w for p in plans for w in p["ways"])
    print(
        f"{len(plans)} plans from {args.worlds} world(s) of seed {args.seed}; "
        f"expected entities by type: {dict(sorted(kinds.items()))}; plans by way of mention: {dict(sorted(ways.items()))}",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
