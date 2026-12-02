# Reference session

A script that plays a person at a Mac for hours with nobody there, and writes down what was in
front and when. The record is the true time that the ways of reading the screen are measured
against: how long the person really spent in each chat and each application.

It keeps real Claude Code, Codex and Claude app chats open in parallel, switches between them and
a Chrome window at random moments, types a small prompt now and then, and stays idle or "locked"
for a while. Only the Python standard library is used.

## Run it

```bash
python3 scripts/reference-session/reference_session.py plan --seed 7 --minutes 130
python3 scripts/reference-session/reference_session.py run --profile smoke
python3 scripts/reference-session/reference_session.py run --seed 7 --minutes 130 --quiet-s 1800 --attempts 3
python3 scripts/reference-session/reference_session.py report RECORD.jsonl -o report.md
python3 -m unittest discover -s scripts/reference-session
```

- `plan` prints the plan and touches nothing. The same seed and length give the same plan.
- `run --profile smoke` is a six-minute run for checking the setup.
- `run --dry-run` plays the plan on a fake Mac in no time, which is what the tests do.
- `--quiet-s 1800` starts the run only when the Mac has had no input for 30 minutes, and waits
  for that if it has not. If a person's input ends the run, `--attempts 3` drops everything that
  attempt kept (its folder is deleted) and waits for the next quiet time. The last attempt is
  kept, whatever ends it.
- A run writes `$REFSESSION_HOME/runs/<run>/` (default `~/agent/reference-session`):
  `record.jsonl`, `report.md`, `logs/` with a copy of the chat log files of the run, and
  `readings/` (below). Only `record.jsonl` and `report.md` belong in a repository.

Start it from a program that holds the grants below, and leave the Mac alone while it runs.

## The real run

`real-run/` holds the record and the report of one run of 2 hours 10 minutes, seed 7, on macOS
27.2.1 with Claude Code 2.1.331 and Codex 0.173.0: 52 segments, 36 prompts typed, 204 readings,
ended `done` with no `problem` event. A person was present for 2:00:21 and absent for 0:09:43.

- `real-run/record.jsonl` is the record as the script wrote it, except that the account name in
  the folder names of the Claude Code logs is written `me`.
- `real-run/report.md` is the report made from it: the true time per chat and per application.

The readings (screenshots, window texts), the chat logs and the Vision text stay on the Mac that
made them and are not in the repository. The Codex chat is started with
`check_for_update_on_startup=false`: an update prompt at start takes the first typed prompt as its
answer, and Codex upgrades itself and quits.

## What the Mac needs

- Accessibility and Automation of System Events for the program that starts the script. They are
  needed to move the pointer, type, and raise and size windows, and to read the text of a window.
  When one is missing the script says which and stops; it does not try to work around it.
- Screen Recording for the same program, for the screenshots (`--no-readings` runs without it).
- `claude` and `codex` signed in, the Claude app signed in, Google Chrome installed.
- An unlocked screen. The script holds the display awake with `caffeinate`. It never locks the
  Mac, because unlocking needs a password; a stretch of "locked" is only written in the record.

## What it touches

- Terminal windows it opens itself, named `refsess:<chat>`, that show the Claude Code and Codex
  chats. Each window runs the chat through a small relay, so a prompt reaches it through a socket
  and no key is pressed.
- A Chrome of its own, with a throw-away profile, which is removed at the end.
- The Claude app: one new session, and a few prompts typed into it, only while the app is the
  front window.
- The pointer, which it moves by one point and back at least every 20 s while a person is meant
  to be there, so that the last input is never older than the 120 s idle limit.

It stops, closes what it opened and writes the end of the record when it sees input it did not
make again and again (one stray input is only recorded; in a stretch of an absent person it cuts
the stretch there), when a window will not come to the front, or when something else holds the
front for long.
The chats use small prompts and the Claude Code chats use Haiku, because they cost quota. No key
is read or printed.

## The readings

At random moments, about every 40 s (the gaps are exponential, never shorter than 10 s or longer
than 160 s, from a generator of their own, so they never change the plan), the script keeps, while
the window it showed is in front:

- a screenshot of the main display (`screencapture`),
- the text of the front window, read through Accessibility: every value, title and description of
  the window's elements, once each, in the order of the tree (the Claude app and Chrome build that
  tree only for a client that asks, so the script asks),
- the front application and the title of its window.

They are written to `readings/<n>.png` and `readings/<n>.json` in the run's folder, which is made
private to the user, and **never** to the record or to a repository: a screenshot and a window
text can hold anything that was on the screen. The record gets a `reading` event with the sizes
and the times only. Nothing is read from a window that is not the one the segment shows.

## The record

`record.jsonl` has one JSON object a line, flushed as it is written. It holds times, targets and
counts, never what was on the screen or in a chat.

| event       | what it says                                                         |
| ----------- | -------------------------------------------------------------------- |
| `session`   | run id, seed, profile, idle limit, host versions                     |
| `chat_open` | a chat or window that was opened                                     |
| `seg_start` | a segment began: what is in front, what the person does, `present_s` |
| `seg_end`   | the segment ended: pointer moves made, the idle time at that moment  |
| `prompt`    | a prompt was typed into a chat (the number, not the text)            |
| `reading`   | a screenshot and a window text were kept: their sizes and times      |
| `chat_log`  | where the log file of a chat is, and its copy under the run          |
| `problem`   | something went wrong, and which step                                 |
| `end`       | why the run ended: `done`, or `abort-<reason>`                       |

A segment has one of three kinds of person:

- `present`: a person is at the computer. The script keeps making input.
- `away`: nobody is there. The script makes no input. The sampler still counts a person until
  the last input is 120 s old, so the first `present_s` seconds of the segment are present time;
  the rest is away time.
- `locked`: the screen is "locked". The script does not lock it; the record says nobody is there
  from the first second.

The time between segments, while the script raises the next window, is no one's.

## The report

`report.md` is made from the record alone: the person's time per chat and per application, the
time in front with nobody there, and the time of the scenes that the story's acceptance asks for:

- two Claude Code chats in turn for ten minutes each, which give ten minutes each and not twenty;
- one chat's agent working for a quarter of an hour while the person is in another chat, which
  gives those minutes to the other chat;
- Chrome for five minutes, which is no chat's time;
- a chat in front while nobody is there, and then a lock.

## Chat logs

The logs of a run are kept for comparing the ways of reading them against this record:

- Claude Code: `~/.claude/projects/<folder>/<session>.jsonl`, one folder per chat, under
  `$REFSESSION_HOME/work/<chat>`.
- Codex: `~/.codex/sessions/<year>/<month>/<day>/rollout-*.jsonl`, found by the folder of the
  session.
- Claude app: the conversation sits in the IndexedDB of the app. The script writes its place in
  the record; the prompts typed are counted in `prompt` events.
