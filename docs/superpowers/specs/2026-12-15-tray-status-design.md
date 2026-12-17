# Menu bar icon: timed pause, problems, first read, today's time

Status: design, for review. Date: 2026-12-15.

## Why

The menu bar icon (#455) answers one question today: is Construct collecting, and lets the
person pause or resume. It should also answer "is it working?" and point at what needs the
person, without opening the window. Someone who pauses for a meeting should not have to remember
to resume.

## Goals

1. **Pause for a while.** Pause for 1 hour, or until tomorrow, and collection resumes by itself.
   The plain pause (until the person resumes) stays.
1. **Problems, with a way to fix each.** The menu lists what stops or weakens collection, each
   with an item that leads to its fix. While there is any, **the icon shows a mark**.
1. **First-read progress.** While the first read of the history runs, a line says how far it is.
1. **Today's tracked time.** A line with today's total, which opens My tracker.

## Non-goals

- Suggestions in the menu, or a mark for them (decided: left out for now).
- Token usage of the coding agents (discussed; a separate piece of work).
- Notifications or sounds. The mark is the only signal.
- Anything of what is being read now (app or window titles, chat text). The menu bar is seen by
  whoever looks at the screen, for example while it is shared.

## Anti-goals (a failure even if it works)

- A pause that does not resume when the menu said it would, or one that resumes when it should
  not: after an erasure, after the person switched collection off in Settings, after a newer
  plain pause.
- A mark that is up most of the time, so people learn to ignore it. It must clear when the
  problem is fixed.
- A menu so long it reads as a status page.

## Constraints

- macOS template icons are drawn by the system in the menu bar's colours, so the mark is a
  shape (a dot), never a colour. Linux and Windows keep the blue icons and get the same shape.
- The menu is rebuilt only when what it shows changed (a menu rebuilt while open closes on some
  systems): this rule of `TrayModel.render` stays.
- Every part of the agent asks `Settings::collection_on()` whether it may collect; the pause must
  go through it, not around it.
- The tray is off in test runs (`trayWanted`): the model and view are unit-tested with the
  Electron stand-in; the window's side through e2e by sending its messages from the main process.
- Wording goes through `en.json`, as the existing `Tray.*` strings do.

## Approaches (for where the resume time lives)

- **A. In the agent — chosen.** A new setting next to `collection.enabled` holds the resume time.
  The agent switches collection back on at that time, or at its next start if the time passed
  while it was not running. It keeps its promise when the app is quit or the Mac restarts, and
  Settings and the menu read the same value. Costs a Rust change and tests on both sides.
- **B. A timer in the app.** All TypeScript and cheaper, but when the app is not running at the
  time, collection stays paused, and the Settings page does not know the time. Rejected: the menu
  would make a promise only a running app can keep.

Chosen: A, by the person, on the recommendation above.

## Design

### 1. The pause with a resume time (agent)

- `Collection` gets `resume_at: Option<String>`: a UTC RFC 3339 time, present only while
  collection is paused with a resume time. Written to `settings.json` only when present; a file
  without it reads as none (no migration).
- `CollectionUpdate` accepts `resume_at`. A timed pause is one update:
  `{"collection": {"enabled": false, "resume_at": "<time>"}}`. The agent refuses a `resume_at`
  that is not in the future, more than 7 days ahead (my call, a guard against a wrong clock or a
  bad caller), or sent with `enabled` other than `false`.
- **Every other change of `enabled` clears `resume_at`**: Resume, the switch in Settings, a plain
  Pause, and the erasure that switches collection off. Only a timed pause sets it.
- **Resuming.** At the time, the agent switches collection on through `Manager::apply_settings`,
  the same guarded path as any switch-on: it waits for the Construct host, refuses during an
  erasure, and turns personalization back on. At start, a `resume_at` already past is due at once.
  **A refused resume keeps `resume_at` and is tried again** (every 10 seconds, my call) until it
  succeeds or something else clears `resume_at`. The guard is never skipped, and the time is
  never dropped silently. An erasure clears `resume_at` (above), so it cannot be resumed behind.
  How the agent waits (a timer thread, or a check in a loop it already has) is the builder's.
- **Changing a timed pause.** `{"collection": {"enabled": false}}` while already paused with a time
  clears `resume_at` ("Until I resume"), and a new `resume_at` replaces the old one. Both are real
  changes in `merged`, even though `enabled` stays `false` (today that update counts as no change).
- `collection_on()` stays `answered && enabled`: while paused with a time, `enabled` is `false`.
- The `settings-get` reply and every reply that carries `collection` include `resume_at` when set.

### 2. The app reading and sending it

- `CollectionSettings` gets `resumeAt?: number` (ms since the epoch), parsed from `resume_at`; an
  older agent that sends none reads as none.
- The tray's `save` takes `{ enabled: false, resumeAt }` as well as a plain switch.
- "Until tomorrow" is the next local midnight, computed in the app; the agent only ever gets an
  absolute time (my call: midnight is plain to say and nothing is lost by it).
- **Settings page:** while `resumeAt` is set, the collection switch shows off with
  "Resumes at 15:00" (or "Resumes tomorrow at 00:00"). Switching it on clears the time.

### 3. The menu

Sketch while collecting, with one problem:

```
Collecting
⚠ Accessibility is not allowed          (text)
   Allow Accessibility…                 → System Settings, Accessibility pane
Reading your history: 66%              (only while the first read runs)
Today: 3 h 20 min tracked               → My tracker
Pause collection                     ▸  For 1 hour / Until tomorrow / Until I resume
─────────
Open Construct Browser
Quit Construct Browser
```

While paused with a time: the state line says "Collection paused until 15:00", and the menu has
"Resume collection" and a "Pause collection" submenu without the item already in effect (so the
person can switch to "Until I resume" or the other time). While paused without one: "Collection
paused" and "Resume collection", as today. **While the time has passed but the resume is still
refused:** one line, "Resuming collection…". Once the resume has been
refused for over a minute, the refusal's reason is part of that line: "Resuming collection…
<reason>" (my call); it is not a second text line. Settings shows the same.

**Problems**, in this order, each a text line and an action item:

| Problem                                                    | From                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Action                                                                   |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| The agent does not answer                                  | settings or status read fails (`unknown`)                                                                                                                                                                                                                                                                                                                                                                                                                | Open Construct Browser at Status                                         |
| The first-start question is not answered                   | `answered: false`                                                                                                                                                                                                                                                                                                                                                                                                                                        | Choose what to collect… (as today)                                       |
| A permission the apps-and-websites source needs is missing | status `screen.state = needs_permission`, `screen.missing`                                                                                                                                                                                                                                                                                                                                                                                               | Allow <permission>… → its System Settings pane (`external.ts` pane list) |
| A source failed                                            | status connector `state = failed`, or `screen.state = failed`                                                                                                                                                                                                                                                                                                                                                                                            | Open Construct Browser at Status                                         |
| The chat has nothing to run on                             | with the chat on the person's own model (`chat.harness = model`): `model_state` is `key_rejected`. With Claude Code chosen: the status `chat` reply says Claude Code is missing or signed out. `not_configured` ("no model set") is not a problem: it is the default and nothing in onboarding sets a model, so the mark would be up on nearly every new install. `model_state` alone is not used: it reads `not_configured` for every Claude Code user. | Set a model… → Settings                                                  |

A source switched off by the person is not a problem. **Collection on with nothing to collect**
is not one either, but the state line says so instead of "Collecting": "Nothing is collected:
every source is off", or "…: no app you chose is installed" when every tool switched on is one the
status reports `not_installed` (apps and websites, switched on where they can be collected, always
count as collecting). Under it, "Choose what to collect…" opens Settings, where the switches are,
and the icon shows paused, since nothing comes in. A tool is taken as missing only when a running
agent's status says so. At most three problem lines show; more
collapse into "and N more" leading to Status (my call, to keep the menu short).

**The mark.** The icon shows a dot while there is any problem in the table. Four icons per
platform: on, paused, on with dot, paused with dot, drawn from the SVGs by `assets/tray/render.sh`
like the existing ones. The tooltip names the first problem.

**First read.** The same progress the onboarding's Read step shows (the dashboard setup's status:
`writing_files`, `reading_and_building`), as "Reading your history: N%". Hidden when idle or done.
While it runs, the tracked-time line is hidden (the dashboard has no numbers yet).

**Today's time.** The number must be the one My tracker shows for today, since the line opens
that page. So it is read the way My tracker reads its "Time spent" total: from the dashboard
document's `time_spent` (or `task_list`) widget, asked per widget with today as the period, summed
over its task rows (`app/src/ui/TimeTracker.tsx`, `app/src/ui/time-tracker.ts`). That logic is
moved where both the page and the main process can use it, not copied. Read about once a minute.
Hidden when the person has no such widget, when it is 0, when the read fails, and while the
history is being read. Clicking opens My tracker.

### 4. Reading what the menu shows (main process)

- The tray model reads, every 5 seconds as now: settings, and the agent `status` reply (the one
  `readAgentStatus` already gets for the Status page), plus the setup status for the first read.
  Today's time is read every 60 seconds.
- The model turns these into the view; `trayView` stays a pure function of its inputs so it is
  unit-tested without Electron.
- The new status parts the app does not parse yet (`model_state`) are added to `agent-status.ts`.

### 5. Opening the window at a page

Done. One message from the main process, `tray:show`, carries where to go: `question`, `status`,
`settings` or `tracker`. The window shows the chat's question, the Status page, the Settings page or
My tracker, and ignores a target it does not know. It replaced the earlier message that only
opened the question (`settings:choose-collection`). "Choose what to collect…" sends `question`;
"Open Status", "Set a model…", "and N more" and the "Today: … tracked" line send `status`,
`settings`, `status` and `tracker`.

## Left to the builder

- How the agent waits for `resume_at`, and how a resume is logged.
- The exact `en.json` wording, within the sketch above.
- The dot's size and place in the icon, as long as it reads at 16 pt in light and dark bars.
- Whether the status read and the settings read share one poller.
- Test shape, within the constraints above: agent unit tests for set, refuse, clear on every other
  change, resume on time and at start; app unit tests for the view per state; an e2e test for the
  Settings page showing the resume time and for each new window message.
