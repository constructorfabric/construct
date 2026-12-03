# Which way of reading the screen to use for the time a person spends in each AI chat

## In short

The agent has to say how long a person was *in* each AI chat (Claude Code, Codex, the Claude app):
the time the person spent writing, reading and thinking with that chat on the screen, not the time
the chat's AI worked on its own. Six ways of telling were compared on one reference run, in which
the true time is known: a script played a person at a Mac for 2 hours 10 minutes and wrote down
what was in front and when (`scripts/reference-session`, record and report in
`scripts/reference-session/real-run`). The section "The reference run" below tells how.

**Chosen: way c. Read the text of the front window through Accessibility, on average every 40
seconds, and match it with the stored chats on the Mac.** On the reference run it gave 4% too little
time to the chats in all, and was 7% off when the error of each chat is counted. It costs no money,
about 1.5 ms of processor time per reading, and nothing leaves the Mac. The ways that ask a model
(e and f) were two points better and cost $0.15 to $0.49 a day and 4.5 to 5.4 seconds of processor
time per reading. The way the agent counts today, the chat logs alone (a), gave 51% too little.

**The 7% holds only when the text of every chat is stored on the Mac. When the text of a chat
cannot be read, way c is 21% off, not 7%.** Way c names a chat by matching the screen with the text
of that chat, and with no text it cannot name the chat, so all of that chat's time is lost. On this
Mac the Claude app keeps no chat text that can be read, so this is the case today for that app. In
the table below the Claude app's chat was given to the ways as the prompts the script had typed
into it, which is more than the app gives. With nothing stored for the Claude app, way c and way d
were 21% off, and the logs alone (a) 58% (the table "Accuracy when the Claude app has no stored
chat" below). Ways e and f were not measured in that case.

| way                                                  | run error | all chats | readings right | money per day at 40 s | processor time per reading |
| ---------------------------------------------------- | --------: | --------: | -------------: | --------------------: | -------------------------: |
| a. logs only, as the agent counts today              |       51% |      -51% |            n/a |                    $0 |                       none |
| b. focus and the person's own events                 |       29% |      -28% |            60% |                    $0 |                       none |
| **c. front-window text, matched with the chats**     |    **7%** |   **-4%** |        **97%** |                **$0** |                 **1.5 ms** |
| d. screenshot read by Vision, matched with the chats |        7% |       -4% |            97% |                    $0 |                    1063 ms |
| e. Vision text to a model                            |        5% |       -1% |           100% |        $0.15 to $0.38 |                    5373 ms |
| f. screenshot to a vision model                      |        5% |       -1% |           100% |        $0.23 to $0.49 |                    4521 ms |

For e and f the money is given twice: first an estimate on the model the app uses by default, then
what the calls cost on Haiku, which stood in for it (see the limits below). The tables below have
the error of each chat and every figure behind this one.

## How to read the table

Every number in the table is a comparison with the true time of the reference run, which is known
because the script wrote it down. Four chats were in the run, so each way gives a time to each of
the four, and each time is compared with the true one.

- **Run error.** For each of the four chats, take how many minutes the way's time is away from the
  true time, whether too much or too little. Add the four up and divide by the true time of the four
  chats together, 106 minutes 38 seconds. Zero is a perfect way. An example, way c: its chats were
  +1.0, -3.5, -2.6 and +0.4 minutes away from the true time, which is 7.5 minutes in all, and 7.5
  minutes of 106.6 is 7%. A chat that gets too much time and a chat that gets too little do not
  cancel each other here, so this is the strict number, and the one to look at first.
- **All chats.** The same four differences, added with their signs, over the same 106 minutes 38
  seconds. It says whether the way gives too much or too little time to chats as a whole, and a
  minus means time the way did not find. Errors of different chats cancel here, so it is smaller:
  way c, +1.0 - 3.5 - 2.6 + 0.4 = -4.7 minutes, is -4%.
- **Readings right.** A reading is one moment at which the agent looks at the screen (more in the
  next section). It is right when the way names the chat the person was in at that moment, or
  names no chat when the person was in Chrome. Of the 189 readings that were measured, way c was
  right in 184, which is 97%. Way a works on the minutes of the chat logs and not on moments, so it
  has no figure ("n/a").
- **Money per day at 40 s.** What the calls to a model cost for a day of 8 hours at the Mac, with a
  reading every 40 seconds on average. For e and f it is a range: the first figure is an estimate
  for the app's own model, the second is what the calls cost on Haiku.
- **Processor time per reading.** How long the Mac's processor works to read and name one reading.
  The time the program only waits is not counted.

Four terms are used for the ways. **Accessibility** is the macOS feature through which a program
asks a window for the text it shows. **Apple Vision** is the text recognition built into macOS: it
reads the words off a picture. The **stored chats** are the chats of Claude Code, Codex and the
Claude app that the agent already keeps and reads on the Mac. A **vision model** is an AI model that
is given a picture and answers a question about it.

## The reference run

To say how well a way works, the true answer must be known, and a real person's day has no record
of what the person looked at. So a script played the person. It used the Mac as a person does: it
brought windows to the front, moved the pointer and typed prompts, with nobody at the Mac, and it
wrote down every change of what was in front, with the time. That record is the true time. The run
lasted 2 hours 10 minutes 51 seconds, in 52 segments, each a stretch with one window in front.

**What was open.** Four chats at the same time, each about its own subject: two Claude Code chats
(`cc-1` about tides and sailing, `cc-2` about baking), one Codex chat (`cx-1`, chess openings) and
one Claude app chat (`ca-1`, vegetable gardening), and a Chrome window of its own. The script typed
36 small prompts into the chats, because chats cost money, and the chats answered for real.

**What the script did.** About 71 minutes were random switching: the script went to one of the
four chats or to Chrome for 40 seconds to 5 minutes, typed a prompt in most chat visits, and now and
then stopped for a while. The rest were set scenes, the stretches that a way must get right:

- **Two chats in turn:** `cc-1` for 10 minutes, then `cc-2` for 10 minutes. Each should get about
  ten minutes, not twenty.
- **The agent works while the person is elsewhere:** the script gave `cc-1` a long job, went to
  `cc-2` for 15 minutes and came back to `cc-1`. The 15 minutes belong to `cc-2`, not to the chat
  whose AI was busy.
- **Chrome for 5 minutes:** the time belongs to no chat.
- **The Claude app for 8 minutes** (`ca-1`).
- **The person goes away and the screen locks:** a chat stays in front, the script makes no input
  for 4 minutes, and then 4 minutes are recorded as a locked screen. A real lock needs a password
  to unlock, so the script does not lock the Mac; the lock is only written in the record.

**Present and away.** A person was present for 2:00:21 of the run and absent for 0:09:43 (0:05:43
away and 0:04:00 locked); the other 0:47 is the time the script spent switching windows, which
belongs to nobody. While a person is meant to be there, the script moves the pointer at least every
20 seconds. The agent takes a person for present until the last input is 120 seconds old, so the
first 120 seconds of an away stretch still count as present, and so they do in the record. In the
2:00:21 the person was in a chat for 1:46:38 and in Chrome for 0:13:43. That true time is the
reference.

**The readings.** At random moments the script kept a reading: a screenshot, the text of the front
window read through Accessibility, and the name of the front application with its window title.
The gap between two readings was random, 40 seconds on average, so that no rhythm of switching
could line up with the readings. There were 204 readings: 153 with Terminal in front (it shows the
Claude Code and Codex chats), 26 with the Claude app and 25 with Chrome. The 15 taken while nobody
was there are left out, as the agent takes none then, so 189 readings are measured, one for every
38.2 seconds of the person's time. Ways c to f were all given the same 189 moments, so they are
compared on equal terms. A reading stands for that many seconds: a chat's time by a way is the
number of readings the way gives to the chat times 38.2 seconds.

**The reference**

| chat | time a person was in it (m:ss) |
| ---- | -----------------------------: |
| ca-1 |                          15:34 |
| cc-1 |                          24:30 |
| cc-2 |                          51:39 |
| cx-1 |                          14:54 |
| all  |                         106:38 |

## The six ways

All six answer one question for a moment in time: which chat, if any, is the person in? A chat's
time is then the number of moments given to it times the mean gap between moments. The first two
ways need no moments; they work over the whole run.

- **a. Logs only.** What the agent counts today. A minute belongs to a chat when its log has a
  turn in that minute; a pause of up to five minutes joins two such minutes into one block; a
  minute shared by several chats is split evenly. It does not know where the person is, so a chat
  that the agent runs alone counts as the person's work.
- **b. Focus and the person's own events.** A minute goes to a chat only while the window of that
  chat's tool is in front. A session is active when a 5-minute window centred on the moment holds a
  prompt of the person or the final answer of the agent (the end of the agent's turn, not its
  steps). The time in front of a tool is shared evenly among that tool's active sessions. It
  cannot tell two chats of one tool apart when both are active. It needs no screenshots.
- **c. Text of the front window.** The text of the front window, read through Accessibility, is
  matched with the text of the stored chats: the chat that shares the most runs of three words
  with the screen is the one in front, if it shares at least three runs and no other chat ties.
  It needs no screenshots.
- **d. Screenshot, read on the Mac.** The same matching, on the text that Apple Vision finds in a
  screenshot. Nothing leaves the Mac.
- **e. Screenshot read on the Mac, text to a model.** Vision reads the screenshot, and only the
  text goes to a model, with the latest three messages of each chat (each cut to 160 characters).
  The model names the chat on the screen, or none.
- **f. Screenshot sent as an image.** The image goes to a vision model, with the same messages
  of each chat, and the model names the chat or none.

For e and f the model is asked for one word, the chat's letter or "none". Haiku is called through
`claude -p`, signed in on the Mac.

## Results

The way's time less the reference time is given in minutes, so a minus is time the way did not
find. "Readings right" is the share of readings in which the way named the chat that was in front
(or named none when no chat was).

**Accuracy: the way's time less the reference time, in minutes**

| way                                                  | ca-1 | cc-1 |  cc-2 | cx-1 | run error | all chats | readings right |
| ---------------------------------------------------- | ---: | ---: | ----: | ---: | --------: | --------: | -------------: |
| a. logs only, as the agent counts today              | -7.6 | -4.8 | -33.0 | -9.2 |       51% |      -51% |            n/a |
| b. focus and the person's own events                 | -2.8 | +0.3 | -23.6 | -4.1 |       29% |      -28% |            60% |
| b, front window known every second                   | -5.2 | -0.5 | -22.4 | -3.7 |       30% |      -30% |            n/a |
| c. front-window text, matched with the chats         | +1.0 | -3.5 |  -2.6 | +0.4 |        7% |       -4% |            97% |
| d. screenshot read by Vision, matched with the chats | +1.0 | -3.5 |  -2.6 | +0.4 |        7% |       -4% |            97% |
| e. Vision text to a model (Haiku)                    | +1.0 | -3.5 |  +0.6 | +0.4 |        5% |       -1% |           100% |
| f. screenshot to a vision model (Haiku)              | +1.0 | -3.5 |  +0.6 | +0.4 |        5% |       -1% |           100% |

Way a loses most because the logs show when the agent and the person wrote, not when the person
looked: the minutes of reading an answer and of waiting for one are in no log. Way b loses the same
minutes in a milder form, because it counts a chat only near a prompt or an answer; it does no better
when the front window is known at every second (30%), so the loss is in its rule and not in its
readings. Ways c to f know which chat is in front, and what is left of their error is mostly
chance: the readings fall at random moments, and a chat of 15 minutes holds about 24 of them. When
every reading was right (e and f), the error was still 5%.

Way c and way d were wrong in the same five readings, all in one visit to `cc-2` early in the run,
when its chat had no words yet and there was nothing in the stored chats to match. The models of e
and f named that chat right: at that moment it was the only Claude Code chat with nothing in it,
which fits the empty window on the screen. Way c and way d never named a wrong chat and never named
a chat when Chrome was in front.

**Accuracy when the Claude app has no stored chat: the way's time less the reference time, in minutes**

| way                                                  |  ca-1 | cc-1 |  cc-2 | cx-1 | run error | all chats |
| ---------------------------------------------------- | ----: | ---: | ----: | ---: | --------: | --------: |
| a. logs only, as the agent counts today              | -15.6 | -4.7 | -32.8 | -8.6 |       58% |      -58% |
| c. front-window text, matched with the chats         | -15.6 | -3.5 |  -2.6 | +0.4 |       21% |      -20% |
| d. screenshot read by Vision, matched with the chats | -15.6 | -3.5 |  -2.6 | +0.4 |       21% |      -20% |

On this Mac the Claude app keeps no chat text that can be read (the app, version 18.19841.1, has
only a cache of its pages), so the stored chat of `ca-1` in the tables above is only the prompts the
script typed. That is more than the app gives, and the table above shows what the ways that match a
screen to stored chats lose when there is nothing to match: all the time of that chat, 15.6 minutes
of 106.6, and the run error rises from 7% to 21%. Ways e and f were not measured in this case: the
readings were deleted when the work was done, and the model calls were not run again. They too are
shown the stored chats to name the chat from, so they may lose time as well.

**Cost**

| way                                                    | money per reading | money per day at 38 s | money per day at 40 s | processor time per reading | note                                                                                                   |
| ------------------------------------------------------ | ----------------: | --------------------: | --------------------: | -------------------------: | ------------------------------------------------------------------------------------------------------ |
| a. logs only, as the agent counts today                |                $0 |                 $0.00 |                 $0.00 |                     0.0 ms | 0 ms for the whole run, nothing per reading                                                            |
| b. focus and the person's own events                   |                $0 |                 $0.00 |                 $0.00 |                     0.0 ms |                                                                                                        |
| c. front-window text, matched with the chats           |                $0 |                 $0.00 |                 $0.00 |                     1.5 ms | 8 ms of wall time to read the window, not counted; the processor time is the matching                  |
| d. screenshot read by Vision, matched with the chats   |                $0 |                 $0.00 |                 $0.00 |                    1063 ms | 184 ms of wall time to take the screenshot, not counted; the processor time is Vision and the matching |
| e. Vision text to a model (Haiku)                      |         $0.000528 |                 $0.40 |                 $0.38 |                    5373 ms | 6.7 s from reading to answer                                                                           |
| e. Vision text to a model (gpt-6-luna), estimate       |         $0.000209 |                 $0.16 |                 $0.15 |                    5373 ms | an estimate from the Haiku calls: 1286 tokens in, 161 out, at the model's price                        |
| e. Vision text to a model (gpt-6-luna)                 |               n/a |                   n/a |                   n/a |                        n/a | not measured: HTTP 429 credit_balance_exhausted                                                        |
| f. screenshot to a vision model (Haiku)                |         $0.000676 |                 $0.51 |                 $0.49 |                    4521 ms | 6.6 s from reading to answer                                                                           |
| f. screenshot to a vision model (gpt-6-luna), estimate |         $0.000314 |                 $0.24 |                 $0.23 |                    4521 ms | an estimate from the Haiku calls: 2613 tokens in, 105 out, at the model's price                        |
| f. screenshot to a vision model (gpt-6-luna)           |               n/a |                   n/a |                   n/a |                        n/a | not measured: HTTP 429 credit_balance_exhausted                                                        |

Money is for the calls of the model. The processor time of c is the matching (the window is read in
8 ms of wall time, not counted); that of d is Vision on the screenshot (184 ms to take it, not
counted) and the matching; that of e and f is the whole `claude -p` call, which starts a program for
each reading and adds 3600 tokens of its own to the call. The estimates on the app's model leave
those tokens out; its processor time would be lower than the figure given here.

**Run error when the readings are fewer: median (90th percentile), in percent**

| way                                                  |    40 s |    80 s |   160 s |   320 s |   640 s |   1280 s |
| ---------------------------------------------------- | ------: | ------: | ------: | ------: | ------: | -------: |
| b. focus and the person's own events                 | 29 (31) | 32 (39) | 37 (47) | 41 (59) | 51 (72) |  66 (94) |
| c. front-window text, matched with the chats         |   7 (9) | 14 (22) | 21 (33) | 29 (47) | 43 (70) | 66 (106) |
| d. screenshot read by Vision, matched with the chats |   7 (9) | 13 (22) | 21 (33) | 33 (51) | 46 (73) | 71 (106) |
| e. Vision text to a model (Haiku)                    |   6 (7) | 13 (21) | 21 (34) | 31 (50) | 45 (74) | 66 (103) |
| f. screenshot to a vision model (Haiku)              |   6 (8) | 12 (21) | 21 (35) | 34 (51) | 45 (78) | 66 (111) |

This table is a simulation on the same 189 readings: each is kept with the chance that gives the
mean interval of the column, the time is worked out again, 200 times, and the median is given with
the 90th percentile in brackets. With a way that costs nothing, the first column is where the error
stops falling: at 40 seconds the error of c (7%) is already the error of its matching and of the
chance in which moments are read, and 80 seconds doubles it.

## How well people remember their own time

I found no study of time in AI chats. The nearest are studies that compare what people say about
their time with what a diary or a logger recorded. The errors are large, and they are not random:
people mostly say too much.

| study                                                                                 | what was compared                                                    | error                                                                                                                                               |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| Robinson, Martin, Glorieux, Minnen (2011), Monthly Labor Review, June 2011, pp. 43–53 | hours worked in a week, said in a survey and written in a time diary | the survey gave 5–10% more hours than the diary, and the gap for one person was 2.1–6.3 hours a week                                                |
| Parry et al. (2021), Nature Human Behaviour, doi:10.1038/s41562-021-01117-5           | digital media use said by people and use logged by their devices     | correlation 0.38 (0.33–0.42); people said 21% more on average (ratio 1.21, 0.94–1.54); for durations 29% more; fewer than one in ten were within 5% |
| Ernala, Burke, Leavitt, Ellison (2020), CHI '20, doi:10.1145/3313831.3376435          | Facebook time said by 49,934 people and the time the service logged  | correlation at best 0.42; 86–89% of people said more than was logged; the mean error was 87.5–255.5 minutes a day                                   |

What they have in common: the better case, a weekly total of hours at work, is wrong by 5–10%
in the mean and by hours for a person. The worse case, the time spent in one application, is wrong
by tens of percent in the mean and by an hour or more a day for a person. A time for one chat is
the second kind.

## The choice

**Way c, with a mean interval of 40 seconds.**

The way. A chat is named by what is written in its window, and that is what separates it from the
others at a glance, so ways c to f are right 97 to 100% of the time and ways a and b, which do not
read what is in the window, are not. Among the four, c reads the window as text, which an application
gives to Accessibility without any picture being made. It is the cheapest (1.5 ms of processor
time against 1.06 s for Vision and 4.5 to 5.4 s for a model call), it asks for no money, and the
text of the window is matched with the chats on the Mac and goes nowhere. Way d has the same
accuracy on this run, but it needs a screenshot of the whole display, which holds anything that
was on it, and costs seven hundred times the processor time. Ways e and f are two points better,
and the two points are five readings of a chat that had no words yet. They cost $0.15 to $0.49 a
day and send the text or the picture of the window to a model, to gain what a rule for an empty
chat could give.

The interval. The reading costs next to nothing, so a longer interval saves nothing and only
costs accuracy: the error of c is 7% at 40 seconds, 14% at 80, 21% at 160 and 29% at 320. People's
own memory of their time is off by 5 to 10% for hours at work and by 20 to 30% or more for time in
one application (the studies above), so at 160 seconds the machine would be about as wrong as the
person; at 40 seconds it is well inside that. The studies measure a different thing, so this is a
rough comparison and not a test. We did not read more often than every 38 seconds, so we do not
know whether 20 seconds would help; since the matching has almost no error left to remove, the gain
could only be the chance in which moments are read, which falls with the square root of the number
of readings.

When it would not hold. Way c names a chat only when the chat has stored text to match, so it does
nothing for a chat the Mac does not keep (the Claude app on this Mac), and nothing for a window
that gives no text to Accessibility; for such a window way d, with the same matching on the text of
a screenshot, is the fallback, and it did as well here. On this Mac the Terminal, the Claude app
and Chrome all gave their text.

## What this does not show

- **One run.** One Mac, one seed, two hours, four chats, one person played by a script that types
  small prompts. The four chats are about four different things, which makes them easy to tell
  apart; two chats about the same work would share many words, and the matching would tie more
  often. The five missed readings and the 97% belong to this run only.
- **The Claude app.** Its chat cannot be read on this Mac; the stored chat in the tables is the
  prompts the script typed, and the table above gives the case with nothing stored.
- **The app's model.** The app's own model (`gpt-6-luna`) could not be called: the key in the app's
  settings has no credit, and the service answers HTTP 429 `credit_balance_exhausted`. Ways e and f
  were measured with Haiku, called through `claude -p` on the Mac. The cost on the app's model is an
  estimate: the tokens of the Haiku calls (less the 3600 that `claude -p` adds to each) at $0.10 per
  million tokens in and $0.50 out, the price on OpenAI's page for that model on 2 December 2026. A
  different model can be right more or less often than Haiku, and may count tokens differently.
- **Way a** is written again in Python from the rules of `agent/src/activity/rules.rs` (the longest
  pause that joins two active minutes is 5 minutes); it is not the Rust code run.
- **Way b** has a variant in the accuracy table: the same rule when the front window is known at
  every second, to show that its loss is not in the readings.
- **The simulation** of fewer readings is made on the readings of this one run, so the figures for
  the long intervals are not those of runs that would really have been read that seldom.
- **Screenshots** were read on the Mac and kept in a temporary folder; they, the window texts, the
  chat logs and the text Vision found were deleted when the work was done. Only the numbers are here.

## Repeat it

```bash
swiftc -O scripts/reading-ways/ocr.swift -o /tmp/ocr
python3 scripts/reading-ways/reading_ways.py ocr RUN --binary /tmp/ocr
python3 scripts/reading-ways/reading_ways.py evaluate RUN --out numbers.json --backends haiku app
python3 scripts/reading-ways/reading_ways.py tables numbers.json --interval 40
```

`RUN` is the folder of a run of `scripts/reference-session/reference_session.py`; the readings and
the chat logs of the run used here stayed on the Mac that made them.
