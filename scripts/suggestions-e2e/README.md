# Suggestions, end to end

The script checks the suggestions on a Mac with the real tools, with one command. For each scenario it does five things:

1. It puts a request where the person would see it.
1. It waits for the suggestion that Construct makes of the request.
1. It presses Do it, the way the Suggestions page does.
1. It checks that the run used the skills the scenario expects.
1. It prints one table, and exits non-zero when a scenario fails.

The steps are the ones of [Suggestions on a Mac, end to end](../../docs/suggestions-on-a-mac.md). The script makes them repeatable. It needs Python 3.11 or later, and nothing outside the standard library. The `python3` that comes with macOS is older; the script then says so and stops.

## Run it

```bash
mkdir -p ~/.config/construct
cp scripts/suggestions-e2e/settings.example.json ~/.config/construct/suggestions-e2e.json
python3 scripts/suggestions-e2e/suggestions_e2e.py list
python3 scripts/suggestions-e2e/suggestions_e2e.py check
python3 scripts/suggestions-e2e/suggestions_e2e.py run
python3 scripts/suggestions-e2e/suggestions_e2e.py run --only colleague-request-in-window --keep
python3 -m unittest discover -s scripts/suggestions-e2e
```

- `list` prints the scenarios. It touches nothing.
- `check` checks the settings, the grants and the agent socket. It does not check Automation of TextEdit and the `away_app`: macOS asks for it during the first run, and that run stops with exit code 2 if nobody answers. It also checks that the agent reads the text of windows now (`screen.text.state` of its `status` is `collecting`). When it does not, `check` and `run` say why and which grants the agent lacks, and nothing is planted.
- `run` plays every scenario, or only the ones named with `--only`. After a scenario the card is dismissed, so the list is as it was. With `--keep`, the card stays in the list.
- `--settings PATH` reads the settings from another file.
- The exit code is 0 when every scenario passed, 1 when one failed, and 2 when the Mac or the settings are not ready.

The tests play each scenario on a fake Mac and a fake agent, in no time. CI does not run them, so run them by hand.

## The settings

The settings file holds everything that belongs to one Mac and one person. The script and the scenarios hold no personal path or name.

| key        | what it is                                                                                                                                                                                                          |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `words`    | The words put into the scenario texts, such as `{person}`. `person` must be the name the finder knows as the person's: a request starts a suggestion only when it asks the person, by name or in a message to them. |
| `skills`   | The skill of this Mac for each role a scenario names. For example, `history` is `search-history`, a skill in `~/.claude/skills`.                                                                                    |
| `away_app` | The application the person moves to after reading the request. It is `Finder` by default.                                                                                                                           |
| `work_dir` | Where each run keeps its folder.                                                                                                                                                                                    |
| `socket`   | The agent socket. By default it is `construct/agent.sock` in the user's temporary folder.                                                                                                                           |
| `waits`    | The waits, in seconds. See the list below.                                                                                                                                                                          |

The waits are:

- `read_s`: how long the agent may take to read the request. The request stays in front until the `last_read` of the agent's `status` is later than the moment it came to the front. The agent reads a window 5 seconds after it comes to the front, so this is about 5 seconds. A scenario whose request is not read in `read_s` fails.
- `away_s`: how long the person stays at the `away_app` after the move. The agent reads that window too, and the read releases the held request. It keeps no new text when the window shows what it showed before, so `last_read` does not show that read, and the wait is fixed.
- `suggestion_s`: how long the card may take to be listed after the move.
- `run_s`: how long a run of Do it may take.
- `poll_s`: how often the list is polled.

A scenario whose role has no skill in the settings, or whose text needs a word the settings do not have, stops the run before anything is planted.

## The scenarios

`scenarios.json` holds the scenarios:

| key      | what it is                                                                     |
| -------- | ------------------------------------------------------------------------------ |
| `name`   | The name in the table and for `--only`.                                        |
| `way`    | Where the request is planted. `window` is a TextEdit document in front.        |
| `expect` | `suggestion`: the planted request must become a card.                          |
| `title`  | The title of the window. It can use the words of the settings.                 |
| `text`   | The request. It can use the words of the settings.                             |
| `option` | The option pressed on the card, `do_it`.                                       |
| `skills` | The roles of the skills the run must use. The settings name the skill of each. |

The text of a scenario that expects a card must hold `{colleague}` and `{run}`. On every run the script puts there a made-up colleague who never asked before (never with the person's own first name) and a four-digit number, for example "for my report 4821 … Thanks, Iris Lind". The agent never suggests a request again once it was dismissed or closed: the id of a suggestion is who asks and what, and the agent's summary of what does not always keep the number. The colleagues who asked are in `<work_dir>/asked.txt`; there are 400 (380 when the person's first name is on the list), and when all have asked, the run stops.

Each card stays in the agent's suggestions file after it is dismissed, and the agent keeps at most 500 suggestions in any state. A run of the script uses one of them for good.

A card is the planted one when it is new since the scenario started, and when at least half of the words of its quote are in the planted text. The run passes when it ends `done` and its `run.skills` holds every skill the scenario expects. These are the skills that the run called with the Skill tool.

A scenario passes when the card came and the run passed. The judge column stays `-` until a judge checks the result.

## What the Mac needs

- Construct Browser installed and its agent running, with Accessibility granted and collection agreed in the app.

- Claude Code signed in. Do it runs the real `claude -p`, so a run costs quota.

- Accessibility and Automation, granted to the program that starts the script:

  - Accessibility, to move the pointer;
  - Automation of System Events, TextEdit and the `away_app`, to raise and close windows.

  When one is missing, the script says so and stops with exit code 2.

- An unlocked screen. The agent reads a window only while the screen is unlocked and the last input is at most 2 minutes old. The script moves the pointer by one point and back every 20 seconds, so the last input stays fresh.

## What it touches

- A TextEdit document for each window scenario, in the run's folder. It is shown until the agent reads it, then the `away_app` is brought to the front, and the document is closed and deleted. TextEdit then quits when it has no other document open.
- The pointer, which it moves by one point and back.
- The person's agent, through the lines that the Suggestions page sends: `suggestions-all`, `suggestion-run` and `suggestion-dismiss`.
- Do it, which runs with the person's skills and connected tools. The requests ask for an answer only, to write no file and to send nothing. Read a new scenario's text with that in mind.

Leave the Mac alone until the script prints "the Mac is free", about 20 seconds after a scenario starts. When something else holds the front and the window cannot be raised again, the run stops with exit code 2. After that line the script only waits for the card and the run, and moves nothing.

## The run's folder

Each run writes `<work_dir>/runs/<time>/`. The folder is private to the user. It holds:

- `report.md`: the table;
- `results.json`: each scenario with its card and its run, including the final message.

A final message can hold anything the run read. Neither file belongs in a repository.
