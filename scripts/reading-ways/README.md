# Ways of reading the time in a chat

Six ways of telling how long a person was in each AI chat, scored against the reference time of a
run of `scripts/reference-session`. `report.md` has the numbers and the choice made from them.
Only the Python standard library is used, and Swift for the Vision tool.

| way | what it reads                                                                                                        |
| --- | -------------------------------------------------------------------------------------------------------------------- |
| a   | the chat logs only, as `agent/src/activity/rules.rs` counts today                                                    |
| b   | the front application and the person's own events: a minute goes to a chat only while that tool's window is in front |
| c   | the text of the front window, read through Accessibility, matched with the stored chats                              |
| d   | a screenshot read with Apple Vision, matched with the stored chats                                                   |
| e   | the Vision text only, sent to a model the way the chats are sent                                                     |
| f   | the screenshot sent as an image to a vision model                                                                    |

For b, a session is active in a five-minute window that holds the person's prompt or the final
answer of the agent (the end of its turn, not its steps), and a minute in front of a tool is shared
evenly among that tool's active sessions. The same moments are used for c to f.

## Run it

```bash
swiftc -O scripts/reading-ways/ocr.swift -o /tmp/ocr
python3 scripts/reading-ways/reading_ways.py ocr RUN --binary /tmp/ocr
python3 scripts/reading-ways/reading_ways.py evaluate RUN --out numbers.json --backends haiku app
python3 scripts/reading-ways/reading_ways.py tables numbers.json --interval 40
python3 -m unittest discover -s scripts/reading-ways
```

`RUN` is a run folder of `reference_session.py`, with its `record.jsonl`, `logs/` and `readings/`.

- `ocr` writes `readings/ocr.json`, the text Vision found in each screenshot, by file name.
- `evaluate` scores every way against the reference time and writes the numbers. It writes nothing
  else into the repository. Each model call is kept in `readings/calls-*.jsonl`, so that a second
  run does not pay again.
- `--backends haiku` asks Haiku through `claude -p`. `--backends app` asks the app's own model
  with the key in the app's settings file, which is read in the process and never printed. When
  that model cannot be called, the way is left out and the reason is written, once.
- `tables` prints the tables of the report from those numbers: accuracy per chat, the same for
  the ways that match a screen to stored chats when the Claude app has no stored chat, the cost,
  and the error when the readings are fewer. `--interval` adds the money per day at that mean
  interval.

## What stays out of the repository

The readings of a run (`readings/*.png`, `readings/*.json`, `ocr.json`, the call files) and the
chat logs hold what was on the screen. They stay in the run folder, which is deleted after the
report is written. Only `record.jsonl` and the report are kept.
