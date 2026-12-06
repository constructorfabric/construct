# Suggestions on a Mac, end to end

This page shows how to repeat the suggestions path on a Mac with the real tools: the real windows,
the real Claude Code chat and the real `claude` command. It also records one full run of the path, with
the time from a message to a suggestion for each way in, and the one step that did not work.

The run was made on macOS 27.2.1 with Claude Code 2.1.331 and Construct Browser build `326f5f3`, on
2026-12-06. The names, the places and the messages in the pictures are made up for the run.

## What you need

- A Mac with Apple Silicon and Construct Browser installed with `scripts/install-mac.sh`, so that the
  Accessibility grant stays between builds (see the README).
- Accessibility granted to the agent (it reads the text of a window through it), and collection agreed in
  the app.
- Claude Code installed and signed in. Suggestions run the real `claude` command; nothing stands in for it.
- You at the computer for the window ways in. The agent reads a window only while the screen is
  unlocked and the last key or mouse move was at most 2 minutes ago.
- For Create a task: a skill whose name has `create-ticket`, `create-task` or `create-issue` in it, in
  `~/.claude/skills` or in `.claude/skills` of the folder the run uses, and a working connection to
  your tracker. Read [Create a task](#create-a-task-did-not-work) before you count on it.

## Look at the agent from a shell

The Suggestions page and the shell talk to the same agent socket, so a shell can show what the page shows
and press the same buttons.

```sh
export TMPDIR=$(getconf DARWIN_USER_TEMP_DIR)
sock="$TMPDIR/construct/agent.sock"

# every suggestion, as JSON
printf 'suggestions-all\n' | nc -U "$sock"

# the skills and the saved preferences the run of an option would use; answers at once
printf 'suggestion-preview {"id":"<id>","option":"do_it"}\n' | nc -U "$sock"

# what the buttons send: answers when the run has ended
printf 'suggestion-run {"id":"<id>","option":"do_it"}\n' | nc -U "$sock"
printf 'suggestion-reply {"id":"<id>","reply":"<your reply>"}\n' | nc -U "$sock"
```

`<id>` is the 16 characters in the `id` field of a suggestion. The `option` is one of `do_it`,
`create_task`, `add_item`, `implement` and `dismiss`; a suggestion lists the ones it has in `choices`. When a
run ends, its final message is in `run.message` of the answer.

The log is `~/Library/Logs/construct-agent.log`. A line `suggestions: 1 turns, 1 new, ...` says that a
message was looked at and one new suggestion was made. The text of a window is never in the log.

To time a way in, poll `suggestions-all` every 2 seconds from the moment the message is shown, and write
down the first poll that lists the new suggestion. That poll can be up to 2 seconds late, and so is every
"listed" time below.

## The three ways in

Each way ends in a card on the **Suggestions** page. The card says where the request was seen
(**Seen in Window text** or **Seen in Claude Code**), quotes it, and lists what can be done.

| Way in                                                   | Message shown or sent                       | Suggestion listed | Message to suggestion |
| -------------------------------------------------------- | ------------------------------------------- | ----------------- | --------------------- |
| Short request in a window (TextEdit)                     | window in front 09:34:56 UTC, read 09:35:06 | 09:35:31          | 35 s                  |
| Story in a tracker, in a new Chrome window               | window in front 09:44:30, read 09:44:42     | 09:45:12          | 42 s                  |
| Long message in a Claude Code chat, run 1 (Wi-Fi how-to) | Enter pressed 09:06:57                      | 09:08:04          | 66 s                  |
| Long message in a Claude Code chat, run 2 (bin notice)   | Enter pressed 09:23:00                      | 09:23:57          | 56 s                  |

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

## Create a task (did not work)

This step did not work on the Mac of the run, and nothing was done to get around it.

**Create a task** made no ticket. The run ended in 15 seconds with this final message (the name of the
tracker is left out, and so is the text of the suggested task, marked with `[...]`):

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

![The end of the final message of Create a task](suggestions-on-a-mac/create-task-result.png)

The agent does what its prompt says here: to make a ticket it uses the person's own skill and no other
way, and without such a skill it says so in its final message and does not call the tracker itself. So two
things were missing or broken on this Mac:

- **No ticket skill.** The agent looks for a skill with `create-ticket`, `create-task` or `create-issue`
  in its name, in `~/.claude/skills` and in `.claude/skills` of the folder of the run. This Mac had none
  in either place.
- **The tracker did not accept the connection.** The tracker connection of Claude Code on this Mac answered
  with HTTP 401 (not authorised) in the run. With a skill, the 401 would probably have stopped the ticket
  too.

What follows from this:

- The card stayed as it was, with no task linked to it. A suggestion offers **Implement it** only once a task
  is linked, so **Implement it** on a task made by **Create a task** was not reached. The only
  **Implement it** seen was on the card of the Chrome story, and it was not pressed.
- No ticket was made, so there was no ticket to close afterwards.

To repeat the step, add a ticket skill to the folder first, and check that the tracker connection of Claude
Code works with `claude -p` from that folder.

## How the person usually works

Before a run, `suggestion-preview` shows the prompt parts of an option. The section **How the person
usually works** is in the prompt only when the agent has saved preferences of the person. On the Mac of
the run it was not: the preview said "No preferences saved yet.", so the runs above had no such section. The
runs were not stopped for it, and no full read of the person's history was started to fill it.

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
  sent it, not a person at a keyboard. The second **Do it** was a button press through Accessibility, as
  said above.
- **The person was at the computer.** The window ways in were started only when the last input was
  between 15 and 70 seconds old, so that the agent would read them.
- **Where the runs happened.** The runs used the folder where the person's own recent sessions were, as
  the agent picks it, not a folder made for the test.
- **Not covered here.** A picture of the **Running** state, a complete final message in one picture, and
  **Implement it** on a task made by **Create a task**.
