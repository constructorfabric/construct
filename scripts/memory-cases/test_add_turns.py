import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import add_turns as at  # noqa: E402

CASE = {
    "name": "c-1",
    "folder": "/home/eval/workspace",
    "steps": [{"messages": ["fix the Lantern export, ticket LAN-7 is open", "now close it"]}],
    "expect": [{"type": "project", "value": "Lantern", "details": []}],
    "forbid": [],
    "kinds": ["project"],
}


def writer_of(replies):
    return lambda prompt: json.dumps({"replies": replies})


class AddTurnsTest(unittest.TestCase):
    def test_a_reply_may_repeat_names_but_not_bring_new_ones(self):
        messages = CASE["steps"][0]["messages"]
        self.assertEqual(at.new_words("I fixed the Lantern export for LAN-7.", messages), [])
        self.assertEqual(at.new_words("Ask Marta about 14 July.", messages), ["Marta", "14", "July"])

    def test_the_turns_keep_the_prompts_and_the_case(self):
        good = ["The Lantern export is fixed.", "LAN-7 is closed now."]
        new = at.with_turns(CASE, writer_of(good), 0)
        at.check_same(CASE, new)
        turns = new["steps"][0]["turns"]
        self.assertEqual([t["role"] for t in turns], ["user", "tool", "assistant", "user", "assistant"])
        self.assertEqual(turns[1]["name"], "mcp__tracker__get_issue")
        self.assertEqual(json.loads(turns[1]["result"])["project"], "Lantern")
        self.assertNotIn("format", new)

    def test_a_reply_with_a_name_of_its_own_is_replaced_by_a_fixed_one(self):
        bad = ["Sent it to Marta.", "Closed on 3 May."]
        new = at.with_turns(CASE, writer_of(bad), 0)
        replies = [t["text"] for t in new["steps"][0]["turns"] if t["role"] == "assistant"]
        self.assertEqual(replies, at.FIXED[:2])

    def test_a_reply_list_of_the_wrong_length_is_not_used(self):
        new = at.with_turns(CASE, writer_of(["only one"]), 0)
        replies = [t["text"] for t in new["steps"][0]["turns"] if t["role"] == "assistant"]
        self.assertEqual(replies, at.FIXED[:2])

    def test_the_codex_format_goes_to_about_a_share_and_by_name_only(self):
        names = [f"case-{i}" for i in range(600)]
        picked = [n for n in names if at.bucket(n, "format", 6) == 0]
        self.assertTrue(70 < len(picked) < 130)
        again = [n for n in names if at.bucket(n, "format", 6) == 0]
        self.assertEqual(picked, again)

    def test_a_changed_label_is_refused(self):
        new = at.with_turns(CASE, writer_of(["ok one.", "ok two."]), 0)
        new["expect"] = []
        with self.assertRaises(ValueError):
            at.check_same(CASE, new)


if __name__ == "__main__":
    unittest.main()
