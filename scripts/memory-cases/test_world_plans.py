#!/usr/bin/env python3
"""Tests of the world and plan generator.

    python3 -I -m unittest discover -s scripts/memory-cases
"""

import io
import json
import os
import re
import subprocess
import sys
import unittest
from collections import Counter
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import world_plans as wp  # noqa: E402

# Common English words and well-known company names: a generated name is none of them, and holds none.
WORDS = set(
    """
    bright loom brightloom harbor atlas beacon orbit orchard maple river bridge cloud star sun moon north
    south east west red blue green silver gold iron stone wood field lake ocean forest mountain valley
    summit pilot rocket spark flame fire water earth wind storm thunder light shadow dream quick swift
    smart clever happy simple core base hub link net web mail post cart pay bank trade market shop store
    office studio labs works systems software cloud group holdings partners apple google amazon meta
    oracle microsoft slack stripe notion linear figma github gitlab jira asana trello intercom zendesk
    hubspot salesforce shopify twilio datadog snowflake mongo redis kafka docker nginx apache ubuntu
    anchor aurora comet delta eagle falcon grove helix horizon island jade kite lantern lotus meadow
    mirror nova olive orion pearl pixel planet polar prism pulse quartz radar raven ridge signal solar
    spring terra tiger tower trail unity vector velvet vertex vista wave willow wolf zenith zephyr
    """.split()
)
# A second list, written apart from the generator's: words that a short form of a name must never be
# (the first two syllables of a name are the short form), and the ones a reviewer found.
SHORT_WORDS = set(
    """
    nine node silo demo lima dude giga babe fika mega nano beta gamma sigma omega zeta kilo mono solo
    video radio piano hero zero nova sofa soda sumo tuba taxi tofu toga tuna unit user vase visa vita
    data dino diva dome dose dune duro echo edge emoji epic exit fame fano fate fire fuse gala game gate
    gene gold gone hike home hype icon idea info iris jazz jedi joke judo kale kayak keno kite koala
    lama lane lava lego lime logo lone lord loto lyra mama mane mango mini mode moto mule name nema
    nero nile nuke oasis omen onyx opal oven pace pala pane para pave pita pixie plan polo pony puma
    rage rare rate rico robe role rome rose rule sage sale sane sera sine site sole sumo tame tape
    tera tile time tone tore turo ultra urea vale vane vega vero vile vine wake wine wise yoga zone
    """.split()
)
# Real words, surnames and brands that a short form of the generator's shape can spell, and the words
# it can start or end with. Found by comparing the whole space of short forms with word, name and
# brand lists; the generator must refuse every one.
REAL_SHORTS = set(
    "fortran ventral tantrum bertram beltran gendron landrum meldrum sandrin samtron voltron".split()
)
SHORT_FRAGMENTS = set("bank band fort land mind fund lord mars part park drum tram trim skin gold".split())
SYSTEM_WORDS = Path("/usr/share/dict/words")


def system_words():
    if not SYSTEM_WORDS.exists():
        return set()
    return {w.strip().lower() for w in SYSTEM_WORDS.read_text(errors="ignore").splitlines() if len(w.strip()) >= 4}


PERSONAS = wp.load_personas()
NAMES = sorted(PERSONAS)


def name_tokens(entity):
    """The invented tokens of an entity's name: all but the generic descriptor words."""
    generic = set()
    for p in PERSONAS.values():
        v = p["vocabulary"]
        generic |= {w.lower() for w in (*v["project_words"], *v["customer_suffixes"], *v["competitor_suffixes"])}
    return [t for t in re.split(r"[\s-]+", entity["value"]) if t.lower() not in generic]


INVENTED_TYPES = ("project", "product", "customer", "competitor", "person")


def world_of(seed, index, name):
    return wp.make_world(seed, index, PERSONAS[name])


def plans_of(seed=1, worlds=3):
    return wp.generate(seed, worlds)[1]


class WorldTest(unittest.TestCase):
    def test_four_personas_ship(self):
        self.assertEqual(NAMES, ["designer", "developer", "learner", "pm"])

    def test_same_seed_same_world(self):
        for name in NAMES:
            self.assertEqual(world_of(7, 0, name), world_of(7, 0, name))
        self.assertEqual(json.dumps(wp.generate(7, 3)), json.dumps(wp.generate(7, 3)))

    def test_other_seed_other_world(self):
        for name in NAMES:
            self.assertNotEqual(world_of(7, 0, name)["entities"], world_of(8, 0, name)["entities"])
            self.assertNotEqual(world_of(7, 0, name)["entities"], world_of(7, 1, name)["entities"])

    def test_worlds_of_one_persona_differ_in_mix_and_text_style(self):
        for name in NAMES:
            worlds = [world_of(5, i, name) for i in range(30)]
            mixes = {tuple(sorted(Counter(e["type"] for e in w["entities"]).items())) for w in worlds}
            self.assertGreater(len(mixes), 3, name)
            plans = [p for w in worlds for p in wp.make_plans(w, PERSONAS[name])]
            self.assertGreaterEqual(len({p["style"]["name"] for p in plans}), 2, name)
            self.assertGreaterEqual(len({p["tool"]["name"] for p in plans}), 2, name)

    def test_personas_differ_from_each_other(self):
        mixes = {}
        for name in NAMES:
            counts = Counter(e["type"] for w in (world_of(5, i, name) for i in range(10)) for e in w["entities"])
            mixes[name] = tuple(sorted(counts.items()))
        self.assertEqual(len(set(mixes.values())), 4)
        self.assertTrue(world_of(5, 0, "developer")["trackers"])
        self.assertEqual(world_of(5, 0, "learner")["trackers"], [])
        self.assertEqual(Counter(e["type"] for e in world_of(5, 0, "learner")["entities"])["ticket"], 0)

    def test_world_holds_the_types_of_its_persona(self):
        for name in NAMES:
            world = world_of(3, 0, name)
            types = {e["type"] for e in world["entities"]}
            self.assertTrue({"project", "product", "person", "team", "activity", "commitment"} <= types, name)
            self.assertTrue(world["parts"] and world["work"], name)
            self.assertLessEqual(types, set(wp.TYPES))

    def test_projects_are_projects_by_the_definition(self):
        for name in NAMES:
            for seed in range(5):
                world = world_of(seed, 0, name)
                projects = [e for e in world["entities"] if e["type"] == "project" and e["trait"] == "project"]
                self.assertGreaterEqual(len(projects), 2)
                for p in projects:
                    f = p["facts"]
                    self.assertTrue(f["goal"] and f["deadline"] and f["regular"])
                    self.assertGreaterEqual(len(set(f["teams"])), 2)
                    self.assertGreaterEqual(len(f["stages"]), 2)
                    self.assertIn(f["deadline"], p["details"])

    def test_persona_vocabulary_shows_in_the_world(self):
        learner = world_of(2, 0, "learner")
        kinds = {p["kind"] for w in (world_of(2, i, "learner") for i in range(10)) for p in w["parts"]}
        self.assertTrue(kinds)
        self.assertLessEqual(kinds, {k for g in PERSONAS["learner"]["parts"] for k in g["kinds"]})
        self.assertIn("course", kinds)
        developer = world_of(2, 0, "developer")
        self.assertTrue(any(re.fullmatch(r"[A-Z]{3}-\d+", e["value"]) for e in developer["entities"]))

    def test_names_are_invented_and_never_common_words(self):
        common = WORDS | system_words()
        for seed in range(30):
            for e in [e for n in NAMES for e in world_of(seed, 0, n)["entities"]]:
                if e["type"] not in INVENTED_TYPES:
                    continue
                for token in name_tokens(e):
                    low = token.lower()
                    self.assertNotIn(low, common, e["value"])
                    for w in WORDS:
                        if len(w) >= 4:
                            self.assertNotIn(w, low, f"{e['value']} holds {w}")
                    self.assertGreaterEqual(len(low), 5, e["value"])
        for seed in range(30):
            for part in [p for n in NAMES for p in world_of(seed, 0, n)["parts"]]:
                for token in part["value"].split("-"):
                    self.assertNotIn(token.lower(), common)

    def test_short_forms_are_never_words(self):
        common = WORDS | SHORT_WORDS | system_words()
        for seed in range(400):
            for name in NAMES:
                for e in world_of(seed, seed % 3, name)["entities"]:
                    if not e["short"] or e["type"] == "person":
                        continue
                    low = e["short"].lower()
                    self.assertNotIn(low, common, f"{e['value']} -> {e['short']}")
                    self.assertGreaterEqual(len(low), 6, f"{e['value']} -> {e['short']}")
                    # closed syllable, then a cluster-initial closed syllable: no word has this shape
                    self.assertRegex(low, r"^[a-z]*[aeiou][nrlxkm](kr|dr|tr|vl|zh|sk)[aeiou][nrlxkm]$", e["short"])
                    self.assertTrue(e["value"].lower().startswith(low))

    def test_the_whole_space_of_short_forms_holds_no_real_word(self):
        space = [
            o + v + c + k + w + d
            for o in wp.ONSETS for v in wp.VOWELS for c in wp.CLOSED
            for k in wp.CLUSTERS for w in wp.VOWELS for d in wp.CLOSED
        ]
        self.assertEqual(len(space), 108000)
        safe = [x for x in space if wp._is_safe(x)]
        self.assertGreater(len(safe), 90000)
        self.assertFalse(REAL_SHORTS & set(safe))
        self.assertEqual([x for x in safe if any(f in x for f in SHORT_FRAGMENTS)], [])

    def test_names_are_unique_in_a_world(self):
        for seed, name in [(s_, n) for s_ in range(30) for n in NAMES]:
            tokens = []
            for e in world_of(seed, 0, name)["entities"]:
                if e["type"] in INVENTED_TYPES:
                    tokens.extend(t.lower() for t in name_tokens(e))
            # a product and a project may share one name on purpose (one pair at most)
            self.assertLessEqual(len(tokens) - len(set(tokens)), 1)

    def test_blocked_word_is_refused(self):
        for word in ("Brightloom", "Orchardkil", "Nine", "Silo"):
            self.assertFalse(wp._is_safe(word), word)
        self.assertTrue(wp._is_safe("Bultrixkil"))

    def test_no_two_identical_commitments_in_a_world(self):
        for seed in range(300):
            for name in NAMES:
                values = [e["value"] for e in world_of(seed, 0, name)["entities"] if e["type"] == "commitment"]
                self.assertEqual(len(values), len(set(values)), (seed, name))

    def test_commitments_reach_the_persona_minimum(self):
        for name in NAMES:
            low = PERSONAS[name]["counts"].get("commitment", [0, 0])[0]
            for seed in range(300):
                held = [e for e in world_of(seed, 0, name)["entities"] if e["type"] == "commitment"]
                self.assertGreaterEqual(len(held), low, (seed, name))

    def test_august_is_a_month(self):
        self.assertIn("August", wp.MONTHS)

    def test_folders_never_hold_a_name(self):
        for plan in plans_of():
            for e in plan["entities"]:
                if e["type"] in INVENTED_TYPES:
                    for token in name_tokens(e):
                        self.assertNotIn(token.lower(), plan["folder"].lower())


class PlanTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.plans = plans_of(1, 3)

    def of(self, recipe):
        found = [p for p in self.plans if p["recipe"] == recipe]
        self.assertTrue(found, recipe)
        return found

    def mentions(self, plan):
        return [m for s in plan["steps"] for msg in s["messages"] for m in msg["mentions"]]

    def test_every_plan_has_expected_memory_profile_and_format(self):
        for plan in self.plans:
            self.assertEqual(plan["format"], wp.FORMAT)
            self.assertIn("expect", plan)
            self.assertTrue(plan["profile"]["role"])
            self.assertTrue(plan["steps"] and all(s["messages"] for s in plan["steps"]))
            self.assertTrue(plan["kinds"], plan["id"])
            for e in plan["expect"] + plan["forbid"]:
                self.assertIn(e["type"], wp.TYPES)
                self.assertTrue(e["value"])
            json.dumps(plan)  # plain JSON

    def test_plan_ids_are_unique(self):
        ids = [p["id"] for p in self.plans]
        self.assertEqual(len(ids), len(set(ids)))

    def test_every_type_is_named_plainly(self):
        for kind in wp.TYPES:
            plans = self.of(f"plain-{kind}")
            for plan in plans:
                (m,) = [m for m in self.mentions(plan) if m["mode"] == "plain"][:1]
                self.assertEqual(m["type"], kind)
                self.assertEqual({e["type"] for e in plan["expect"]}, {kind})
                if m["surface"]:
                    self.assertEqual(m["surface"], m["value"])

    def test_plain_project_states_the_definition(self):
        (plan, *_) = self.of("plain-project")
        (m,) = self.mentions(plan)
        text = " ".join(m["states"])
        for label in ("goal", "deadline", "teams", "stages", "regular work"):
            self.assertIn(label, text)
        self.assertEqual(plan["expect"][0]["details"], [plan["entities"][0]["facts"]["deadline"]])

    def test_short_form_follows_a_plain_mention(self):
        for plan in self.plans:
            if not plan["recipe"].startswith("short-form-"):
                continue
            modes = [m["mode"] for m in self.mentions(plan)]
            self.assertEqual(modes, ["plain", "short"])
            short = self.mentions(plan)[1]["surface"]
            self.assertTrue(short and short != plan["entities"][0]["value"])
            self.assertEqual(len(plan["expect"]), 1)
        self.assertTrue({"project", "product", "person"} <= {p["recipe"][11:] for p in self.plans if p["recipe"].startswith("short-form-")})

    def test_hard_shapes_of_a_short_request_for_an_artifact(self):
        # One word of the name, the full name with little said, and a piece of work beside a product.
        for plan in self.of("partial-name-project"):
            (m,) = self.mentions(plan)
            value = plan["expect"][0]["value"]
            self.assertEqual(m["mode"], "short")
            self.assertEqual(m["surface"], value.split()[0])
            self.assertIn(value, m["avoid"])
            self.assertEqual(plan["profile"]["links"], [])
        for plan in self.of("passing-name-project"):
            by_type = {m["type"]: m for m in self.mentions(plan)}
            self.assertEqual({m["mode"] for m in by_type.values()}, {"plain"})
            self.assertEqual(by_type["project"]["surface"], by_type["project"]["value"])
            self.assertEqual(len(by_type["project"]["states"]), 1)  # no goal, no date
            self.assertEqual({e["type"] for e in plan["expect"]}, {"project", "product"})
            self.assertNotEqual(by_type["project"]["value"], by_type["product"]["value"])
        for plan in self.of("passing-work-project"):
            by_type = {m["type"]: m for m in self.mentions(plan)}
            self.assertEqual(by_type["project"]["mode"], "request")
            self.assertIn(plan["expect"][0]["value"], by_type["project"]["avoid"])
            self.assertEqual(by_type["product"]["mode"], "plain")
            (link,) = plan["profile"]["links"]
            self.assertEqual(link["from"]["value"], by_type["project"]["surface"])

    def test_the_other_side_of_a_meeting_is_not_a_team(self):
        # A customer or one person named in a short request keeps its own kind; a team is forbidden.
        plans = self.of("passing-other-side")
        self.assertEqual({p["expect"][0]["type"] for p in plans}, {"customer", "person"})
        for plan in plans:
            (m,) = self.mentions(plan)
            (expected,) = plan["expect"]
            self.assertEqual(m["mode"], "plain")
            self.assertEqual(m["surface"], expected["value"])
            self.assertEqual(plan["forbid"], [{"type": "team", "value": expected["value"]}])
            self.assertEqual(plan["profile"]["links"], [])

    def test_every_persona_has_the_artifacts_a_request_asks_for(self):
        for name, persona in wp.load_personas().items():
            self.assertGreaterEqual(len(persona["vocabulary"]["artifacts"]), 3, name)
        for persona in {p["persona"] for p in self.plans}:
            mine = {p["recipe"] for p in self.plans if p["persona"] == persona}
            self.assertTrue({"partial-name-project", "passing-name-project", "passing-work-project"} <= mine, persona)

    def test_ticket_id_names_only_the_id(self):
        (plan, *_) = self.of("ticket-id-project")
        project = plan["entities"][0]
        by_mode = {m["mode"]: m for m in self.mentions(plan)}
        self.assertEqual(by_mode["ticket_id"]["surface"], by_mode["plain"]["surface"])
        self.assertTrue(re.fullmatch(r"[A-Z]{3}-\d+", by_mode["ticket_id"]["surface"]))
        self.assertIn(project["value"], by_mode["ticket_id"]["avoid"])
        link = plan["profile"]["links"][0]
        self.assertEqual(link["from"], {"kind": "ticket", "value": by_mode["ticket_id"]["surface"]})
        self.assertEqual(link["to"]["value"], project["value"])
        self.assertEqual({e["type"] for e in plan["expect"]}, {"project", "ticket"})
        for e in plan["expect"]:  # a detail must be in the message or the profile, never only in the world
            known = {m["surface"] for m in self.mentions(plan)} | {x["value"] for x in plan["profile"]["entities"]}
            for d in e["details"]:
                self.assertIn(d, known)

    def test_request_names_a_piece_of_work_and_not_the_entity(self):
        kinds = set()
        for plan in self.of("request-project") + self.of("request-product"):
            (m,) = self.mentions(plan)
            kinds.add(m["type"])
            self.assertEqual(m["mode"], "request")
            self.assertNotIn(m["value"], m["surface"])
            self.assertIn(m["value"], m["avoid"])
            link = plan["profile"]["links"][0]
            self.assertEqual(link["from"], {"kind": "work", "value": m["surface"]})
            self.assertEqual(link["to"]["value"], m["value"])
            self.assertIn({"type": m["type"], "value": m["surface"]}, plan["forbid"])
            self.assertEqual(len(plan["expect"]), 1)
        self.assertEqual(kinds, {"project", "product"})

    def test_context_by_a_tracker_ticket_names_no_product(self):
        for plan in self.of("context-tracker-ticket"):
            m = next(m for m in self.mentions(plan) if m["mode"] == "context")
            product = next(e for e in plan["entities"] if e["type"] == "product")
            self.assertEqual(m["type"], "product")
            self.assertTrue(re.fullmatch(r"[A-Z]{3}-\d+", m["surface"]))
            self.assertIn(product["value"], m["avoid"])
            link = plan["profile"]["links"][0]
            self.assertEqual(link["from"]["kind"], "tracker_key")
            self.assertTrue(m["surface"].startswith(link["from"]["value"] + "-"))
            self.assertEqual(link["to"]["value"], product["value"])
            self.assertIn({"type": "product", "value": product["value"]}, plan["profile"]["entities"])
            self.assertEqual({e["type"] for e in plan["expect"]}, {"ticket", "product"})

    def test_context_by_a_part_creates_no_new_entity(self):
        parents = {}
        for plan in self.of("context-part"):
            (m,) = self.mentions(plan)
            parents.setdefault(plan["persona"], set()).add(m["type"])
            self.assertEqual(m["mode"], "context")
            self.assertIn(m["value"], m["avoid"])
            link = plan["profile"]["links"][0]
            self.assertEqual(link["from"], {"kind": "part", "value": m["surface"]})
            self.assertEqual(link["to"], {"type": m["type"], "value": m["value"]})
            self.assertEqual([e["type"] for e in plan["expect"]], [m["type"]])
            self.assertIn({"type": m["type"], "value": m["surface"]}, plan["forbid"])
            self.assertIn({"type": "project", "value": m["surface"]}, plan["forbid"])
        self.assertEqual(set(parents), set(NAMES))

    def test_distractor_product_with_project_like_name(self):
        for plan in self.of("product_with_project_like_name"):
            (e,) = plan["expect"]
            self.assertEqual(e["type"], "product")
            words = {w for p in PERSONAS.values() for w in p["vocabulary"]["project_words"]}
            self.assertIn(e["value"].split()[-1], words)
            self.assertEqual(plan["forbid"], [{"type": "project", "value": e["value"]}])

    def test_distractor_product_that_is_also_a_project(self):
        for plan in self.of("product_and_project"):
            self.assertEqual(sorted(e["type"] for e in plan["expect"]), ["product", "project"])
            self.assertEqual(len({e["value"] for e in plan["expect"]}), 1)
            self.assertEqual(plan["forbid"], [])

    def test_distractors_routine_and_one_off_expect_no_project(self):
        for recipe in ("routine_work", "one_off_task"):
            for plan in self.of(recipe):
                self.assertEqual(plan["expect"], [])
                self.assertEqual(plan["forbid"][0]["type"], "project")
                self.assertEqual(plan["kinds"], ["project"])
        routine = self.of("routine_work")[0]
        self.assertIn("cadence", " ".join(self.mentions(routine)[0]["states"]))

    def test_every_way_of_mention_and_every_type_is_covered(self):
        ways = {w for p in self.plans for w in p["ways"]}
        self.assertEqual(ways, set(wp.WAYS))
        types = {e["type"] for p in self.plans for e in p["expect"]}
        self.assertEqual(types, set(wp.TYPES))

    def test_each_persona_covers_every_way_and_every_distractor(self):
        distractors = {"product_with_project_like_name", "product_and_project", "routine_work", "one_off_task"}
        for name in NAMES:
            own = [p for p in self.plans if p["persona"] == name]
            self.assertTrue(own, name)
            ways = set(wp.WAYS) if PERSONAS[name]["tracker"] else set(wp.WAYS) - {"ticket_id"}  # no tickets, no ticket ids
            self.assertEqual({w for p in own for w in p["ways"]}, ways, name)
            self.assertTrue(distractors <= {p["recipe"] for p in own}, name)

    def test_implied_plans_do_not_name_what_they_imply(self):
        for plan in self.plans:
            for m in self.mentions(plan):
                if m["mode"] in ("request", "context", "ticket_id") and m["type"] != "ticket":
                    self.assertNotIn(m["value"].lower(), (m["surface"] or "").lower())

    def test_plan_matches_the_case_format(self):
        """The fields of a case in agent/tests/eval/memory.json are all in the plan."""
        for plan in self.plans:
            for e in plan["expect"]:
                self.assertEqual(set(e), {"type", "value", "details"})
            for e in plan["forbid"]:
                self.assertEqual(set(e), {"type", "value"})
            self.assertTrue(all("messages" in s for s in plan["steps"]))

    def test_entities_of_a_plan_are_in_the_world(self):
        for name in NAMES:
            self.check_world_plans(world_of(1, 0, name), PERSONAS[name])

    def check_world_plans(self, world, persona):
        by_id = {e["id"]: e for e in world["entities"]}
        for plan in wp.make_plans(world, persona):
            for e in plan["entities"]:
                self.assertEqual(by_id[e["id"]], e)
            for m in self.mentions(plan):
                self.assertIn(m["entity"], by_id)


class CliTest(unittest.TestCase):
    def test_a_run_prints_two_sample_plans_of_each_persona(self):
        out = io.StringIO()
        with redirect_stdout(out), open(os.devnull, "w") as devnull:
            stderr, sys.stderr = sys.stderr, devnull
            try:
                self.assertEqual(wp.main(["world_plans.py", "--seed", "4"]), 0)
            finally:
                sys.stderr = stderr
        decoder, text, plans = json.JSONDecoder(), out.getvalue(), []
        while text.strip():
            plan, end = decoder.raw_decode(text.lstrip())
            plans.append(plan)
            text = text.lstrip()[end:]
        self.assertEqual(len(plans), 8)
        self.assertEqual(Counter(p["persona"] for p in plans), {n: 2 for n in NAMES})
        self.assertTrue(all(p["format"] == wp.FORMAT for p in plans))

    def test_the_script_runs_alone_and_is_deterministic(self):
        script = str(Path(wp.__file__))
        runs = [
            subprocess.run([sys.executable, "-I", script, "--seed", "9", "--worlds", "2"], capture_output=True, text=True, check=True)
            for _ in range(2)
        ]
        self.assertEqual(runs[0].stdout, runs[1].stdout)
        self.assertIn("plans from 8 world(s)", runs[0].stderr)


if __name__ == "__main__":
    unittest.main()
