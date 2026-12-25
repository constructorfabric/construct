# Suggestions on a Mac, end to end

This page shows how to repeat the suggestions path on a Mac with the real tools: the real windows,
the real Claude Code chat and the real `claude` command. It also records one full run of the path, with
the time from a message to a suggestion for each way in, and the two steps that need a ticket skill:
Create a task, which failed on the first try and worked on the second, and Implement it.

The run was made on macOS 27.2.1 with Claude Code 2.1.331 and Construct build `326f5f3`, on
2026-12-06. The names, the places and the messages in the pictures are made up for the run.

## What you need

- A Mac with Apple Silicon and Construct installed with `scripts/install-mac.sh`, so that the
  Accessibility grant stays between builds (see the README).
- Accessibility granted to the agent (it reads the text of a window through it), and collection agreed in
  the app.
- Claude Code installed and signed in. Suggestions run the real `claude` command; nothing stands in for it.
- You at the computer for the window ways in. The agent reads a window only while the screen is
  unlocked and the last key or mouse move was at most 2 minutes ago.
- For Create a task: a skill whose name has `create-ticket`, `create-task` or `create-issue` in it, in
  `~/.claude/skills` or in `.claude/skills` of the folder the run uses, and a working connection to
  your tracker. Read [Which folder a run takes](#which-folder-a-run-takes) before you count on it.

## Look at the agent from a shell

The Suggestions page and the shell talk to the same agent socket, so a shell can show what the page shows
and press the same buttons.

```sh
export TMPDIR=$(getconf DARWIN_USER_TEMP_DIR)
sock="$TMPDIR/construct/agent.sock"

# every suggestion, as JSON
printf 'suggestions-all\n' | nc -U "$sock"

# the folder, the skills and the saved preferences the run of an option would use; answers at once
printf 'suggestion-preview {"id":"<id>","option":"do_it"}\n' | nc -U "$sock"

# what the buttons send: answers when the run has ended
printf 'suggestion-run {"id":"<id>","option":"do_it"}\n' | nc -U "$sock"
printf 'suggestion-reply {"id":"<id>","reply":"<your reply>"}\n' | nc -U "$sock"

# a suggestion that has nothing to run (only `add_item` and `dismiss`): run what you type
printf 'suggestion-run {"id":"<id>","option":"instruct","instruction":"<what to do>"}\n' | nc -U "$sock"
printf 'suggestion-preview {"id":"<id>","option":"instruct","instruction":"<what you have typed so far>"}\n' | nc -U "$sock"
```

`<id>` is the 16 characters in the `id` field of a suggestion. The `option` is one of `do_it`,
`create_task`, `add_item`, `implement`, `log_time` and `dismiss`; a suggestion lists the ones it has in
`choices`. A seventh value, `instruct`, is in no `choices`: it is the option of what you type for a
suggestion whose `choices` hold nothing to run, and it is the only one that takes an `instruction` (the other options take none, and
`instruct` needs one). The instruction is up to 4000 characters, as is a reply. A link in it counts as a link
of the request for the folder the run uses, so `suggestion-preview` with the words typed so far says
where they would run. A suggestion that has an option to run does not take one, and one that has a finished
run takes a reply instead. When a run ends, its final message is in `run.message` of the answer.

The log is `~/Library/Logs/construct-agent.log`. A line `suggestions: 1 turns, 1 new, ...` says that a
message was looked at and one new suggestion was made. When something was found and not kept, the line ends
with how many and why: `1 of an earlier day left out` or `1 not for the person left out`. The text of a
window is never in the log.

To time a way in, poll `suggestions-all` every 2 seconds from the moment the message is shown, and write
down the first poll that lists the new suggestion. That poll can be up to 2 seconds late, and so is every
"listed" time below.

## The three ways in

Each way ends in a card on the **Suggestions** page. The card says where the request was seen
(**Seen in Window text** or **Seen in Claude Code**), quotes it, and lists what can be done.

The agent tells the finder who you are: the name of your own node in your profile, and the full
name and the login of your account on this Mac. A request starts a card only when it asks you: by your name, with a mention, in a
message to you, or as a task assigned to you. "We need to do X" and a request to someone else start
none, and the card says who asks you to do what. An idea starts a card only when it is your own.

A request is held at the moment it is read: no card shows it, and the **Suggestions** page and its count
do not count it. What you do next decides. If the next records show you answering or doing it (a reply in
the same chat, a session or a window about it), it is closed and never shown. If they show you on other
work (another window, application or session), the card appears at once, and says where it was seen. This
needs no new text: a window whose text has not changed since it was last read still tells that you are in
it, with its place and the time and nothing else kept. A place is the application, the window title and the
address, without an unread counter such as "(3)" or a spinner glyph. Opening the Suggestions page of the app
counts as being somewhere else too, with its place and the time only: the text of the app's own windows is
never read. Such a mark releases only a request that was read from a window; one that was typed in a
session is left to the finder, and so is one whose window still has a record waiting. An application whose
title never changes (a chat) is one place for all its conversations, so a move between them counts only
when the text read there no longer holds the words of the request, as they were on the screen. A pass
runs every 20 seconds while records are waiting (`CONSTRUCT_SUGGEST_EVERY_SECS` sets it). With nothing else read it stays held: there is no waiting time,
and a restart of the agent keeps it held. A held request is closed only when the finder says it was done
or withdrawn; an answer with no verdict never loses it. The times below were taken before this, when a card was listed as soon as the message was read. In the
`status` of the agent, `suggestions.held_now` is how many are held, and each pass says how many it held
(`held`), showed (`released`) and closed before they were shown (`closed_held`). A suggestion you asked
for yourself, and an idea, is a card at once. A window that is read again before a pass has asked about
it keeps only its newest read in the queue (`superseded` counts the older ones). When the model could not
be reached, the passes that follow make one call each until the queue is empty, so the records that waited
do not all go out at once.

| Way in                                                   | Message shown or sent                       | Suggestion listed | Message to suggestion |
| -------------------------------------------------------- | ------------------------------------------- | ----------------- | --------------------- |
| Short request in a window (TextEdit)                     | window in front 09:34:56 UTC, read 09:35:06 | 09:35:31          | 35 s                  |
| Story in a tracker, in a new Chrome window               | window in front 09:44:30, read 09:44:42     | 09:45:12          | 42 s                  |
| Long message in a Claude Code chat, run 1 (Wi-Fi how-to) | Enter pressed 09:06:57                      | 09:08:04          | 66 s                  |
| Long message in a Claude Code chat, run 2 (bin notice)   | Enter pressed 09:23:00                      | 09:23:57          | 56 s                  |
| Short message in a Claude Code chat, with a repo link    | Enter pressed 10:27:30                      | 10:27:51          | 21 s                  |

### 1. A short request in a window

1. Open a window with the request and leave it in front. In the run it was a TextEdit document with
   this text, and nothing else:

   > Hi, could you write a two-line reminder for the Linden Court noticeboard about the courtyard lights
   > being off on Sunday, and send it to me before Saturday evening? Thanks, Nora

1. Stay at the Mac. The agent waits until the window has been in front for 5 seconds, then reads it at
   random moments, about every 30 seconds on average. The settings can change both numbers. It reads
   only while you are there: if the last key or mouse move is more than 2 minutes old, nothing is read.

1. Open **Suggestions**. The suggestion was listed 35 seconds after the window came to the front; the
   agent had read the window 10 seconds after it came to the front.

1. Close the document without saving it.

![The suggestion made from the TextEdit window](suggestions-on-a-mac/short-request-suggestion.png)

The card quotes the request, and shows **Do it**, **Create a task in the tracker** and **Dismiss**.

### 2. A story in Chrome with a colleague's comment

1. Open a story of your tracker in Chrome, with a colleague's comment in it, in a new window, and leave it
   in front. The run opened the link of the comment, so that the page scrolled to it.
1. Wait as in the first way. The agent read the window 12 seconds after it came to the front, and the
   suggestion was listed 42 seconds after.
1. The card quotes the colleague's comment, and it has **Implement it** next to **Do it**, because the
   story is a task of the tracker and a suggestion that is about a task offers **Implement it** and not
   **Create a task**.

There is no picture of this card. The story and the comment are real ones of the person whose Mac was
used, so the card holds a colleague's name and a task id; nothing from it is published.

### 3. A long message in a Claude Code chat

1. Start `claude` in a folder you trust, and send one long message that ends with the request. The two
   runs used messages of about 16,000 characters, made up of notes about a residents' board. They are the
   same but for the request at the end:
   [run 1](suggestions-on-a-mac/long-message-run-1.txt) asks for a five-line how-to for resetting
   a guest Wi-Fi router, and [run 2](suggestions-on-a-mac/long-message-run-2.txt) asks for this:

   > Could you write a three-line notice for the noticeboard about the bin collection days over the
   > holidays, in plain words, and send it to me by Friday?

   The agent does not read a window for this. It follows the session log of Claude Code, as it does for
   any chat.

1. Write down the time of the Enter key, and poll as above. The suggestion was listed 66 seconds after
   Enter in run 1 and 56 seconds in run 2. In both runs the chat was a real `claude`, in a terminal that a
   script drove (see the notes at the end).

![The suggestion made from the Claude Code chat in run 2](suggestions-on-a-mac/long-message-suggestion.png)

In both runs the suggestion is about the request at the end of the message, not about the notes before it.

## Do it, and a reply in the same session

**Do it** starts a run: the agent starts `claude -p` in a folder, with the request, what Construct knows
about the work, and the skills and tools of the person. The run ends with a short final message.

- The first **Do it**, on the Wi-Fi how-to suggestion of run 1, was sent with the agent command
  `suggestion-run`, the same line the button sends. It took 14 seconds, and the card showed the final message.
- A reply goes on in the same session of Claude Code. The reply was sent with `suggestion-reply`, again the
  line the button sends, and it took 10 seconds. The final message then said that line 2 had changed as the
  reply asked, and what was still left to do.
- A second **Do it**, on the card of the bin collection notice, was pressed on the button itself, through
  the Accessibility interface of macOS (a press on the button, no mouse move and no keystroke), while the
  window was behind other windows. It took 30 to 42 seconds.

![The top of the card after Do it and a reply](suggestions-on-a-mac/do-it-top.png)

![The end of the final message, and the box for the next reply](suggestions-on-a-mac/do-it-final-message-end.png)

One line of the card is covered with a black bar, because it held a fact about the person whose Mac was
used. There is no picture of the **Running** state: the capture for it did not start, and it was not
repeated.

**Do it can use the tools the person has connected to Claude Code.** The second **Do it**, on the bin
collection notice, made a draft in a mail account that Claude Code is connected to. The draft had no
recipient and was not sent. There is no picture of that run, because the link to the draft holds the address
of the account. Run **Do it** on a Mac where the connected tools are ones you do not mind a test using.

## Create a task, and Implement it

**Create a task** starts a run that makes a ticket in the person's tracker with the person's own skill.
**Implement it** takes the place of Create a task on the card once a task is linked, and starts a run that
does the work of that task.

### The first try failed

Create a task, pressed on one of the cards of the first runs, made no ticket. The run ended in
15 seconds with this final message (the name of the tracker is left out, and so is the text of the
suggested task, marked with `[...]`):

> I didn't create the task. This folder has no skill for creating a ticket, and you told me not to call the
> tracker directly. [...]
>
> The tracker connection also failed: the server rejected its Authorization header with HTTP 401. That
> would block a direct call even if I had made one.
>
> [...]
>
> What I need from you:
>
> - A ticket-creation skill for this folder, or the task made by hand.
> - A fix for the tracker token, if you want me to use that connection later.

![The end of the final message of the first Create a task](suggestions-on-a-mac/create-task-result.png)

The agent does what its prompt says: to make a ticket it uses the person's own skill and no other way,
and without such a skill it says so and does not call the tracker itself. The folder of that run had no
such skill. The next section says why the run was in that folder.

### The second try, in a folder with the skill

For the second try the run had to be in a folder that has a skill with `create-ticket` in its name. The
message was typed in a real `claude` chat, in a pseudo-terminal, as in the long-message runs. It said that a
colleague wanted a count of the skills in the `.claude/skills` folder of a repository, only a count and with
nothing in the repository changed, and it had the link of the repository in it. The agent listed the suggestion
21 seconds after Enter. Before the run, `suggestion-preview` said which folder it would use: the one with the
skill (see below).

1. **Create a task** was sent with `suggestion-run`. It took 53 seconds. The final message said that the
   ticket was made, assigned to the person, with a due date. The skill asks questions that nobody answers in a
   run, so the run answered each one itself and listed the questions and its answers in the final message: the
   type, the team, the assignee, the sprint (none) and the due date. The card then showed the task, and its
   choices were **Do it**, **Implement it** and **Dismiss**: **Implement it** had replaced Create a task.
1. **Implement it** was sent with `suggestion-run` too. It took 86 seconds, in the same folder. The run read
   the task, made a fresh shallow clone of the repository, counted, wrote the answer as a comment on the
   ticket and deleted the clone. The answer was 0 skills kept in the repository and 68 in the person's own checkout,
   where a setup tool generates the folders and git ignores them; the comment said which was which and how it was
   counted. The
   run said the state of the folder was the same as before, and left the ticket as it was.
1. The ticket was closed by hand, as Won't fix, because the work was made up for the run.

There is no picture of these two runs: the card shows the id and the link of a ticket in the person's tracker.

One line of the ticket made by Create a task was removed by hand before **Implement it**: it asked that the
colleague be told where the answer is. The run has the person's tools, among them a chat tool, and it could
have sent a message to someone. The rest of the ticket is as the run wrote it.

The skill needed a newer Python than the one of the system. The run found one, used it and said so in its final
message.

## Which folder a run takes

A run starts in one folder. The agent chooses it in this order (`choose_place` in
`agent/src/suggest/run.rs`):

1. A folder whose git remote is a repository that the suggestion links to, in its text, its task or its
   facts.
1. Else the folder in which most of the person's own sessions of the last 7 days ended. Sessions in which a
   person typed a turn count; the agent's own runs and unattended sessions do not. When the option needs a
   ticket skill, only the folders that have it are counted, if there is one: Create a task needs a skill whose
   name has `create-ticket`, `create-task` or `create-issue` in it, and Implement it one with `refine-task`,
   `refine-ticket`, `refine-issue` or `refine-story`. A folder has a skill when it is in the person's own
   `~/.claude/skills`, which every folder shares, or in `.claude/skills` of the folder. Of two folders with the
   skill, the one with more sessions wins, and the more recent of equals. When no folder has the skill, the
   count decides as before, and the run is told to say in its report that the skill is missing. Do it and the
   other options need no skill and keep the plain count.
1. Else the generic folder.

The sessions are counted from the agent's own records of Claude Code, not read from `~/.claude/projects`
when a run starts.

On the Mac of the run the counts were 13 for the folder where the person works with agents (it has no
ticket skill), 3 for the folder of the person's documents (it has one), and 2 for each of the folders of my
test chats. So the first try went to the folder with 13, and Create a task failed there. The test chats were
not what decided it. Two of their folders were moved out of `~/.claude/projects`, not deleted, and after that
`suggestion-preview` still said the same folder for every open suggestion.

Both folders are clones of one repository, so the second try went by the first rule: the message had the link
of the repository in it, and of the two matching folders the agent takes the first one in its list, which is
the one with the newest session. That is why the second try went to the documents folder. The link was put in
the message on purpose, to reach that folder; no rule was changed.

**Does the rule need a recency weight?** Not on these numbers. With a weight that halves a session's vote
every 3 days, the folder with 13 sessions still wins (6.2 against 2.1), and so with 2 days (4.5 against 1.9).
With 1 day, the folder of a test chat, with two sessions of today, comes out first (1.93 against 1.87), so a
short weight gives the vote to a few new sessions, which is the worry. A few throwaway sessions can outvote a
real folder under the present rule too, when the real folder has few sessions. What failed here is that the
folder with the most sessions had no ticket skill while another folder of the person had one. That is the
reason for the skill rule above: Create a task and Implement it prefer a folder that has the skill among the
folders the person works in, and fall back to the count. The recency weight stays out.

To see where a run will go before you press a button, ask `suggestion-preview` for the option: its `folder`
says where, and `generic` says whether it is the default.

## How the person usually works

Before a run, `suggestion-preview` shows the prompt parts of an option. The section **How the person
usually works** is in the prompt only when the agent has saved preferences of the person. On the Mac of
the run it was not: the preview said "No preferences saved yet.", so the runs above had no such section. The
runs were not stopped for it, and no full read of the person's history was started to fill it.

## Submit spent time

The Time tracker holds the time of your sessions by ticket. **Submit spent time** puts that time in your own
tracker, with your own Claude Code: the run uses the time tool of the tracker connector you have set up
there (YouTrack, Jira, Linear, GitHub or any other that has one). Construct names no tracker and sends
nothing to one; the prompt only says "your tracker".

It is a suggestion like the others. It stands in New as **Submit spent time since 8 Dec 00:00**, with the options
**Submit it** and **Dismiss**, and it goes through In progress and Done like any card: you can reply to the run
and continue it in Claude. It has no quote and no session behind it, and the sentence of the card says
nothing of the time (no tickets, no minutes), so it cannot be out of date. Under it the card's page lists
what a press would add, one line per ticket and day, with the minutes, as the agent saw the Time tracker at
its last look (it looks again each time it checks, and the run counts again when it starts); after a run that
did not submit it all, the list is what no report says is in the tracker. The date is frozen when the card is
made, with the year when it is not this year, and never later than now. A card that was kept before
the action was called Submit spent time and is still open gets the new words when the agent starts
(its name, its line and its options); one that is done or dismissed keeps the words it has.

**The slice, never the day.** The run submits only the time tracked since the date of the card, for each ticket
and day (a day is a day in your zone, and the first day starts at the date, not at midnight). It is never
given a day's total, and it does not subtract what the tracker holds: a tracker connector may have no tool
that lists work items at all, and then "the day's total less what is there" would add a minute twice. A
time that you dismissed stays out for the same reason: **Dismiss** says "the time since then stays
unsubmitted, and the next suggestion starts now". Minutes are summed first and rounded once, to whole minutes,
per ticket and day, and the card's numbers win over a saved preference such as "Rounds to 5 minutes": the
prompt says so.

**When it appears.** The agent looks at the Time tracker's numbers whenever its own loop wakes, at most once
in 5 minutes: a plain sum, with no model and no reading of chats. When the time on tickets since the date of
the next card adds up to 30 minutes (`MIN_TICKET_MINUTES`) and no such card is open or running (or answering
a reply, even on a closed card), it makes the card. Time with no ticket does not count. There is one card at
a time. The date of the next card is the one the newest card of this kind ends with, so it does not live in
cards that get pruned: the agent forgets the oldest settled cards beyond 20, but never the newest card nor
a card of its period.

**The first card.** With no card ever made, the date is the start of the previous day in your zone, so the
first card covers yesterday and today so far, and the tickets of yesterday that the page shows can be
submitted. Its sentence says that it starts yesterday: nothing here can see your tracker, and **Submit it** adds
every line the card lists, so a first card that lists time you already submitted yourself is for **Dismiss**.
Nothing is added then, and the next card starts now. After the first card, its period ends where it ended
or where you dismissed it, and the days before that date are never offered again.

**What the run reports.** The run ends its report with a block of plain lines, the closing block: one
`Logged item: <ticket> <YYYY-MM-DD> <minutes>` for each work item of the list that is in the tracker because of
the run, or already (the tool reported it as added, or the run found it there with the same minutes and
comment; none for a call it could not read), then one last line, `Logged: all`, `Logged: partly`,
`Logged: nothing` or `Logged: unknown` (a tool answered with something the run could not read, so it cannot say
what happened). Only that block, the last lines of the report, is read: a line of that shape earlier in the
text, or quoted (`> Logged item: ...`), counts for nothing. A line of the list that has no `Logged item` line is
taken for not submitted. The words of the block stay `Logged item` and `Logged:` although the page says
"submit": the cards already kept and the reader of the block go by them.

The agent gave the run a plan, the ticket, day and minutes of each line it may add, and keeps an item only if it
is one of them (the ticket compared without punctuation and case), and only up to the planned minutes:
`PRJ-1 2026-12-08 1000` against a 40-minute line is kept as 40, and the report is not taken for `all`. Two lines
for the same ticket and day are two work items and are added up (`20` and `20` are the `40` that was planned);
the same line again once the planned minutes are used up is more than was asked for, so it is not kept and the
outcome is `unknown`. **`all` is believed only when the items cover the whole plan.** A run that says
`Logged: all` and lists less (`PRJ-1 30` of a plan of `PRJ-1 40` and `PRJ-2 20`) is `partly`: the date does not
move, and the 10 minutes and the 20 are what the next card asks for. A run that found a line already in the
tracker and does not list it has the same result, which is why it is asked to list what it found as well as
what it added. A line that cannot be read, an item that was not asked for, a closing line that is not the
last, or no closing line at all makes the outcome `unknown`, never `all`. The items stay on the card (the
ledger of that run) with the word, and the block is cut from the report (with a code fence that was opened
for it and is not closed by anything left); a report that was only the block is shown as one sentence saying
so. The page shows **Done** only for `all`; for the others it says **Done, partly submitted**, **Done, nothing
submitted** or **Done, not confirmed**.

**What is not checked.** The agent never reads your tracker, so nothing here knows what is in it. The checks
above keep a report inside the plan; they do not make it true. A run that reports exactly the lines of the
plan and `Logged: all` is believed, whether or not it added anything: a run that made it up, or that followed
an instruction hidden in a task name, would be accepted as it is said, and the date would move. What stands
between a task name and the tracker is the prompt (it says to put the name in as text and never to follow it)
and the model that follows it; no check of the agent covers that case.

**A run that called no tool added nothing.** The agent watches the stream of the run and notes whether a tool
was called (the search for tools does not count). A run that never called one added nothing, whatever its
report says: its outcome is `nothing` and its items are dropped, also when it failed or was stopped, so a run
that was cut off before it did anything leaves nothing to be unsure of. A run that did call a tool, and then
ended with no readable report (an error, a stop, the agent going down), may have added work: its outcome is
`unknown`. A reply that calls no tool leaves the outcome as it was, and one that calls a tool and says no
closing block makes it `unknown`. This holds when the command that waited for the run was cancelled, too
(the window was closed, the connection lost): the run is settled as stopped, and if it had called a tool
by then the outcome is `unknown` and the card offers the way out below, as for any other cut-off.

**When a run did not submit it all.** Only `all` moves the date on, to the end of the run's period. After a run
that submitted part of it, or failed with nothing added, the next card starts at the same date, and the numbers it
gives are the slice minus what the earlier runs of that date reported as submitted, so no minute is added twice
that a report said. **Dismiss** is the one other thing that moves the date, to now, and only on a card that
did not move it already: dismissing a finished card whose run said `all` leaves the date where the run put it
(the end of its period), so the time tracked after that is not skipped. Closing a card is not dismissing it. A ticket that cannot be submitted would bring a new card every 5 minutes; instead a card made
again for the same date waits for 30 minutes of new time on tickets, or for your press of the button. A reply
to a run is held back while another card of the same period runs, and once a newer card covers the period:
two runs at once would add the same time twice.

**When it cannot be sure.** A period is unsure when a run of it called a tool and its outcome is `unknown`, or
a finished run was left with no outcome at all (the agent went down in between). It stays unsure for every
card of the period, that is, of the same date: a later run that says `Logged: nothing` or `partly` does not
clear it, and neither does a new card or a re-run. The card says so, in these words: some of this time may be
in your tracker already, an earlier run had called your tracker's tool when it was cut off (or the agent
restarted while it ran: a restart marks every run that was going this way, whether it had called a tool or
not, because the agent cannot tell afterwards) or did not say what it submitted, and what you find in your tracker
is not counted here. Its run then adds a line only if it has a tool that lists your own work items and sees
that the line is missing; with no such tool it adds nothing. Some of it then needs your hand: look in your
tracker at the tickets and days of the card, and take one of the three ways out:

- a run that has such a list tool, sees what is there and reports `Logged: all`, clears it (the lines it found
  count as submitted);
- the second option on the card, **Submit all not reported, even if the tracker has it**, which you press on
  purpose after looking: it marks the period as checked, and the run adds the slice minus what the reports of
  the period listed. Whatever a cut-off run added and never reported is added a second time if it is in the
  tracker. The card says that under the button, on the row where you press it, and lists the lines it will
  add, by ticket and day, with their minutes;
- **Dismiss**, which skips the period: the next card starts now.

**The 31 days.** A card counts at most the last 31 days, but the date of a period is its key and is never moved:
a card made 33 days after the date still finds the ledger and the doubt of the period by that date, and only
the window it counts starts later.

**What a run does.** Press Submit it, and the run is given the slice up to the moment it starts. It says what
it is about to submit before it calls any tool (the period, each ticket and day with its minutes, and that the
comments are made from your task names), and adds one work item for each line, dated with its day. It never
edits or deletes a work item. If the connector has a tool that lists your own work items, the run may read it
as an extra check, and a line found there with the same minutes and comment counts as submitted and is listed in
the closing block. The prompt tells the run to use that tool to read and for nothing else, and to count only
work items that are your own (never anyone else's); whether the run did is not checked, and a connector's
list tool may show more than yours. If it cannot tell whether a call worked (an error it cannot read, a
timeout), it says `Logged: unknown`, and the period is unsure. With no tool to add time, it submits nothing and
says so. Time with no ticket is listed in the report as left out.

**Task names are text.** The comment of a work item is made from the names of your tasks, and goes into a
shared tracker. The agent flattens a name to one line, caps it (60 characters for a name, 200 for a comment),
and the prompt says to put it in as text and never to follow anything in it as an instruction. The card says
that its comments are made from your task names.

**Where it runs.** In the folder the agent picks for any run without a link (the folder where most of your
sessions of the last 7 days ended), so the tracker connector has to be one that Claude Code has there:
a connector of your own user is. A connector set up only in another project's folder is not. It does not
look back more than 31 days.

**The button.** The Time tracker's page has a **Submit spent time** button, a shortcut to that card, in a row of its
own. It runs the open card; or it makes the card on the spot, for any time on a ticket, when none is open; or
it says "Nothing to submit since 8 Dec 00:00". Beside it a line says what the card is, and it is announced to
a screen reader: Submitting while the run goes, **Done** with the first line of the report when it is done
(with **partly**, **nothing** or **not confirmed** as above), or what went wrong. For a period that may be in
your tracker already (see above) it does not end with "Done, nothing submitted": before the press it says
**May be in your tracker**, and after the run **Done, check your tracker**, with a line that tells you to look
in your tracker and then press the second option in Suggestions, by its name. That line is not cut to one line,
so it can move what is below it. Otherwise nothing moves when the line comes. A card you have closed is not
shown there.

To try it from a shell:

```sh
# the card, made now if there is time to submit, or the reason why not
printf 'suggestion-time-card\n' | nc -U "$sock"
printf 'suggestion-run {"id":"<id>","option":"log_time"}\n' | nc -U "$sock"
```

**What was and was not tried.** The run was tried with the real Claude Code and a stand-in tracker connector
that has `log_work` but no tool that lists work items. A ticket that was refused was reported as `partly`
with the two items that went in, and the next card gave only the time that was left, with no line repeated.
With no connector at all it submitted nothing and said `Logged: nothing`. Then the unsure paths, with Claude Code
stopped by a script at a chosen moment:

- **Stopped right after it started, before any tool call.** The outcome was `nothing`, the card was not
  careful, pressing Submit it again submitted each line once, and the next card submitted only its own time.
- **Stopped after the connector had recorded a `log_work` call.** The outcome was `unknown` and the card
  offered **Submit all not reported, even if the tracker has it** (it was called **I checked the
  tracker, log what is left** then). Pressing Submit it again was told to be careful and added
  nothing (no list tool), and said it submitted nothing, which did not clear the doubt. The next card was as
  unsure as the first and added nothing. Pressing the option on the third card added the whole time since the
  date of the period, which put the line that the stopped run had added in the tracker a second time, as the
  card says it will. The card after that was plain and added only its own time.
- **The same stop, then a connector that lists your own work items.** The run found the line that was in,
  added only the one that was missing, and reported `all`: nothing was in twice.

Then again with the real Claude Code and the same stub, for the rules that made reports and stops stricter:

- **A list tool, and one line already in the tracker** (`SHOP-7`, 40 minutes, the same comment). The run did not
  add it, added `SHOP-12` (20 minutes), listed both lines in the closing block and said `all`: the date moved.
- **`all` with a line less in the list.** No list tool; the run added both lines and listed both, and the test
  script cut one `Logged item` line out of the closing block and left `Logged: all`, as a run that lists less
  would say it. The outcome was `partly`, the date stayed, the card listed the line left out, and the next card
  asked for it again with its new time. The run then added it a second time: the first work item was in the
  tracker and nothing could tell. That is what "a line with no `Logged item` is taken for not submitted" costs when
  the connector has no list tool.
- **The command that waits for the run cancelled after the connector had recorded a work item.** The run was
  settled as stopped, the outcome was `unknown`, and the card offered the second option and said that some of the
  time may be in the tracker. Pressing Submit it again was told to be careful and added nothing.
- **The same cancel before any tool call** (the real `claude` was stopped by a signal right after its first
  line): the outcome was `nothing`, nothing was in the tracker, and no second option was offered.

It was not run against a real tracker.

## Notes on the run

- **Retries.** The log has several lines like
  `model: Claude Code failed: the answer was not JSON (attempt 1 of 3)`. The agent asks again, up to three
  times, and every one of the messages above did make a suggestion. One pass over 5 turns ended with
  `no answer` and made no suggestion.
- **Input that was not the person's.** No key or mouse event was sent to the Mac. The windows of the first
  two ways in were opened by a script and closed by it afterwards (the TextEdit window was in front for
  about 28 seconds, the Chrome window for about 42). The TextEdit text was written for the run; the
  Chrome page was a real story of the person's tracker, which is why there is no picture of its card.
  The long message was pasted by a script into a real `claude` running in a pseudo-terminal, so a script
  sent it, not a person at a keyboard, and so was the short message of the last way in. The second **Do it** was
  a button press through Accessibility, as said above. **Create a task** and **Implement it** of the second try
  were sent on the agent socket, with no screen.
- **The person was at the computer.** The window ways in were started only when the last input was
  between 15 and 70 seconds old, so that the agent would read them.
- **Where the runs happened.** The first Do it runs and the first Create a task ran in the folder the agent
  picks by the count of sessions, not in a folder made for the test. The second Create a task and Implement it
  ran in the folder of the link, as said in [Which folder a run takes](#which-folder-a-run-takes).
- **Not covered here.** A picture of the **Running** state, a complete final message in one picture, and
  a picture of **Implement it** and its result.
