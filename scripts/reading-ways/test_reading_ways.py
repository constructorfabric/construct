#!/usr/bin/env python3
"""Tests of the reading-ways script; they run on any machine, with no model called and no window
touched.

    python3 -m unittest discover -s scripts/reading-ways
"""

import base64
import contextlib
import http.server
import json
import os
import random
import shutil
import stat
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import reading_ways as rw  # noqa: E402

rs = rw.rs

T0 = 1_000_000_000.0  # a minute boundary, so that minute arithmetic in the tests is plain


def iso(t: float) -> str:
    import datetime

    return datetime.datetime.fromtimestamp(t, datetime.timezone.utc).isoformat().replace("+00:00", "Z")


def claude_code_log(lines) -> str:
    """`lines` are (time, kind): `prompt`, `step` (a tool call), `result` (a tool result), `end`."""
    out = []
    for t, kind in lines:
        if kind == "prompt":
            r = {"type": "user", "timestamp": iso(t), "message": {"role": "user", "content": "tell me about tides"}}
        elif kind == "step":
            r = {"type": "assistant", "timestamp": iso(t),
                 "message": {"role": "assistant", "stop_reason": "tool_use",
                             "content": [{"type": "tool_use", "name": "Bash", "input": {"command": "sleep 1"}}]}}  # fmt: skip
        elif kind == "result":
            r = {"type": "user", "timestamp": iso(t),
                 "message": {"role": "user", "content": [{"type": "tool_result", "content": "ok"}]}}  # fmt: skip
        else:
            r = {"type": "assistant", "timestamp": iso(t),
                 "message": {"role": "assistant", "stop_reason": "end_turn",
                             "content": [{"type": "text", "text": "A spring tide is the largest range."}]}}  # fmt: skip
        out.append(json.dumps(r))
    out.append(json.dumps({"type": "summary", "summary": "no time here"}))
    return "\n".join(out) + "\n"


class LogReaderTest(unittest.TestCase):
    def read(self, text: str, reader):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "x.jsonl"
            p.write_text(text, encoding="utf-8")
            return reader(p, "cc-1") if reader is rw.read_claude_code else reader(p, "cx-1")

    def test_a_claude_code_turn_ends_at_end_turn_and_not_at_a_tool_step(self):
        log = self.read(claude_code_log([(T0, "prompt"), (T0 + 5, "step"), (T0 + 8, "result"), (T0 + 12, "end")]), rw.read_claude_code)
        self.assertEqual(log.prompts, [T0])
        self.assertEqual(log.ends, [T0 + 12])
        self.assertEqual(len(log.marks), 4)  # the line without a time is no mark

    def test_a_tool_result_is_not_a_prompt_of_the_person(self):
        log = self.read(claude_code_log([(T0, "result")]), rw.read_claude_code)
        self.assertEqual(log.prompts, [])
        self.assertEqual(len(log.marks), 1)

    def test_a_codex_prompt_is_a_user_message_that_is_no_injected_context(self):
        def item(t, role, text):
            return {"type": "response_item", "timestamp": iso(t),
                    "payload": {"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}}  # fmt: skip

        lines = [
            item(T0, "user", "<environment_context>cwd</environment_context>"),
            item(T0 + 1, "user", "In two sentences: what is the Sicilian?"),
            item(T0 + 4, "assistant", "A reply."),
            {"type": "event_msg", "timestamp": iso(T0 + 5), "payload": {"type": "task_complete"}},
        ]
        log = self.read("\n".join(json.dumps(x) for x in lines), rw.read_codex)
        self.assertEqual(log.prompts, [T0 + 1])
        self.assertEqual(log.ends, [T0 + 5])
        self.assertEqual(len(log.marks), 4)
        self.assertNotIn("cwd", " ".join(t for _, t in log.texts))

    def test_a_dumped_chat_gives_prompts_and_final_answers(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "ca.jsonl"
            p.write_text(
                json.dumps({"t": iso(T0), "role": "human", "text": "hi"}) + "\n"
                + json.dumps({"t": iso(T0 + 3), "role": "assistant", "text": "hello"}) + "\n",
                encoding="utf-8",
            )  # fmt: skip
            log = rw.read_dump(p, "ca-1", "claude-app")
        self.assertEqual((log.prompts, log.ends), ([T0], [T0 + 3]))


class WayATest(unittest.TestCase):
    def log(self, chat, minutes, tool="claude-code"):
        return rw.Log(chat, tool, marks=[T0 + m * 60 + 10 for m in minutes])

    def test_a_pause_of_five_silent_minutes_joins_two_blocks_and_six_does_not(self):
        self.assertEqual(rw.blocks([0, 6]), [(0, 6)])  # minutes 1..5 are silent
        self.assertEqual(rw.blocks([0, 7]), [(0, 0), (7, 7)])

    def test_a_block_counts_from_its_first_to_its_last_active_minute(self):
        est = rw.way_a({"cc-1": self.log("cc-1", [2, 5])}, T0, T0 + 3600)
        self.assertEqual(est, {"cc-1": 4 * 60.0})

    def test_a_minute_is_shared_equally_by_the_chats_active_in_it(self):
        logs = {"cc-1": self.log("cc-1", [0, 3]), "cc-2": self.log("cc-2", [2, 3])}
        est = rw.way_a(logs, T0, T0 + 3600)
        self.assertEqual(est["cc-1"], 60 + 60 + 30 + 30)
        self.assertEqual(est["cc-2"], 30 + 30)

    def test_only_the_minutes_of_the_run_count(self):
        est = rw.way_a({"cc-1": self.log("cc-1", [-3, 0, 1, 40])}, T0, T0 + 10 * 60)
        self.assertEqual(est["cc-1"], 2 * 60.0)  # minutes 0 and 1; the block from -3 is cut at the start


def reading(n, t, bundle, title="", text="", truth=None, ocr=""):
    return rw.Reading(n, t, "app", bundle, title, text, Path(f"/nowhere/{n:04d}.png"), truth, ocr)


class WayBTest(unittest.TestCase):
    def logs(self):
        return {
            "cc-1": rw.Log("cc-1", "claude-code", prompts=[T0 + 100], ends=[T0 + 140]),
            "cc-2": rw.Log("cc-2", "claude-code", prompts=[T0 + 130]),
            "cx-1": rw.Log("cx-1", "codex", prompts=[T0 + 900]),
        }

    def test_a_focused_moment_is_shared_among_the_active_sessions_of_the_tool(self):
        r = reading(1, T0 + 120, rs.TERMINAL_BUNDLE, "refsess:cc-1")
        self.assertEqual(rw.label_b(r, self.logs()), {"cc-1": 0.5, "cc-2": 0.5})

    def test_the_sessions_of_another_tool_are_not_active_for_it(self):
        r = reading(1, T0 + 120, rs.TERMINAL_BUNDLE, "refsess:cx-1")
        self.assertEqual(rw.label_b(r, self.logs()), {})

    def test_a_session_is_active_for_five_minutes_around_a_prompt_or_a_final_answer(self):
        logs = self.logs()
        self.assertEqual(rw.active_sessions(logs, "claude-code", T0 + 249), ["cc-1", "cc-2"])
        # the prompt of cc-2 at +130 is 150 s old at +280, the final answer of cc-1 at +140 at +290
        self.assertEqual(rw.active_sessions(logs, "claude-code", T0 + 285), ["cc-1"])
        self.assertEqual(rw.active_sessions(logs, "claude-code", T0 + 291), [])
        self.assertEqual(rw.active_sessions(logs, "claude-code", T0 - 51), [])

    def test_a_tool_step_alone_does_not_make_a_session_active(self):
        log = rw.Log("cc-1", "claude-code", marks=[T0 + 1, T0 + 2], prompts=[], ends=[])
        self.assertEqual(rw.active_sessions({"cc-1": log}, "claude-code", T0 + 1), [])

    def test_no_chat_gets_time_while_another_application_is_in_front(self):
        self.assertEqual(rw.label_b(reading(1, T0 + 120, "com.google.Chrome", "x"), self.logs()), {})

    def test_the_claude_app_in_front_counts_for_the_claude_app_chats_only(self):
        logs = {"ca-1": rw.Log("ca-1", "claude-app", prompts=[T0]), **self.logs()}
        self.assertEqual(rw.label_b(reading(1, T0 + 10, rs.CLAUDE_APP_BUNDLE), logs), {"ca-1": 1.0})


class MatchTest(unittest.TestCase):
    def logs(self):
        return {
            "cc-1": rw.Log("cc-1", "claude-code", texts=[(T0, "a spring tide happens when the sun and moon line up with the earth")]),
            "cc-2": rw.Log("cc-2", "claude-code", texts=[(T0, "feed the starter flour and water until it doubles in size")]),
        }

    def test_the_screen_that_shares_runs_of_words_with_one_chat_names_it(self):
        screen = "Claude Code  a spring tide happens when the sun and moon line up   > prompt"
        self.assertEqual(rw.match_text(screen, self.logs(), T0 + 5), "cc-1")

    def test_a_screen_with_too_few_runs_in_common_names_none(self):
        self.assertIsNone(rw.match_text("a spring tide happens", self.logs(), T0 + 5))

    def test_a_tie_names_none(self):
        logs = {
            "a": rw.Log("a", "claude-code", texts=[(T0, "the same words in both chats here now")]),
            "b": rw.Log("b", "claude-code", texts=[(T0, "the same words in both chats here now")]),
        }
        self.assertIsNone(rw.match_text("the same words in both chats here now", logs, T0 + 5))

    def test_a_message_that_is_not_yet_written_is_not_in_the_chat(self):
        logs = {"cc-1": rw.Log("cc-1", "claude-code", texts=[(T0 + 1000, "a spring tide happens when the sun and moon line up")])}
        self.assertIsNone(rw.match_text("a spring tide happens when the sun and moon line up", logs, T0))

    def test_the_window_title_and_the_folder_the_script_gave_are_masked_out(self):
        self.assertEqual(rw.shingles("refsess:cc-1 /work/cc-2 tide table"), set())
        self.assertEqual(rw.shingles("big tide table here"), {"big tide table", "tide table here"})


class WithoutAppChatTest(unittest.TestCase):
    def test_a_chat_of_the_claude_app_with_no_stored_text_gets_no_time_from_the_ways_that_match_it(self):
        words = "feed the starter flour and water until it doubles in size"
        logs = {
            "cc-1": rw.Log("cc-1", "claude-code", marks=[T0], texts=[(T0, "a spring tide happens when the sun and moon line up")]),
            "ca-1": rw.Log("ca-1", "claude-app", marks=[T0 + 60], texts=[(T0, words)]),
        }
        readings = [
            rw.Reading(1, T0 + 10, "app", "x", "", "a spring tide happens when the sun and moon line up", Path("1.png"), "cc-1", ocr="a spring tide happens when the sun and moon line up"),
            rw.Reading(2, T0 + 20, "app", "x", "", words, Path("2.png"), "ca-1", ocr=words),
        ]  # fmt: skip
        ref = rw.Reference(T0, T0 + 120, {"cc-1": 60.0, "ca-1": 60.0}, 120.0, readings)
        got = rw.without_app_chat(ref, logs, gap=60.0)
        self.assertEqual(sorted(got), ["a", "c", "d"])
        self.assertAlmostEqual(got["c"].estimate_s["cc-1"], 60.0)
        self.assertAlmostEqual(got["c"].estimate_s["ca-1"], 0.0)
        self.assertAlmostEqual(got["d"].estimate_s["ca-1"], 0.0)
        self.assertAlmostEqual(got["a"].estimate_s["ca-1"], 0.0)
        # with the stored text of the chat, the same screen names it
        self.assertEqual(rw.match_text(words, logs, T0 + 20), "ca-1")


class ModelAnswerTest(unittest.TestCase):
    def logs(self):
        return {"cc-1": rw.Log("cc-1", "claude-code", texts=[(T0, "tides")]), "cx-1": rw.Log("cx-1", "codex")}

    def test_the_prompt_names_the_chats_by_letter_and_not_by_the_id_the_script_gave(self):
        prompt = rw.build_prompt(self.logs(), T0 + 1, "some screen")
        self.assertIn("A (Claude Code): tides", prompt)
        self.assertIn("B (Codex): (nothing yet)", prompt)
        self.assertNotIn("cc-1", prompt)
        self.assertIn("some screen", prompt)

    def test_a_picture_is_asked_about_without_a_screen_text(self):
        self.assertNotIn("Screen text", rw.build_prompt(self.logs(), T0, None))

    def test_the_letter_in_the_json_is_the_chat(self):
        self.assertEqual(rw.parse_answer('Sure. {"chat": "B"}', self.logs()), "cx-1")
        self.assertEqual(rw.parse_answer('{"chat": "a"}', self.logs()), "cc-1")

    def test_none_and_anything_else_is_no_chat(self):
        for text in ('{"chat": "none"}', '{"chat": "Z"}', "it is the tides chat", "", '{"chat": ', "{broken}"):
            self.assertIsNone(rw.parse_answer(text, self.logs()), text)


class ScoreTest(unittest.TestCase):
    truth = {"cc-1": 600.0, "cc-2": 300.0, "cx-1": 100.0}

    def test_the_error_is_the_estimate_less_the_truth_for_each_chat(self):
        sc = rw.score("x", {"cc-1": 660.0, "cc-2": 240.0}, self.truth)
        self.assertEqual(sc.error_s, {"cc-1": 60.0, "cc-2": -60.0, "cx-1": -100.0})
        self.assertAlmostEqual(sc.mean_abs_chat_error_s, 220 / 3)
        self.assertAlmostEqual(sc.run_error_pct, 100 * 220 / 1000)
        self.assertAlmostEqual(sc.total_error_pct, -10.0)

    def test_time_given_to_a_chat_that_was_not_visited_is_an_error(self):
        sc = rw.score("x", {**self.truth, "other": 50.0}, self.truth)
        self.assertAlmostEqual(sc.run_error_pct, 5.0)

    def test_a_reading_stands_for_the_gap_and_a_shared_reading_is_split(self):
        est = rw.estimate_from_labels([{"a": 1.0}, {"a": 0.5, "b": 0.5}, {}], 40.0)
        self.assertEqual(est, {"a": 60.0, "b": 20.0})

    def test_a_reading_of_no_chat_is_right_only_when_nothing_was_given(self):
        self.assertEqual(rw.reading_hit(None, {}), 1.0)
        self.assertEqual(rw.reading_hit(None, {"a": 1.0}), 0.0)
        self.assertEqual(rw.reading_hit("a", {"a": 0.5, "b": 0.5}), 0.5)

    def test_with_every_reading_kept_the_thinned_error_is_the_plain_error(self):
        shares = [{"a": 1.0}] * 30 + [{"b": 1.0}] * 10 + [{}] * 10
        truth = {"a": 1200.0, "b": 400.0}
        plain = rw.score("", rw.estimate_from_labels(shares, 40.0), truth).run_error_pct
        got = rw.thinned_error(shares, truth, 40.0, 40.0, random.Random(1), rounds=5)
        self.assertEqual(got, {"median": plain, "p90": plain})

    def test_fewer_readings_make_a_larger_error(self):
        rng = random.Random(3)
        shares = [{"a": 1.0} if i % 3 else {"b": 1.0} for i in range(600)]
        truth = {"a": 16000.0, "b": 8000.0}
        near = rw.thinned_error(shares, truth, 40.0, 40.0, rng)["median"]
        far = rw.thinned_error(shares, truth, 40.0, 640.0, rng)["median"]
        self.assertGreater(far, near)


class MeasuredRunTest(unittest.TestCase):
    def test_the_output_the_code_and_the_children_processor_time_are_given(self):
        ran = rw.run_measured(["/bin/cat"], b"hello")
        self.assertEqual((ran.stdout, ran.code), (b"hello", 0))
        self.assertGreaterEqual(ran.cpu_s, 0.0)

    def test_a_child_that_outlives_the_timeout_is_killed(self):
        ran = rw.run_measured(["/bin/sleep", "30"], timeout=0.3)
        self.assertLess(ran.wall_s, 10)
        self.assertNotEqual(ran.code, 0)


def fake_claude(folder: Path, reply: dict, code: int = 0) -> dict:
    """A `claude` on the PATH that reads its stdin and prints one result line."""
    script = folder / "claude"
    script.write_text(
        "#!/bin/sh\ncat > /dev/null\ncat <<'EOF'\n"
        + json.dumps({"type": "system"}) + "\n" + json.dumps(reply) + "\nEOF\n"
        + f"exit {code}\n",
        encoding="utf-8",
    )  # fmt: skip
    script.chmod(0o755)
    return {**os.environ, "PATH": f"{folder}:{os.environ['PATH']}"}


class AskClaudeTest(unittest.TestCase):
    def test_the_answer_its_money_and_its_tokens_are_read_from_the_result_line(self):
        with tempfile.TemporaryDirectory() as d:
            env = fake_claude(Path(d), {
                "type": "result", "result": '{"chat": "A"}', "total_cost_usd": 0.0012, "is_error": False,
                "usage": {"input_tokens": 10, "cache_creation_input_tokens": 3000, "cache_read_input_tokens": 5, "output_tokens": 9},
            })  # fmt: skip
            with mock.patch.dict(os.environ, env, clear=True):
                got = rw.ask_claude("which chat?", None)
        self.assertEqual((got.text, got.usd, got.tokens_in, got.tokens_out, got.error), ('{"chat": "A"}', 0.0012, 3015, 9, ""))

    def test_an_image_goes_in_the_message_as_base64(self):
        with tempfile.TemporaryDirectory() as d:
            seen = Path(d) / "stdin.json"
            script = Path(d) / "claude"
            script.write_text(f"#!/bin/sh\ncat > {seen}\necho '{{\"type\":\"result\",\"result\":\"x\"}}'\n", encoding="utf-8")
            script.chmod(0o755)
            image = Path(d) / "s.jpg"
            image.write_bytes(b"\xff\xd8abc")
            with mock.patch.dict(os.environ, {**os.environ, "PATH": f"{d}:{os.environ['PATH']}"}, clear=True):
                rw.ask_claude("which chat?", image)
            sent = json.loads(seen.read_text(encoding="utf-8"))
        parts = sent["message"]["content"]
        self.assertEqual([p["type"] for p in parts], ["image", "text"])
        self.assertEqual(parts[0]["source"]["media_type"], "image/jpeg")

    def test_a_missing_result_is_an_error_and_not_an_answer(self):
        with tempfile.TemporaryDirectory() as d:
            script = Path(d) / "claude"
            script.write_text("#!/bin/sh\ncat > /dev/null\nexit 3\n", encoding="utf-8")
            script.chmod(0o755)
            with mock.patch.dict(os.environ, {**os.environ, "PATH": f"{d}:{os.environ['PATH']}"}, clear=True):
                got = rw.ask_claude("q", None)
        self.assertEqual(got.text, "")
        self.assertIn("no result", got.error)


class Server(http.server.BaseHTTPRequestHandler):
    status = 200
    body: dict = {}
    seen: list = []

    def do_POST(self):
        length = int(self.headers["Content-Length"])
        Server.seen.append((self.path, self.headers.get("Authorization"), json.loads(self.rfile.read(length))))
        self.send_response(Server.status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(Server.body).encode())

    def log_message(self, format, *args):  # noqa: A002 - the name of the base class's parameter
        pass


class AskAppModelTest(unittest.TestCase):
    SECRET = "sk-test-secret-key-0123"

    @contextlib.contextmanager
    def app(self, status, body):
        Server.status, Server.body, Server.seen = status, body, []
        httpd = http.server.HTTPServer(("127.0.0.1", 0), Server)
        threading.Thread(target=httpd.serve_forever, daemon=True).start()
        with tempfile.TemporaryDirectory() as home:
            settings = Path(home) / "Library" / "Application Support" / "construct" / "settings.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(
                json.dumps({"model": {"base_url": f"http://127.0.0.1:{httpd.server_port}/v1", "model": "m", "api_key": self.SECRET}}),
                encoding="utf-8",
            )
            with mock.patch.dict(os.environ, {"HOME": home}):
                yield
        httpd.shutdown()
        httpd.server_close()

    def test_the_call_is_a_chat_completion_with_the_users_key_and_costs_its_tokens(self):
        reply = {"choices": [{"message": {"content": '{"chat": "A"}'}}], "usage": {"prompt_tokens": 2000, "completion_tokens": 10}}
        with self.app(200, reply):
            got = rw.ask_app_model("which chat?", None, "gpt-6-luna", (0.10, 0.50))
        path, auth, body = Server.seen[0]
        self.assertEqual(path, "/v1/chat/completions")
        self.assertEqual(auth, "Bearer " + self.SECRET)
        self.assertEqual(body["model"], "gpt-6-luna")
        self.assertEqual(got.text, '{"chat": "A"}')
        self.assertAlmostEqual(got.usd, (2000 * 0.10 + 10 * 0.50) / 1e6)

    def test_a_refusal_is_an_error_with_its_code_and_never_the_key(self):
        with self.app(429, {"error": {"code": "insufficient_quota", "message": "key " + self.SECRET}}):
            got = rw.ask_app_model("q", None, "gpt-6-luna", (0.10, 0.50))
        self.assertEqual(got.error, "HTTP 429 insufficient_quota")
        self.assertNotIn(self.SECRET, repr(got))

    def test_an_app_without_a_key_is_an_error_and_makes_no_call(self):
        with tempfile.TemporaryDirectory() as home:
            settings = Path(home) / "Library" / "Application Support" / "construct" / "settings.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(json.dumps({"model": {"base_url": "http://127.0.0.1:1/v1", "model": "m"}}), encoding="utf-8")
            with mock.patch.dict(os.environ, {"HOME": home}):
                got = rw.ask_app_model("q", None, "gpt-6-luna", (0.1, 0.5))
        self.assertIn("no model or key", got.error)


def make_run(folder: Path) -> Path:
    """A small run: two chats and Chrome, a person there for the first 300 s of each, and one
    stretch with nobody there; one reading in each, and one in the stretch with nobody."""
    run = folder / "run"
    (run / "readings").mkdir(parents=True)
    (run / "logs" / "cc-1").mkdir(parents=True)
    (run / "logs" / "cc-2").mkdir(parents=True)
    segs = [("chat", "cc-1", "present"), ("chat", "cc-2", "present"), ("idle", "chrome", "present"), ("chat", "cc-1", "away")]
    events = [{"t": T0, "ev": "session"}]
    t = T0
    for i, (kind, target, person) in enumerate(segs):
        events.append({"t": t, "ev": "seg_start", "i": i, "scene": "s", "kind": kind, "target": target, "person": person, "present_s": 0})
        t += 300
        events.append({"t": t, "ev": "seg_end", "i": i})
        t += 2
    events.append({"t": t, "ev": "end"})
    (run / "record.jsonl").write_text("".join(json.dumps(e) + "\n" for e in events), encoding="utf-8")
    shots = [(1, T0 + 100, rs.TERMINAL_BUNDLE, "refsess:cc-1"), (2, T0 + 400, rs.TERMINAL_BUNDLE, "refsess:cc-2"),
             (3, T0 + 700, "com.google.Chrome", "news"), (4, T0 + 950, rs.TERMINAL_BUNDLE, "refsess:cc-1")]  # fmt: skip
    for n, t, bundle, title in shots:
        (run / "readings" / f"{n:04d}.json").write_text(
            json.dumps({"n": n, "app": "x", "bundle": bundle, "pid": 1, "t_shot": t, "t_text": t, "title": title, "text": "words", "shot": f"{n:04d}.png"}),
            encoding="utf-8",
        )  # fmt: skip
    (run / "logs" / "cc-1" / "a.jsonl").write_text(claude_code_log([(T0 + 50, "prompt"), (T0 + 90, "end")]), encoding="utf-8")
    (run / "logs" / "cc-2" / "b.jsonl").write_text(claude_code_log([(T0 + 350, "prompt"), (T0 + 390, "end")]), encoding="utf-8")
    return run


class ReferenceTest(unittest.TestCase):
    def test_the_true_time_and_the_readings_are_those_of_the_present_person_only(self):
        with tempfile.TemporaryDirectory() as d:
            ref = rw.load_reference(make_run(Path(d)))
        self.assertEqual(ref.chat_s, {"cc-1": 300.0, "cc-2": 300.0})
        self.assertEqual(ref.present_s, 900.0)
        self.assertEqual([r.n for r in ref.readings], [1, 2, 3])  # the fourth was taken with nobody there
        self.assertEqual([r.truth for r in ref.readings], ["cc-1", "cc-2", None])

    def test_the_logs_of_each_chat_are_read_by_the_tool_of_the_chat(self):
        with tempfile.TemporaryDirectory() as d:
            logs = rw.read_logs(make_run(Path(d)))
        self.assertEqual(sorted(logs), ["cc-1", "cc-2"])
        self.assertEqual(logs["cc-1"].tool, "claude-code")
        self.assertEqual(logs["cc-1"].prompts, [T0 + 50])

    def test_way_b_with_the_front_window_known_every_second_is_the_best_the_way_can_do(self):
        with tempfile.TemporaryDirectory() as d:
            run = make_run(Path(d))
            ref, logs = rw.load_reference(run), rw.read_logs(run)
            present = [s for s in rs.stretches(rs.read_record(run / "record.jsonl")) if s.person == "present"]
            est = rw.exact_focus(ref, logs, present)
        # cc-1 is active for the first 240 s of its stretch and cc-2 from 200 s on, so the last 40 s
        # of the 240 are shared: 200 + 20
        self.assertAlmostEqual(est["cc-1"], 220.0, delta=1.0)

    def test_the_text_the_vision_tool_wrote_reaches_the_readings(self):
        # the tool names a screenshot by its file name, not by its path
        with tempfile.TemporaryDirectory() as d:
            run = make_run(Path(d))
            for n in (1, 2, 3, 4):
                (run / "readings" / f"{n:04d}.png").write_bytes(PNG_1X1)
            tool = Path(d) / "ocr"
            tool.write_text(
                "#!/bin/sh\n"
                'for f in "$@"; do\n'
                '  printf \'{"file": "%s", "text": "words on the screen", "lines": 1, "cpu_ms": 5, "wall_ms": 6}\\n\' "$(basename "$f")"\n'
                "done\n",
                encoding="utf-8",
            )
            tool.chmod(0o755)
            self.assertEqual(rw.main(["ocr", str(run), "--binary", str(tool)]), 0)
            ref = rw.load_reference(run)
            rw.attach_ocr(ref, run)
        self.assertEqual([r.ocr for r in ref.readings], ["words on the screen"] * 3)

    def test_an_ocr_file_with_none_of_the_screenshots_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            run = make_run(Path(d))
            (run / "readings" / "ocr.json").write_text(json.dumps({"9999.png": {"text": "x"}}), encoding="utf-8")
            with self.assertRaises(SystemExit):
                rw.attach_ocr(rw.load_reference(run), run)

    def test_the_cached_calls_are_not_made_again(self):
        with tempfile.TemporaryDirectory() as d:
            run = make_run(Path(d))
            ref, logs = rw.load_reference(run), rw.read_logs(run)
            cache = run / "readings" / "calls.jsonl"
            first = rw.Called(1, "cc-1", rw.Answer(text="x", usd=0.001))
            cache.write_text(json.dumps(first.to_json()) + "\n", encoding="utf-8")
            with mock.patch.object(rw, "call_model", side_effect=lambda r, *a: rw.Called(r.n, None, rw.Answer(text="y"))) as call:
                done = rw.run_model_way(ref.readings, logs, False, "haiku", cache, workers=2)
            mode = stat.S_IMODE(os.stat(cache).st_mode)
        self.assertEqual(sorted(done), [1, 2, 3])
        self.assertEqual(sorted(c.args[0].n for c in call.call_args_list), [2, 3])
        self.assertEqual(done[1].chat, "cc-1")
        self.assertEqual(mode, 0o600)


PNG_1X1 = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="
)


class EvaluateTest(unittest.TestCase):
    """The whole evaluation, on a small run, with a `claude` that always answers the first chat."""

    def run_evaluate(self, backends):
        with tempfile.TemporaryDirectory() as d:
            run = make_run(Path(d))
            readings = []
            ocr = {}
            for n in (1, 2, 3):
                png = run / "readings" / f"{n:04d}.png"
                png.write_bytes(PNG_1X1)
                ocr[png.name] = {"file": png.name, "text": "words on the screen " * 3, "cpu_ms": 200, "wall_ms": 300}
                readings.append({"t": T0 + n, "ev": "reading", "n": n, "app": "x", "shot_bytes": 10, "text_chars": 5, "nodes": 2, "shot_ms": 700, "text_ms": 30})
            (run / "readings" / "ocr.json").write_text(json.dumps(ocr), encoding="utf-8")
            with (run / "record.jsonl").open("a", encoding="utf-8") as f:
                f.writelines(json.dumps(r) + "\n" for r in readings)
            # `claude -p` adds 3600 tokens of its own to every call; a question of the way adds 5
            def result(tokens):
                return json.dumps({"type": "result", "result": '{"chat": "A"}', "total_cost_usd": 0.002,
                                   "usage": {"input_tokens": 0, "cache_creation_input_tokens": tokens, "output_tokens": 8}})  # fmt: skip

            script = Path(d) / "claude"
            script.write_text(
                f"#!/bin/sh\ncat > {d}/in\nif grep -q 'Chats:' {d}/in; then echo '{result(3605)}'; else echo '{result(3600)}'; fi\n",
                encoding="utf-8",
            )
            script.chmod(0o755)
            with mock.patch.dict(os.environ, {"PATH": f"{d}:{os.environ['PATH']}", "HOME": d}):
                return rw.evaluate_run(run, backends)

    @unittest.skipUnless(shutil.which("sips"), "needs sips, a tool of the Mac")
    def test_every_way_is_scored_and_costed_against_the_same_truth(self):
        got = self.run_evaluate(["haiku", "app"])
        self.assertEqual(got["truth_s"], {"cc-1": 300.0, "cc-2": 300.0})
        self.assertEqual(sorted(got["score"]), ["a", "b", "b-exact", "c", "d", "e-haiku", "f-haiku"])
        self.assertEqual(got["readings"], 3)
        self.assertAlmostEqual(got["gap_s"], 300.0)
        # the fake model always says A: the chat cc-1, so it is right for the first reading only
        self.assertAlmostEqual(got["hit"]["e-haiku"], 1 / 3)
        self.assertAlmostEqual(got["cost"]["e-haiku"]["usd_per_reading"], 0.002)
        # the same calls on the app's model: tokens less what `claude -p` adds, at the model's price
        on_app = got["cost"]["e-haiku"]["on_app_model"]
        self.assertEqual(on_app["tokens_in"], 5)
        self.assertAlmostEqual(on_app["usd_per_reading"], (5 * 0.10 + 8 * 0.50) / 1e6)
        # the app has no key here: that is said once, and no call is made for each reading
        self.assertIn("no model or key", got["cost"]["e-app"]["error"])
        self.assertIn("thin", got)
        self.assertEqual(list(got["thin"]["b"]), [str(i) for i in rw.INTERVALS_S])

    @unittest.skipUnless(shutil.which("sips"), "needs sips, a tool of the Mac")
    def test_the_tables_name_every_way_and_every_chat_and_say_what_was_not_measured(self):
        text = rw.render_tables(self.run_evaluate(["haiku", "app"]), 160)
        for needle in ("cc-1", "cc-2", "a. logs only", "b, front window known every second", "e. Vision text to a model (Haiku)",
                       "f. screenshot to a vision model (Haiku)", "Accuracy when the Claude app has no stored chat", "not measured: the app has no model or key set", "estimate from the Haiku calls", "money per day at 300 s", "money per day at 160 s", "1280 s"):  # fmt: skip
            self.assertIn(needle, text)
        # every row of a table has as many cells as its header
        for block in text.split("\n\n"):
            rows = [line for line in block.splitlines() if line.startswith("|")]
            if not rows:
                continue
            self.assertEqual({line.count("|") for line in rows}, {rows[0].count("|")}, block)

    def test_a_way_whose_every_call_failed_is_left_out_and_says_why(self):
        with tempfile.TemporaryDirectory() as d:
            script = Path(d) / "claude"
            script.write_text("#!/bin/sh\ncat > /dev/null\nexit 1\n", encoding="utf-8")
            script.chmod(0o755)
            run = make_run(Path(d))
            readings = run / "readings"
            ocr = {}
            for n in (1, 2, 3):
                (readings / f"{n:04d}.png").write_bytes(PNG_1X1)
                ocr[f"{n:04d}.png"] = {"text": "x", "cpu_ms": 1}
            (readings / "ocr.json").write_text(json.dumps(ocr), encoding="utf-8")
            with (run / "record.jsonl").open("a", encoding="utf-8") as f:
                f.write(json.dumps({"t": T0, "ev": "reading", "n": 1, "shot_ms": 1, "text_ms": 1}) + "\n")
            with mock.patch.dict(os.environ, {"PATH": f"{d}:{os.environ['PATH']}", "HOME": d}):
                got = rw.evaluate_run(run, ["haiku"])
        self.assertNotIn("e-haiku", got["score"])
        self.assertIn("no result", got["cost"]["e-haiku"]["error"])


if __name__ == "__main__":
    unittest.main()
