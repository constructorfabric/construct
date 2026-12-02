#!/usr/bin/env python3
"""Tests of the reference session script; they run on any machine, with no window touched.

    python3 -m unittest discover -s scripts/reference-session
"""

import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import reference_session as rs  # noqa: E402


def run_dry(plan, mac_factory=rs.FakeMac):
    """Plays a plan on a fake Mac; returns the session, its events and the fake Mac."""
    clock = rs.FakeClock()
    mac = mac_factory(clock)
    home = Path(tempfile.mkdtemp())
    session = rs.Session(mac, clock, plan, "test", 1, "full", home, dry_run=True)
    session.run()
    return session, rs.read_record(session.record.path), mac


class PlanTest(unittest.TestCase):
    def test_same_seed_same_plan(self):
        self.assertEqual(rs.make_plan(3, 130), rs.make_plan(3, 130))
        self.assertNotEqual(rs.make_plan(3, 130), rs.make_plan(4, 130))

    def test_a_full_plan_lasts_as_long_as_asked(self):
        plan = rs.make_plan(7, 130)
        self.assertEqual(sum(s.seconds for s in plan), 130 * 60)
        self.assertEqual([s.i for s in plan], list(range(len(plan))))

    def test_the_scenes_of_the_acceptance_are_in_every_plan(self):
        for seed in range(1, 8):
            plan = rs.make_plan(seed, 130)
            by_scene = {}
            for s in plan:
                by_scene.setdefault(s.scene, []).append(s)
            turns = by_scene["turns"]
            self.assertEqual([(s.target, s.seconds) for s in turns], [("cc-1", 600), ("cc-2", 600)])
            away = by_scene["agent-away"]
            self.assertEqual([s.target for s in away], ["cc-1", "cc-2", "cc-1"])
            self.assertEqual(away[0].prompts, ((3, "long"),))
            self.assertGreaterEqual(away[1].seconds, 15 * 60)
            self.assertGreaterEqual(by_scene["chrome"][0].seconds, 5 * 60)
            self.assertEqual([s.kind for s in by_scene["away"]], ["chat", "idle", "lock"])
            self.assertEqual({s.person for s in by_scene["away"][1:]}, {"away", "locked"})

    def test_the_agent_is_busy_for_the_whole_time_the_person_is_elsewhere(self):
        long_wait = 2 * rs.LONG_WAIT_S
        self.assertGreaterEqual(long_wait, 14 * 60)
        self.assertLessEqual(long_wait, 15 * 60)

    def test_every_chat_is_visited(self):
        plan = rs.make_plan(7, 130)
        self.assertEqual({s.target for s in plan if s.kind == "chat"}, set(rs.CHATS))
        self.assertIn("chrome", {s.target for s in plan})

    def test_no_two_idle_segments_in_a_row_and_each_outlasts_the_limit(self):
        for seed in range(1, 12):
            plan = rs.make_plan(seed, 130)
            for a, b in zip(plan, plan[1:]):
                self.assertFalse(a.kind == b.kind == "idle")
            for s in plan:
                if s.kind in ("idle", "lock"):
                    self.assertGreater(s.seconds, rs.IDLE_LIMIT_S + 30)

    def test_the_prompts_of_a_chat_do_not_run_out(self):
        for chat in rs.CHATS.values():
            self.assertGreaterEqual(len(chat.prompts), 6)
            self.assertTrue(all(len(p) < 100 for p in chat.prompts))


class TrueTimeTest(unittest.TestCase):
    def events(self, *segs):
        out, t = [], 1000.0
        for i, (kind, target, person, seconds, head) in enumerate(segs):
            out.append(
                dict(t=t, ev="seg_start", i=i, scene="s", kind=kind, target=target, person=person,
                     present_s=head)
            )
            t += seconds
            out.append(dict(t=t, ev="seg_end", i=i))
            t += 2  # the switch
        return out

    def test_two_chats_in_turn_are_not_added_up(self):
        t = rs.true_time(self.events(("chat", "cc-1", "present", 600, 0), ("chat", "cc-2", "present", 600, 0)))
        self.assertEqual(t["chat"]["cc-1"]["present"], 600)
        self.assertEqual(t["chat"]["cc-2"]["present"], 600)
        self.assertEqual(t["total"]["present"], 1200)

    def test_chrome_is_no_chat(self):
        t = rs.true_time(self.events(("app", "chrome", "present", 300, 0)))
        self.assertEqual(t["chat"], {})
        self.assertEqual(t["app"]["Chrome"]["present"], 300)

    def test_an_absent_person_still_counts_as_present_until_the_idle_limit(self):
        t = rs.true_time(self.events(("idle", "cc-1", "away", 240, 100)))
        self.assertEqual(t["chat"]["cc-1"], {"present": 100, "away": 140})

    def test_a_lock_is_nobodys_time_from_the_first_second(self):
        t = rs.true_time(self.events(("lock", "cc-1", "locked", 240, 0)))
        self.assertEqual(t["chat"]["cc-1"], {"locked": 240})

    def test_the_head_cannot_be_longer_than_the_segment(self):
        t = rs.true_time(self.events(("idle", "cc-1", "away", 60, 100)))
        self.assertEqual(t["chat"]["cc-1"], {"present": 60, "away": 0})

    def test_a_segment_that_never_ended_is_not_counted(self):
        events = self.events(("chat", "cc-1", "present", 100, 0))[:1]
        self.assertEqual(rs.true_time(events)["chat"], {})


class DryRunTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.plan = rs.make_plan(7, 130)
        cls.session, cls.events, cls.mac = run_dry(cls.plan)

    def test_it_ends_in_order(self):
        end = [e for e in self.events if e["ev"] == "end"]
        self.assertEqual(len(end), 1)
        self.assertEqual(end[0]["reason"], "done")
        self.assertEqual(self.events[0]["ev"], "session")

    def test_every_segment_is_recorded_with_its_time(self):
        starts = {e["i"]: e for e in self.events if e["ev"] == "seg_start"}
        ends = {e["i"]: e for e in self.events if e["ev"] == "seg_end"}
        self.assertEqual(set(starts), {s.i for s in self.plan})
        for s in self.plan:
            self.assertAlmostEqual(ends[s.i]["t"] - starts[s.i]["t"], s.seconds, delta=1.01)

    def test_the_true_time_of_a_chat_is_what_the_plan_gave_it(self):
        t = rs.true_time(self.events)
        for chat in ("cc-1", "cc-2"):
            planned = sum(s.seconds for s in self.plan if s.target == chat and s.person == "present")
            observed = t["chat"][chat].get("present", 0)
            # The first 120 s or less of an idle stretch still count as present.
            self.assertGreaterEqual(observed, planned - 2 * len(self.plan))
            self.assertLessEqual(observed, planned + 2 * rs.IDLE_LIMIT_S * 10)

    def test_a_present_person_never_lets_the_input_age_past_the_limit(self):
        # The fake Mac keeps the time of the last input; read it at every end of a segment.
        for e in self.events:
            if e["ev"] != "seg_end":
                continue
            seg = self.plan[e["i"]]
            if seg.person == "present":
                self.assertLess(e["idle_s"], rs.NUDGE_EVERY_S + 2)
            else:
                self.assertGreaterEqual(e["idle_s"] + 1, min(seg.seconds, rs.IDLE_LIMIT_S))

    def test_an_absent_segment_gets_no_input_and_a_locked_one_gets_no_prompt(self):
        absent = [s for s in self.plan if s.person != "present"]
        self.assertTrue(absent)
        for e in self.events:
            if e["ev"] == "seg_end" and self.plan[e["i"]].person != "present":
                self.assertEqual(e["nudges"], 0)

    def test_only_the_prompts_of_the_plan_are_typed_and_none_while_busy(self):
        typed = [e for e in self.events if e["ev"] == "prompt"]
        self.assertTrue(typed)
        planned = sum(len(s.prompts) for s in self.plan)
        skipped = sum(1 for e in self.events if e["ev"] == "prompt_skipped")
        self.assertEqual(len(typed) + skipped, planned)

    def test_the_record_holds_no_chat_text_and_no_home_folder(self):
        text = self.session.record.path.read_text()
        for chat in rs.CHATS.values():
            for prompt in chat.prompts:
                self.assertNotIn(prompt, text)
        self.assertNotIn(str(Path.home()), text)

    def test_the_report_has_a_table_per_chat_and_per_application(self):
        report = rs.render_report(self.events)
        for chat in rs.CHATS:
            self.assertIn(f"| {chat} ", report)
        self.assertIn("| Chrome", report)
        self.assertIn("| Terminal", report)
        self.assertTrue(report.endswith("\n") and not report.endswith("\n\n"))
        for line in report.splitlines():
            self.assertEqual(line, line.rstrip())


class HumanAbortTest(unittest.TestCase):
    START = 1_800_000_000.0

    def test_a_person_who_keeps_using_the_computer_stops_the_run(self):
        class Typing(rs.FakeMac):
            def front(self):
                if self.clock.now() > HumanAbortTest.START + 400:
                    self.human_at = self.clock.now()  # input at every look
                return super().front()

        _, events, _ = run_dry(rs.make_plan(7, 130), Typing)
        end = events[-1]
        self.assertEqual(end["ev"], "end")
        self.assertEqual(end["reason"], "abort-person")
        self.assertLess(end["elapsed_s"], 450)
        self.assertTrue(any(e["ev"] == "problem" and e["step"] == "person" for e in events))

    def test_one_stray_input_in_front_of_a_present_person_is_only_recorded(self):
        class Blip(rs.FakeMac):
            done = False

            def front(self):
                if not self.done and self.clock.now() > HumanAbortTest.START + 400:
                    self.done = True
                    self.human_at = self.clock.now()
                return super().front()

        _, events, _ = run_dry(rs.make_plan(7, 130), Blip)
        self.assertEqual(events[-1]["reason"], "done")
        self.assertEqual(sum(1 for e in events if e["ev"] == "foreign_input"), 1)

    def test_a_stray_input_in_an_absent_stretch_cuts_it_and_it_goes_on(self):
        plan = rs.make_plan(7, 130)

        class Blip(rs.FakeMac):
            done = False

            def front(self):
                # The script makes no input in an absent stretch: the idle time passes a minute.
                if not self.done and self.idle_s() > 60:
                    self.done = True
                    self.human_at = self.clock.now()
                return super().front()

        _, events, _ = run_dry(plan, Blip)
        self.assertEqual(events[-1]["reason"], "done")
        cut = [e for e in events if e["ev"] == "seg_end" and e.get("cut") == "foreign"]
        self.assertEqual(len(cut), 1)
        seg = plan[cut[0]["i"]]
        self.assertEqual(seg.kind, "idle")
        again = [e for e in events if e["ev"] == "seg_start" and e["i"] == seg.i]
        self.assertEqual(len(again), 2)
        self.assertGreater(again[1]["present_s"], 100)  # the idle time started over
        total = sum(s.seconds for s in rs.stretches(events) if s.i == seg.i)
        self.assertAlmostEqual(total, seg.seconds, delta=2)

    def test_a_window_that_does_not_come_to_the_front_stops_the_run(self):
        class Stuck(rs.FakeMac):
            def raise_terminal(self, title):
                self.calls.append(("raise", title))
                self.in_front = rs.Front("Mail", "com.apple.mail", 5)
                return title

        _, events, _ = run_dry(rs.make_plan(7, 130), Stuck)
        self.assertEqual(events[-1]["reason"], "abort-front")


class ReadingsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.plan = rs.make_plan(7, 130)
        cls.session, cls.events, cls.mac = run_dry(cls.plan)
        cls.readings = [e for e in cls.events if e["ev"] == "reading"]

    def test_there_is_a_reading_about_every_mean_gap(self):
        expected = 130 * 60 / rs.READING_MEAN_S
        self.assertGreater(len(self.readings), expected * 0.6)
        self.assertLess(len(self.readings), expected * 1.4)

    def test_the_gaps_are_random_within_their_bounds(self):
        gaps = [b["t"] - a["t"] for a, b in zip(self.readings, self.readings[1:])]
        self.assertGreaterEqual(min(gaps), rs.READING_MIN_GAP_S)
        self.assertLessEqual(max(gaps), rs.READING_MAX_GAP_S + 5)
        self.assertGreater(len({round(g) for g in gaps}), 20)

    def test_each_reading_keeps_a_screenshot_and_a_text_in_the_runs_folder(self):
        folder = self.session.dir / "readings"
        for r in self.readings:
            png = folder / f"{r['n']:04d}.png"
            data = json.loads((folder / f"{r['n']:04d}.json").read_text())
            self.assertTrue(png.exists())
            self.assertEqual(data["shot"], png.name)
            self.assertTrue(data["title"].startswith("window of "))
            self.assertTrue(data["text"].startswith("text of "))
            self.assertEqual(r["shot_bytes"], png.stat().st_size)
            self.assertEqual(r["text_chars"], len(data["text"]))

    def test_the_record_holds_only_sizes_and_times_of_the_readings(self):
        text = self.session.record.path.read_text()
        self.assertNotIn("window of ", text)
        self.assertNotIn("text of ", text)
        self.assertNotIn(".png", text)
        for r in self.readings:
            self.assertEqual(
                set(r), {"t", "ev", "n", "app", "shot_bytes", "text_chars", "nodes", "shot_ms", "text_ms"}
            )

    def test_a_reading_is_of_the_window_the_segment_shows(self):
        starts = [e for e in self.events if e["ev"] == "seg_start"]
        by_target = {e["i"]: self.plan[e["i"]].target for e in starts}
        for r in self.readings:
            seg = max((e for e in starts if e["t"] <= r["t"]), key=lambda e: e["t"])
            target = by_target[seg["i"]]
            app = rs.CHATS[target].app if target in rs.CHATS else rs.APPS[target]
            self.assertEqual(r["app"], {"Terminal": rs.TERMINAL_BUNDLE, "Claude": rs.CLAUDE_APP_BUNDLE,
                                        "Chrome": rs.CHROME_BUNDLE}[app])

    def test_a_moment_that_came_while_a_window_was_raised_is_not_held_over(self):
        class Slow(rs.FakeMac):
            def raise_terminal(self, title):
                self.clock.sleep(30.0)  # longer than any gap between moments is likely to be
                return super().raise_terminal(title)

        _, events, _ = run_dry(rs.make_plan(7, 130), Slow)
        starts = [e["t"] for e in events if e["ev"] == "seg_start"]
        got = [e["t"] for e in events if e["ev"] == "reading"]
        firsts = []
        for a, b in zip(starts, starts[1:] + [float("inf")]):
            inside = [t for t in got if a <= t < b]
            if inside:
                firsts.append(inside[0] - a)
        self.assertGreater(len(firsts), 20)
        # A moment held over would be taken at the first tick of the stretch.
        self.assertGreater(min(firsts), 2 * rs.TICK_S)

    def test_the_readings_do_not_change_the_plan_or_the_prompts(self):
        clock = rs.FakeClock()
        off = rs.Session(rs.FakeMac(clock), clock, self.plan, "test", 1, "full", Path(tempfile.mkdtemp()),
                         dry_run=True, readings=False)
        off.run()
        events = rs.read_record(off.record.path)
        self.assertFalse(any(e["ev"] == "reading" for e in events))
        prompts = lambda evs: [(e["chat"], e["n"]) for e in evs if e["ev"] == "prompt"]  # noqa: E731
        self.assertEqual(prompts(events), prompts(self.events))
        self.assertFalse((off.dir / "readings").exists())

    def test_the_report_counts_the_readings_and_shows_none_of_them(self):
        report = rs.render_report(self.events)
        self.assertIn("## Readings", report)
        self.assertIn(f"At {len(self.readings)} random moments", report)
        self.assertNotIn("window of ", report)

    def test_a_reader_that_fails_is_counted_and_named_a_few_times_only(self):
        class NoText(rs.FakeMac):
            def window_text(self, pid, tree):
                raise RuntimeError("no front window to read")

        session, events, _ = run_dry(rs.make_plan(7, 130), NoText)
        got = [e for e in events if e["ev"] == "reading"]
        self.assertGreater(len(got), 100)
        self.assertTrue(all(r["text_chars"] == 0 and r["shot_bytes"] > 0 for r in got))
        named = [e for e in events if e["ev"] == "problem" and e["step"] == "reading"]
        self.assertEqual(len(named), 3)
        self.assertEqual(events[-1]["reason"], "done")


class QuietAndRetryTest(unittest.TestCase):
    START = 1_800_000_000.0

    def test_it_waits_until_the_mac_has_had_no_input_for_the_asked_time(self):
        clock = rs.FakeClock()
        mac = rs.FakeMac(clock)
        mac.human_at = clock.now()
        self.assertTrue(rs.wait_quiet(mac, clock, 1800, 7200))
        self.assertGreaterEqual(clock.now() - self.START, 1800)
        self.assertLess(clock.now() - self.START, 1800 + 31)

    def test_it_gives_up_when_the_mac_never_gets_quiet(self):
        class Busy(rs.FakeMac):
            def idle_s(self):
                return 5.0

        clock = rs.FakeClock()
        self.assertFalse(rs.wait_quiet(Busy(clock), clock, 1800, 3600))

    def test_a_person_ends_the_attempt_and_the_next_one_starts_clean(self):
        class Person(rs.FakeMac):
            """Uses the computer at five looks, from the 300th second on, and then leaves."""

            looks = 0

            def front(self):
                if self.clock.now() > QuietAndRetryTest.START + 300 and self.looks < 5:
                    self.looks += 1
                    self.human_at = self.clock.now()
                return super().front()

        home = Path(tempfile.mkdtemp())
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(rs, "FakeMac", Person), contextlib.redirect_stdout(out), \
                contextlib.redirect_stderr(err):
            code = rs.main(["run", "--dry-run", "--home", str(home), "--quiet-s", "60", "--attempts", "2"])
        self.assertEqual(code, 0)
        self.assertIn("attempt 1 dropped", err.getvalue())
        folders = list((home / "runs").iterdir())
        self.assertEqual(len(folders), 1)
        events = rs.read_record(folders[0] / "record.jsonl")
        self.assertEqual(sum(1 for e in events if e["ev"] == "session"), 1)
        self.assertFalse(any(e["ev"] == "foreign_input" for e in events))
        self.assertEqual(events[-1]["reason"], "done")

    def test_the_last_attempt_is_kept_even_when_a_person_ended_it(self):
        class Person(rs.FakeMac):
            def front(self):
                if self.clock.now() > QuietAndRetryTest.START + 300:
                    self.human_at = self.clock.now()
                return super().front()

        home = Path(tempfile.mkdtemp())
        with mock.patch.object(rs, "FakeMac", Person), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            code = rs.main(["run", "--dry-run", "--home", str(home)])
        self.assertEqual(code, 1)
        folders = list((home / "runs").iterdir())
        self.assertEqual(len(folders), 1)
        self.assertEqual(rs.read_record(folders[0] / "record.jsonl")[-1]["reason"], "abort-person")


class FakeMacGrantTest(unittest.TestCase):
    def test_a_missing_grant_is_named_and_stops_the_run(self):
        class NoGrant(rs.FakeMac):
            def check_grants(self, readings=True):
                raise rs.NeedsGrant("Accessibility is not granted to the program that starts it")

        _, events, _ = run_dry(rs.make_plan(7, 130), NoGrant)
        self.assertEqual(events[-1]["reason"], "abort-grant")
        problem = next(e for e in events if e["ev"] == "problem")
        self.assertIn("Accessibility", problem["what"])
        self.assertFalse(any(e["ev"] == "seg_start" for e in events))


class TableTest(unittest.TestCase):
    def test_the_table_is_written_the_way_mdformat_writes_it(self):
        text = rs.table(["a", "bbbb"], [["xx", "1:00"], ["y", "10:00"]], right=frozenset({1}))
        self.assertEqual(
            text,
            "| a   |  bbbb |\n| --- | ----: |\n| xx  |  1:00 |\n| y   | 10:00 |",
        )


class ChatCommandTest(unittest.TestCase):
    def test_a_claude_code_chat_uses_the_small_model_and_one_tool(self):
        cmd = rs.chat_command(rs.CHATS["cc-1"], Path("/x"))
        self.assertEqual(cmd[:3], ["claude", "--model", "haiku"])
        self.assertNotIn("--dangerously-skip-permissions", cmd)

    def test_a_codex_chat_can_run_no_command_with_side_effects(self):
        cmd = rs.chat_command(rs.CHATS["cx-1"], Path("/x"))
        self.assertIn("read-only", cmd)
        self.assertIn("never", cmd)

    def test_a_codex_chat_does_not_offer_to_update_itself_at_start(self):
        # An update prompt takes the first typed prompt as its answer and the chat is gone.
        cmd = rs.chat_command(rs.CHATS["cx-1"], Path("/x"))
        self.assertIn("check_for_update_on_startup=false", cmd)

    def test_home_is_written_with_a_tilde(self):
        self.assertEqual(rs.tilde(Path.home() / "a" / "b"), "~/a/b")
        self.assertEqual(rs.tilde("/tmp/x"), "/tmp/x")


class TitleTest(unittest.TestCase):
    def test_a_title_the_chat_sets_is_taken_out(self):
        shown, held = rs.strip_titles(b"", b"hi\x1b]0;claude\x07there")
        self.assertEqual((shown, held), (b"hithere", b""))

    def test_a_title_cut_in_two_reads_is_held_back(self):
        shown, held = rs.strip_titles(b"", b"hi\x1b]0;cla")
        self.assertEqual((shown, held), (b"hi", b"\x1b]0;cla"))
        shown, held = rs.strip_titles(held, b"ude\x07ok")
        self.assertEqual((shown, held), (b"ok", b""))


class RelayTest(unittest.TestCase):
    def test_text_sent_to_the_socket_reaches_the_program_and_is_entered(self):
        path = f"/tmp/refsess-test-{os.getpid()}.sock"
        script = Path(rs.__file__).resolve()
        proc = subprocess.Popen(
            [sys.executable, str(script), "relay", "--sock", path, "--title", "t", "--cwd", "/tmp",
             "--", "cat"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )  # fmt: skip
        try:
            for _ in range(50):
                if os.path.exists(path):
                    break
                time.sleep(0.1)
            self.assertEqual(rs.ask_relay(path, {"send": "hello relay", "enter": True}), "ok")
            time.sleep(1.5)
            tail = rs.ask_relay(path, {"tail": True})
            self.assertGreaterEqual(tail.count("hello relay"), 2)  # echoed, then printed by cat
            self.assertEqual(rs.ask_relay(path, {"send": "\x04", "enter": False}), "ok")
            self.assertEqual(proc.wait(timeout=10), 0)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait()
            for stream in (proc.stdout, proc.stderr):
                if stream:
                    stream.close()
            if os.path.exists(path):
                os.unlink(path)

    def test_a_trust_question_is_answered_once(self):
        path = f"/tmp/refsess-test2-{os.getpid()}.sock"
        script = Path(rs.__file__).resolve()
        code = "import sys,time; print('Do you trust this folder?', flush=True); time.sleep(0.2); print('got', repr(sys.stdin.readline()), flush=True)"
        proc = subprocess.Popen(
            [sys.executable, str(script), "relay", "--sock", path, "--title", "t", "--cwd", "/tmp",
             "--auto", "trust this=\\r", "--", sys.executable, "-c", code],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )  # fmt: skip
        try:
            out, _ = proc.communicate(timeout=15)
        finally:
            if proc.poll() is None:
                proc.kill()
        self.assertIn(b"got", out)
        self.assertEqual(out.count(b"got"), 1)


if __name__ == "__main__":
    unittest.main()
