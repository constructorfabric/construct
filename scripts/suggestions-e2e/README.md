# Suggestions, end to end

The script checks the suggestions on a Mac with the real tools, with one command. For each run of a scenario that is to give a card, it does five things:

1. It puts a request where the person would see it: a note from a colleague in a window, a comment of a PM on a tracker issue in Chrome, or an idea the person types into a Claude Code chat.
1. It waits for the suggestion that Construct makes of the request.
1. It presses Do it, the way the Suggestions page does.
1. It checks that the run used the skills the scenario expects.
1. It asks a judge model whether the final message meets the scenario's criteria.

A scenario can also check that a text gives no card: a task line in Notes, an old or answered request, a request in a chat the person did not open or far above what is in view. Such a run puts the text in front of the agent, waits until the agent has looked, and checks that no card came. One more scenario puts a chat page with many messages in Chrome, and checks that only the request to the person gives a card.

Four more scenarios check that a later record from another source revises a card. Each puts a colleague's request on a chat page in Chrome and waits for its card. Then the person notes in a Claude Code chat that they did it, that they declined it, that the colleague changed it, or that the colleague does not need it any more. The run checks that the card was closed, or changed in place with no second card.

It plays each scenario several times, prints one table, and exits non-zero when a scenario fails.

The steps are the ones of [Suggestions on a Mac, end to end](../../docs/suggestions-on-a-mac.md). The script makes them repeatable. It needs Python 3.11 or later, and nothing outside the standard library. The `python3` that comes with macOS is older; the script then says so and stops.

## Run it

```bash
mkdir -p ~/.config/construct
cp scripts/suggestions-e2e/settings.example.json ~/.config/construct/suggestions-e2e.json
python3 scripts/suggestions-e2e/suggestions_e2e.py list
python3 scripts/suggestions-e2e/suggestions_e2e.py check
python3 scripts/suggestions-e2e/suggestions_e2e.py run
python3 scripts/suggestions-e2e/suggestions_e2e.py run --only colleague-request-in-window --keep
python3 scripts/suggestions-e2e/suggestions_e2e.py judge ~/suggestions-e2e/runs/20261210-150000 --cut
python3 -m unittest discover -s scripts/suggestions-e2e
```

- `list` prints the scenarios. It touches nothing.
- `check` checks the settings, that the judge command is on the `PATH`, the grants and the agent socket. For a chat scenario it also checks that the chat command is on the `PATH` and its folder exists. It does not check Automation of TextEdit and the `away_app`: macOS asks for it during the first run, and that run stops with exit code 2 if nobody answers. For a `window`, `notes` or `page` scenario it also checks that the agent reads the text of windows now (`screen.text.state` of its `status` is `collecting`). When it does not, `check` and `run` say why and which grants the agent lacks, and nothing is planted. For a `page` scenario it checks that Google Chrome is in `/Applications`.
- `run` plays every scenario, or only the ones named with `--only`, `runs` times each, and each run of a scenario that is to give a card costs a Do it. A scenario that is to give a card passes when `passes` of its runs passed; one that is to give no card, or one card of several, passes only when every run passed, for a wrong card is a fault however rare. After each run the cards it made of the planted text are dismissed, so the list is as it was. With `--keep`, the cards stay in the list.
- `judge FOLDER` asks the judge again about the finished runs kept in a run's folder, with no Do it. With `--cut`, each final message is cut to its first line first: a good judge fails such a message, unless that line alone meets every criterion. The exit code is 0 when the judge passed every run, 1 when it failed one, and 2 when it did not answer.
- `--settings PATH` reads the settings from another file.
- The exit code of `run` is 0 when every scenario passed, 1 when one failed, and 2 when the Mac, the settings or the judge are not ready. The runs played before the stop are kept.

The tests play each scenario on a fake Mac and a fake agent, in no time. CI does not run them, so run them by hand.

## The settings

The settings file holds everything that belongs to one Mac and one person. The script and the scenarios hold no personal path or name.

| key        | what it is                                                                                                                                                                                                                                                          |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `words`    | The words put into the scenario texts, such as `{person}`. `person` must be the name the finder knows as the person's: a request starts a suggestion only when it asks the person, by name or in a message to them.                                                 |
| `skills`   | The skill of this Mac for each role a scenario names. For example, `history` is `search-history`, a skill in `~/.claude/skills`.                                                                                                                                    |
| `away_app` | The application the person moves to after reading the request. It is `Finder` by default.                                                                                                                                                                           |
| `work_dir` | Where each run keeps its folder.                                                                                                                                                                                                                                    |
| `socket`   | The agent socket. By default it is `construct/agent.sock` in the user's temporary folder.                                                                                                                                                                           |
| `judge`    | The judge command, as a list of strings. It reads the question on its input and prints its answer. By default it is `claude -p --model sonnet` with no tool (`--tools ""`), no MCP server (`--strict-mcp-config`) and no session kept (`--no-session-persistence`). |
| `runs`     | How many times each scenario is played, 3 by default.                                                                                                                                                                                                               |
| `passes`   | How many of those runs must pass for the scenario to pass, 2 by default.                                                                                                                                                                                            |
| `waits`    | The waits, in seconds. See the list below.                                                                                                                                                                                                                          |

A chat scenario can change two more keys:

- `chat`: the chat command, as a list of strings. By default it is `claude --model haiku` with no tool (`--tools ""`), no MCP server (`--strict-mcp-config`) and the default permission mode (`--permission-mode default`), so a chat started on a Mac where the bypass mode is the default does not stop to ask for it.
- `chat_dir`: the folder the chat runs in, `<work_dir>/chat` by default. Claude Code must trust it: run `claude` there once, answer Yes, and `/exit`.

The waits are:

- `read_s`: how long the agent may take to read the request. The request stays in front until the `last_read` of the agent's `status` is later than the moment it came to the front. The agent reads a window 5 seconds after it comes to the front, so this is about 5 seconds. A scenario whose request is not read in `read_s` fails.
- `chat_ready_s`: how long the chat may take to show its input line.
- `away_s`: how long the person stays at the `away_app` after the move. The agent reads that window too, and the read releases the held request. It keeps no new text when the window shows what it showed before, so `last_read` does not show that read, and the wait is fixed.
- `suggestion_s`: how long the card may take to be listed after the move. For a scenario that is to give no card, how long the agent may take to look after the move.
- `revision_s`: how long the card may take to be closed or changed after the later record is typed. A `closed` or `changed` run takes this long unless a second card comes, as it watches for one.
- `run_s`: how long a run of Do it may take.
- `judge_s`: how long the judge may take to answer.
- `poll_s`: how often the list is polled.

A scenario whose role has no skill in the settings, or whose text needs a word the settings do not have, stops the run before anything is planted.

## The scenarios

`scenarios.json` holds the scenarios:

| key           | what it is                                                                                                                        |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `name`        | The name in the table and for `--only`.                                                                                           |
| `way`         | Where the request is planted: `window`, `notes`, `page` or `chat`. See below.                                                     |
| `expect`      | `suggestion`: the planted request must become a card. `none`: no card. `one`, `closed` and `changed`: see below.                  |
| `title`       | The title of the window, the note or the page. It can use the words of the settings. A `chat` scenario has none.                  |
| `text`        | The request. It can use the words of the settings.                                                                                |
| `option`      | The option pressed on the card, `do_it`. Empty for `none` and `one`.                                                              |
| `skills`      | The roles of the skills the run must use. The settings name the skill of each. Empty for `none` and `one`.                        |
| `criteria`    | What the final message of a good run does, one sentence each. They can use the words of the settings and of the run.              |
| `others`      | Only on a `page`: the other messages, one line each, oldest first: of the open conversation, or the earlier comments of an issue. |
| `place`       | Only on a `page`: where the request sits, `shown` by default. See below.                                                          |
| `layout`      | Only on a `page`: `chat` by default, or `issue`. See below.                                                                       |
| `description` | Only on an `issue`: the description of the issue. It can use the words of the settings and of the run.                            |
| `revision`    | Only with `closed` and `changed`: the later record, typed into a Claude Code chat. See below.                                     |

The ways are:

- `window`: a TextEdit document in front, until the agent reads it.
- `notes`: a note in Notes, in a folder `suggestions-e2e` of its own, until the agent reads it. Its first line is the title.
- `page`: a page in a new Chrome window, until the agent reads it. The script serves it at `http://127.0.0.1` on a free port, because the agent reads a browser tab only when its address has a host. A chat page has the conversations on the left and the open conversation on the right; an issue page is below. Either opens at its newest message.
- `chat`: an idea typed into a real `claude` chat, through the relay of the [reference session](../reference-session/). Construct ignores a `claude -p` session, so the chat is interactive. The agent follows the chat's session log, so no window stays in front.

The places of a request on a page are:

- `shown`: the newest message of the open conversation, after the others.
- `unopened`: in a conversation the person did not open. It is on the page, as it is in a chat app, but out of the window, and the list on the left says "Direct messages (1 unread)".
- `scrolled`: the oldest message of the open conversation, with 80 neutral rows between it and the others, which are in view.

A page with the layout `issue` is an issue of a tracker of no real product: its key, drawn for the run (`PRJ-` and five digits), and the scenario's `title`, the fields state, assignee (the person) and priority, the `description`, and the activity. The activity has the `others` and then the request as comments, oldest first, each written `author: text` in the scenario, by someone other than `{person}`, and shown with its author and how long ago it was written. The request is the newest, in view, written 5 minutes ago. No comment is marked as the person's own: on a real tracker, a comment that showed "Edit comment" to the person was read by the agent as the person's own, and gave no card. Its place is `shown`.

A `one` scenario is a page with the request in view among other messages: requests to someone else, an old one, an answered one, a task line. It passes when the request gives exactly one card and no other message gives one.

A `closed` or `changed` scenario waits for the card of the request, as a `suggestion` one does, and presses nothing on it. Then it types the `revision` into a Claude Code chat, as a `chat` scenario types its idea: another source than the request, which is therefore not a `chat` one. The revision must hold `{run}`, so that it is about the same request. It watches the list for the whole `revision_s`, as a second card of the revision may come a pass after the first card changed. The run passes when, at the end, the card's id is not in `suggestions-all` any more (`closed`), or its quote shows words of the revision that the request does not have (`changed`), and when no other card came of the request or of the revision meanwhile. A run with such a card gets `another card`, and the scenario then fails whatever its other runs got. A closed card is not listed any more, so it is not dismissed after the run.

The text of a scenario that expects `suggestion`, `closed` or `changed` must hold `{colleague}` and `{run}`. On every run the script puts there a made-up colleague who never asked with that text before (never with the person's own first name) and a four-digit number, for example "for my report 4821 … Thanks, Iris Lind". The agent never suggests a request again once it was dismissed or closed: the id of a suggestion is who asks and what, and the agent's summary of what does not always keep the number. An idea is the person's own, so only that summary keeps its card new: when it drops both the number and the colleague, the run gets the id of a card that was dismissed before, and fails with no card. The colleagues who asked are in `<work_dir>/asked.txt`, a line each: the colleague, a tab and the text of the scenario as a JSON string. Scenarios with the same text share their colleagues: the same request from the same colleague would get the id of the earlier card. A colleague with no text on the line counts for every text. A text has 400 colleagues (380 when the person's first name is on the list), and when all have asked with it, its run stops.

The text of a scenario that is to give no card, or one card, must hold `{run}`: a card that came by mistake is dismissed, and the agent would not suggest the same text again, so the next runs would hide the fault. Two more words change on every run: `{other}`, a second colleague with another first name, for the messages around the request, and `{week_ago}`, the day a week before today, written as a chat writes it ("Thursday, 4 December"). `{key}` is the key of the issue a page shows. No two runs of one session get the same number or the same key: the agent would take the request of one run for the issue of another, which it already suggested.

The runs of one text differ only in these words, so a card of an earlier run matches the planted text of a later one. A card is the run's own only when it names the run: it is from the run's colleague, or its quote, its summary or what one of its options does holds the run's number. A card that comes late for an earlier run of the session, or for a colleague who asked with the text in an earlier session, is dismissed when a run that waits for its card, or looks for cards, lists it, and no Do it is pressed on it. A run that waits for its card goes on waiting, and a run that is to give no card does not count it. The row of the run it came in says whose it was, for example `late card of run 1 after 300 s` after the time, seconds after that run's move. The result of that earlier run does not change. A run that waits for its card also dismisses a card of its text that names no run, as `a card that names no run`.

Each card stays in the agent's suggestions file after it is dismissed, and the agent keeps at most 500 suggestions in any state. Each run of a scenario uses one of them for good, so a scenario uses `runs` of them.

A card is the planted one when it is new since the run started, and when at least half of the words of its quote are in the planted text. A run passes when the card came, the run ended `done`, its `run.skills` holds every skill the scenario expects (the skills that the run called with the Skill tool), and the judge passed it.

No card counts only once the agent has looked at the request. The agent makes cards in passes, about 20 seconds apart, and lists each in the `suggestions.recent` of its `status`: when it ended, how many records it asked about (`asked`), whether the answer was missing (`missing`), how many answers could not be read (`unreadable`), and how many records it put back (`put_back`) or gave up (`given_up`) because of that. A pass asks about every record queued while it runs, and the agent queues a window's text when it reads it. So the first pass that ended after the `last_read` of the request, asked about records and got an answer looked at the request. When an answer cannot be read, the agent asks once more in the same call; a second answer that is read counts. With no answer, or with records put back after two answers that could not be read, the records wait for the next pass. When that pass gave up records, the run fails: the agent drops a record it could not read in two passes. The script also waits until `suggestions.held_now` is no higher than before the run: a held request is still to be looked at. A run that does not get there in `suggestion_s` fails, and says what it waited for. Then each card that is new since the run started is matched to the planted messages, in the same way as above. A card that matches none does not count. A card from the person's other work whose quote shares half its words with a planted message counts, and fails the run.

## The judge

After a run ends `done`, the script starts the judge command once, in the empty folder `<work_dir>/judge/` and not in the run's folder. It goes without the variables the agent takes from the runs it starts: `ANTHROPIC_*`, `CLAUDE_CODE_*`, `CLAUDECODE` and `ELECTRON_RUN_AS_NODE`. It gives the judge a question that holds the planted request, the criteria with the words of the run, the skills the run called and its final message. With the default command, the judge has no tool to read anything else, such as a session log, and keeps no session, so Construct has nothing of it to read.

The answer must hold one JSON object, `{"reason": "…", "verdict": "pass" or "fail"}`. The judge is asked for the reason first, criterion by criterion, and then for the verdict that follows from it: with the verdict first, it gave a verdict and then argued against it. An answer with no such object, or a verdict that is neither word, is a fail. A judge command that fails, or does not answer in `judge_s`, stops the script with exit code 2 after the card of that run is dismissed: the judge is not ready. The table says `not judged` for that run, and for its scenario unless it passed already.

## What the Mac needs

- Construct Browser installed and its agent running, with Accessibility granted and collection agreed in the app.

- Claude Code signed in. Do it and the judge run the real `claude -p`, so a run costs quota.

- Accessibility and Automation, granted to the program that starts the script:

  - Accessibility, to move the pointer;
  - Automation of System Events, TextEdit, Notes, Google Chrome and the `away_app`, to raise and close windows.

  When one is missing, the script says so and stops with exit code 2.

- For a chat scenario, a chat folder that Claude Code trusts.

- For a page scenario, Google Chrome in `/Applications`.

- An unlocked screen. The agent reads a window only while the screen is unlocked and the last input is at most 2 minutes old. The script moves the pointer by one point and back every 20 seconds, so the last input stays fresh.

## What it touches

- A TextEdit document for each window scenario, in the run's folder. It is shown until the agent reads it, then the `away_app` is brought to the front, and the document is closed and deleted. TextEdit then quits when it has no other document open.
- A note in Notes for each notes scenario, in the folder `suggestions-e2e`. The folder is made when it is missing, and deleted with the note once the agent read it. Notes keeps them in Recently Deleted for 30 days, and with iCloud, syncs them to the person's other devices.
- A Chrome window for each page scenario, with a page the script serves on `127.0.0.1` alone. Once the agent read it, its tabs are closed and the server stops. Chrome keeps the page in its history.
- A `claude` chat in `chat_dir` for each chat run. It ends with `/exit` when the run ends. Its message costs quota, and Claude Code keeps its session in `~/.claude/projects`.
- The pointer, which it moves by one point and back.
- The person's agent, through the lines that the Suggestions page sends: `suggestions-all`, `suggestion-run` and `suggestion-dismiss`.
- Do it, which runs with the person's skills and connected tools. The requests ask for an answer only, to write no file and to send nothing. Read a new scenario's text with that in mind.
- The judge, a `claude -p` in `<work_dir>/judge/`. Claude Code keeps an empty project folder for it in `~/.claude/projects`, the same one on every run.

Leave the Mac alone until the script prints "the Mac is free": about 20 seconds after a window, notes or page scenario starts, and as soon as a chat one has typed the idea. A `closed` or `changed` scenario says it once the revision is typed, after the card came; when no card came, the run ends with nothing more put. When something else holds the front and the window cannot be raised again, the run stops with exit code 2. After that line the script only waits for the card, the run or the agent's look, and moves nothing. A card the agent makes of the person's own work meanwhile does not match the planted text, and does not count.

## The run's folder

Each run writes `<work_dir>/runs/<time>/`. The folder is private to the user. It holds:

- `report.md`: the table, with a line for each scenario that says how many of its runs passed;
- `results.json`: each run with its request, its criteria, its card and its run, including the final message, and the judge's verdict.

A final message can hold anything the run read. Neither file belongs in a repository.
