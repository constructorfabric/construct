# Menu bar icon: timed pause, problems, first read, today's time — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The menu bar icon pauses for a set time and resumes by itself, lists problems with a fix for each (and marks the icon while there are any), and shows the first read's progress and today's tracked time.

**Architecture:** The agent keeps the resume time as `collection.resume_at` in its settings and resumes through the guarded switch-on path, retrying while refused. The app reads settings, agent status, setup status and today's tracker total in the main process; a pure `trayView` turns them into the menu, and the Electron view draws it with four icons.

**Tech Stack:** Rust (agent: serde, `time` 0.3), TypeScript/Electron 45 (app), vitest (unit), Playwright `_electron` (e2e).

**Spec:** `docs/superpowers/specs/2026-12-15-tray-status-design.md`

## Global Constraints

- Wire format: `collection.resume_at` is a UTC RFC 3339 string, present only while paused with a time.
- The agent refuses a `resume_at` not in the future, more than 7 days ahead, or with `enabled` other than `false`.
- Every change of `enabled` without a `resume_at` clears `resume_at` (Resume, Settings switch, plain Pause, erasure).
- A due resume goes through `Manager::apply_settings`; a refusal keeps `resume_at`; retry every 10 seconds.
- "Until tomorrow" = next local midnight, computed in the app.
- At most three problem lines, then "and N more" leading to Status.
- The icon mark is a shape (a dot), never a colour; macOS icons stay templates.
- The menu is rebuilt only when its view changed (keep `TrayModel.render`'s key check).
- All menu text goes through `app/src/en.json` (`Tray.*` keys).
- Nothing of what is being read now (app, window or chat text) appears in the menu.
- Settings, status and setup are read every 5 seconds; today's tracked time every 60 seconds.
- Commit steps run only if the person has asked for commits on this branch; otherwise skip them and leave the changes in the worktree.

## Review Focus

- The agent restarts after the resume time passed while the host is still starting: collection must come on once the host is ready, not stay off and not come on before. Pinned in Task 2 (`resumes_after_refusals_once_allowed`).
- An erasure during a timed pause: collection must stay off afterwards. Pinned in Task 1 (`an_off_switch_without_a_time_clears_it`) — the erasure uses that update.
- The clock is changed back (resume time now far ahead) or a caller sends a past time: refused, nothing saved. Pinned in Task 1 (`a_resume_time_is_refused_unless_ahead_and_off`).
- An older agent that sends no `resume_at`, or a status reply without `model_state`: the menu shows no time and no model problem rather than failing. Pinned in Task 3 and Task 5.
- A person with Claude Code chosen and no own model: no "nothing to run on" problem while Claude Code works. Pinned in Task 5 (`claude code that works is no problem`).

______________________________________________________________________

### Task 1: The agent keeps a resume time

**Files:**

- Modify: `agent/Cargo.toml:25` (add the `serde-well-known` feature to `time`)
- Modify: `agent/src/settings.rs` (`Collection`, `StoredCollection`, `CollectionUpdate`, `merged`, `Settings`, `get_response`)
- Test: `agent/src/settings.rs` (its `mod tests`)

**Interfaces:**

- Produces: `Collection.resume_at: Option<OffsetDateTime>` (serialized with `time::serde::rfc3339::option`, `skip_serializing_if = "Option::is_none"`); `Settings::resume_due(&self, now: OffsetDateTime) -> bool`; `Settings::note_resume_refused(&self, reason: Option<String>)`; `Settings::resume_refused(&self) -> Option<String>`; `Error::InvalidResumeTime` (its `as_str()`: `"the resume time is not valid"`); `settings-get` reply gains `collection.resume_at` and, while set, top-level `"resume_refused": "<reason>"`.

- [ ] **Step 1: Write the failing tests** in `settings.rs` `mod tests`, using the existing `scratch` and `update` helpers:

```rust
#[test]
fn a_timed_pause_keeps_its_time_and_reads_it_back() {
    let s = Settings::open(&scratch("resume-keep")).unwrap();
    s.apply(update(r#"{"answered":true,"collection":{"enabled":true}}"#)).unwrap();
    let at = OffsetDateTime::now_utc() + time::Duration::hours(1);
    let line = format!(r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#, at.format(&Rfc3339).unwrap());
    s.apply(update(&line)).unwrap();
    assert!(!s.collection().enabled);
    assert_eq!(s.collection().resume_at.map(OffsetDateTime::unix_timestamp), Some(at.unix_timestamp()));
    let reopened = Settings::open(&scratch_path("resume-keep")).unwrap(); // same dir
    assert!(reopened.collection().resume_at.is_some());
    let reply: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
    assert!(reply["collection"]["resume_at"].is_string());
}

#[test]
fn a_resume_time_is_refused_unless_ahead_and_off() {
    // past, 7 days + 1 minute ahead, with enabled:true, and without enabled: each Err(InvalidResumeTime), file unchanged
}

#[test]
fn an_off_switch_without_a_time_clears_it() {
    // timed pause, then {"collection":{"enabled":false}} → resume_at None (a real change, saved)
}

#[test]
fn an_on_switch_clears_the_time() { /* timed pause, then enabled:true → resume_at None */ }

#[test]
fn a_new_time_replaces_the_old_one() { /* two timed pauses → the second time is kept */ }

#[test]
fn a_resume_is_due_only_when_off_with_a_past_time() {
    // resume_due(now) false with no time; false before the time; true at and after it
}

#[test]
fn a_refusal_is_told_in_the_reply_while_a_time_is_set() {
    // note_resume_refused(Some("collection stays off: the Construct host is not ready yet")) →
    // get_response()["resume_refused"] is that text; after enabled:true it is absent
}
```

Use the test module's way of reopening a directory (the `scratch` helper returns the dir; reopen with `Settings::open(&dir)`), not the illustrative `scratch_path`.

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p construct-agent --lib settings::tests -- resume time` (with `export PATH="$(dirname $(rustup which cargo)):$PATH"`)
Expected: compile errors: no field `resume_at`, no method `resume_due`.

- [ ] **Step 3: Implement**

- `Collection` stays `Copy` (`OffsetDateTime` is `Copy`). `StoredCollection` and `From` carry the field; a file without it reads as `None`. The `every_switch_is_asked` test is unaffected because `None` is not serialized.

- `CollectionUpdate.resume_at: Option<String>`. In `merged`: when `resume_at` is given, parse it as RFC 3339; require `c.enabled == Some(false)`, the time after `now_utc()`, and no more than `now + 7 days`; else `Err(Error::InvalidResumeTime)`. Then: `resume_at` given → set it; `enabled` given without `resume_at` → `None`.

- `Settings` gets an in-memory `resume_refused: Mutex<Option<String>>` (not in `Data`, never saved). `get_response` adds `"resume_refused"` only while `resume_at` is set and a reason is held; `apply` clears the held reason whenever the saved `resume_at` becomes `None`.

- `resume_due(now)`: `!enabled && resume_at.is_some_and(|t| t <= now)`.

- [ ] **Step 4: Run the tests and the whole settings module**

Run: `cargo test -p construct-agent --lib settings::` then `cargo clippy -p construct-agent --all-targets -- -D warnings`
Expected: all pass, no warnings.

- [ ] **Step 5: Commit**

```bash
git add agent/Cargo.toml agent/src/settings.rs Cargo.lock
git commit -m "feat(agent): keep a resume time with a pause of collection"
```

### Task 2: The agent resumes on time

**Files:**

- Create: `agent/src/resume.rs`
- Modify: `agent/src/lib.rs` (add `pub mod resume;`), `agent/src/main.rs` (spawn it next to `manage.spawn()`, around line 914)
- Test: `agent/src/resume.rs` (`mod tests`)

**Interfaces:**

- Consumes: Task 1's `resume_due`, `note_resume_refused`, `Update::parse`.

- Produces: `pub fn resume_once(settings: &Settings, apply: &dyn Fn(Update) -> Result<(), String>, now: OffsetDateTime)`; `pub fn spawn(settings: Settings, apply: impl Fn(Update) -> Result<(), String> + Send + 'static)` (checks every 10 seconds, first check at once).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn nothing_happens_before_the_time() { /* apply is never called; resume_at kept */ }

#[test]
fn a_due_time_switches_collection_on_through_apply() {
    // apply records the update it got: exactly {"collection":{"enabled":true}}; after the real
    // settings.apply of it, enabled is true and resume_at None
}

#[test]
fn a_refused_resume_keeps_the_time_and_tells_why() {
    // apply returns Err("collection stays off: the Construct host is not ready yet") →
    // resume_at still set, settings.resume_refused() == Some(that text)
}

#[test]
fn resumes_after_refusals_once_allowed() {
    // apply refuses twice, then applies: after three resume_once calls collection is on,
    // resume_refused() is None
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p construct-agent --lib resume::`
Expected: FAIL to compile (module empty).

- [ ] **Step 3: Implement `resume_once` and `spawn`**

`resume_once`: if `resume_due(now)`, build the update from `r#"{"collection":{"enabled":true}}"#`, call `apply`; on `Ok` call `note_resume_refused(None)` and log `resume: collection is on again`; on `Err(reason)` call `note_resume_refused(Some(reason))` and log once per distinct reason. In `main.rs`, `apply` is `move |u| manage.apply_settings(u)` where a `Manager` exists, else `move |u| settings.apply(u).map_err(|e| e.as_str().to_owned())`.

- [ ] **Step 4: Run the tests and clippy**

Run: `cargo test -p construct-agent --lib resume:: && cargo clippy -p construct-agent --all-targets -- -D warnings`
Expected: PASS, no warnings.

- [ ] **Step 5: Commit**

```bash
git add agent/src/resume.rs agent/src/lib.rs agent/src/main.rs
git commit -m "feat(agent): resume collection at the time a pause was set for"
```

### Task 3: The app reads and sends the resume time

**Files:**

- Modify: `app/src/agent-settings.ts` (`CollectionSettings`, `CollectionInput`, `parseCollectionInput`, `collectionSetLine`, `parseSettingsReply`, the `withCollectionReply` input type)
- Test: `app/unit/agent-settings.test.ts`

**Interfaces:**

- Produces: `CollectionSettings.resumeAt?: number` (ms since the epoch), `SettingsResult` ok branch gains `resumeRefused: string | null`; `CollectionInput` gains `resumeAt?: number`; `collectionSetLine({ enabled: false, resumeAt })` writes `"resume_at": new Date(resumeAt).toISOString()`.

- [ ] **Step 1: Write the failing tests**

```ts
it('reads the resume time and the refusal of a timed pause', () => {
  const reply = parseSettingsReply(replyWith({ collection: { ...off, resume_at: '2026-12-15T11:00:00Z' }, resume_refused: 'collection stays off: the Construct host is not ready yet' }));
  expect(reply.ok && reply.collection.resumeAt).toBe(Date.parse('2026-12-15T11:00:00Z'));
  expect(reply.ok && reply.resumeRefused).toBe('collection stays off: the Construct host is not ready yet');
});
it('reads a reply without a resume time, as an older agent sends', () => {
  const reply = parseSettingsReply(replyWith({ collection: off }));
  expect(reply.ok && reply.collection.resumeAt).toBeUndefined();
  expect(reply.ok && reply.resumeRefused).toBeNull();
});
it('a resume time that is not a time is taken as none', () => { /* resume_at: 'soon' → undefined */ });
it('writes a timed pause as one update', () => {
  expect(collectionSetLine({ enabled: false, resumeAt: Date.parse('2026-12-15T11:00:00Z') }))
    .toBe('settings-set {"collection":{"enabled":false,"resume_at":"2026-12-15T11:00:00.000Z"}}');
});
it.each([[{ resumeAt: 1 }], [{ enabled: true, resumeAt: 1 }], [{ enabled: false, resumeAt: Number.NaN }]])(
  'refuses %o as collection input', (input) => { expect(parseCollectionInput(input)).toBeNull(); });
```

Use the file's existing reply-building helper in place of `replyWith`/`off`.

- [ ] **Step 2: Run to verify they fail**

Run: `cd app && npx vitest run unit/agent-settings.test.ts`
Expected: FAIL on `resumeAt` / `resumeRefused`.

- [ ] **Step 3: Implement** the fields above; `parseCollectionInput` accepts `resumeAt` only as a finite number together with `enabled: false`.

- [ ] **Step 4: Run** `npx vitest run unit/agent-settings.test.ts unit/settings-calls.test.ts && npx tsc --noEmit -p .` — Expected: PASS, no type errors.

- [ ] **Step 5: Commit** `git add app/src/agent-settings.ts app/unit/agent-settings.test.ts && git commit -m "feat(app): read and send the resume time of a pause"`

### Task 4: The resume time in words, and in Settings

**Files:**

- Create: `app/src/resume-label.ts`
- Modify: `app/src/en.json`, `app/src/ui/CollectionSettingsForm.tsx` (under the switch `#collection-enabled`, around line 324)
- Test: `app/unit/resume-label.test.ts`, `app/tests/your-data.spec.ts`

**Interfaces:**

- Produces: `resumeLabel(resumeAt: number, now: Date): string` — same local day → `"15:00"`; next local day → `"tomorrow at 00:00"`; later → `"Mon 21 Dec at 09:00"` (date-fns `EEE d MMM 'at' HH:mm`). `nextMidnight(now: Date): number`.

- en.json: `"Resume.At": "Resumes at {{time}}"`, `"Resume.Resuming": "Resuming collection…"`.

- [ ] **Step 1: Write the failing tests**

```ts
const now = new Date(2026, 11, 15, 14, 0);
it.each([
  [new Date(2026, 11, 15, 15, 0), '15:00'],
  [new Date(2026, 11, 16, 0, 0), 'tomorrow at 00:00'],
  [new Date(2026, 11, 21, 9, 0), 'Mon 21 Dec at 09:00'],
])('says %s as %s', (at, said) => { expect(resumeLabel(at.getTime(), now)).toBe(said); });
it('tomorrow is the next local midnight', () => {
  expect(nextMidnight(now)).toBe(new Date(2026, 11, 16, 0, 0).getTime());
});
```

e2e in `your-data.spec.ts`: write the settings file with `{version:1, answered:true, collection:{enabled:false, resume_at:<now + 1 h, RFC 3339>}}` (stop/start the agent as `consent.spec.ts`'s `unanswered` does), open Settings, expect `#collection-resume` to have text `Resumes at HH:mm` (computed in the test), and the switch `#collection-enabled` unchecked; click the switch on, expect `#collection-resume` hidden.

- [ ] **Step 2: Run to verify they fail** — `npx vitest run unit/resume-label.test.ts`; e2e after `npm run pretest`: `npx playwright test tests/your-data.spec.ts -g "Resumes at"`. Expected: FAIL.

- [ ] **Step 3: Implement** `resume-label.ts` and, in the form, a line `#collection-resume` under the switch: `Resume.At` with `resumeLabel(settings.resumeAt, new Date())` while `resumeAt` is set and not passed; `Resume.Resuming` (plus `resumeRefused` when present) once passed.

- [ ] **Step 4: Run** the unit test and the e2e test again — Expected: PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(app): show when a paused collection resumes"` with the four files.

### Task 5: Today's tracked time, shared with My tracker

**Files:**

- Create: `app/src/today-tracked.ts`
- Modify: `app/src/ui/TimeTracker.tsx:43-49` (`tasksFrom` uses `trackedTotal`)
- Test: `app/unit/today-tracked.test.ts`

**Interfaces:**

- Consumes: `trackerBlock`, `tasksOf` (`app/src/ui/time-tracker.ts`), `periodDays` (`app/src/ui/dashboard-period.ts`), `DashboardHandlers` (`app/src/dashboard-calls.ts`).

- Produces: `trackedTotal(groups: readonly GroupMinutes[], totalMinutes: number): number` (sum of `tasksOf` minutes); `todayTracked(dashboard: Pick<DashboardHandlers, 'document' | 'numbers'>, now: Date): Promise<number | null>` — `null` when there is no tracker block, the document or numbers read fails, or the agent is still reading the history.

- [ ] **Step 1: Write the failing tests**

```ts
it('counts today the way My tracker does', async () => {
  // document with a task_list widget "w1"; numbers returns groups that tasksOf rounds;
  // expect numbers called with { days: periodDays('today', now), widget: 'w1' } and the result equal to trackedTotal(groups, total)
});
it('is null without a tracker block', async () => { /* document with no task_list/time_spent → null, numbers not called */ });
it('is null while the history is read', async () => { /* numbers → { ok:false, reading:true } → null */ });
```

- [ ] **Step 2: Run to verify they fail** — `npx vitest run unit/today-tracked.test.ts` — Expected: FAIL (module missing).
- [ ] **Step 3: Implement** both functions; `tasksFrom` in `TimeTracker.tsx` computes its `total` with `trackedTotal`.
- [ ] **Step 4: Run** `npx vitest run unit/today-tracked.test.ts unit/time-tracker.test.ts && npx tsc --noEmit -p .` — Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "refactor(app): count today's tracked time in one place"`.

### Task 6: What the menu says (pure view)

**Files:**

- Modify: `app/src/collection-tray.ts` (`TrayState`, `TrayAction`, `TrayItem`, `trayView`, new `trayProblems`), `app/src/agent-status.ts` (parse `model_state`, and `result` of the Claude Code `chat`), `app/src/en.json`
- Test: `app/unit/collection-tray.test.ts`, `app/unit/agent-status.test.ts`

**Interfaces:**

- Consumes: Task 3's `resumeAt`, `resumeRefused`; Task 4's `resumeLabel`; `AgentStatus`, `SetupStatus`.

- Produces:

  - `AgentStatus` running branch: `modelState?: 'not_configured' | 'configured' | 'key_rejected'`; `ChatHarness.result?: string`.
  - `TrayAction = 'pause-hour' | 'pause-tomorrow' | 'pause' | 'resume' | 'choose' | 'open' | 'open-status' | 'open-settings' | 'open-tracker' | 'allow-accessibility' | 'allow-automation' | 'allow-screen_recording' | 'allow-input_monitoring' | 'quit'`.
  - `TrayItem` adds `{ kind: 'submenu'; label: string; items: readonly TrayItem[] }`.
  - `interface TrayProblem { readonly text: string; readonly action: TrayAction; readonly actionLabel: string }`.
  - `trayProblems(state: TrayState, status: AgentStatus | null): TrayProblem[]` — in the spec's order: agent not answering → `open-status`; unanswered → `choose`; each `screen.missing` grant when `screen.state === 'needs_permission'` → `allow-<grant>`; each connector with `state === 'failed'` and `screen.state === 'failed'` → `open-status`; nothing to run on → `open-settings` (harness `model` with `modelState` `not_configured`/`key_rejected`; harness `claude-code` with `result` one of `not installed`, `not signed in`, `does not start`).
  - `interface TrayInput { state; settings: SettingsResult | null; problems: readonly TrayProblem[]; firstRead: SetupStatus | null; todayMinutes: number | null; busy: boolean; error: string | null; now: Date }` and `trayView(input: TrayInput): TrayView`; `TrayView` gains `attention: boolean`.
  - `TrayState` adds `'resuming'` (off, answered, `resumeAt` passed).

- en.json (exact): `Tray.State.pausedUntil`: `"Collection paused until {{time}}"`, `Tray.State.resuming`: `"Resuming collection…"`, `Tray.PauseMenu`: `"Pause collection"`, `Tray.PauseHour`: `"For 1 hour"`, `Tray.PauseTomorrow`: `"Until tomorrow"`, `Tray.PauseIndefinitely`: `"Until I resume"`, `Tray.FirstRead`: `"Reading your history: {{percent}}%"`, `Tray.Today`: `"Today: {{time}} tracked"`, `Tray.More`: `"and {{count}} more"`, `Tray.Problem.Agent`: `"The agent does not answer"`, `Tray.Problem.Unanswered`: `"Nothing is collected until you choose"`, `Tray.Problem.Grant`: `"{{grant}} is not allowed"`, `Tray.Problem.Source`: `"{{source}} cannot be read"`, `Tray.Problem.Chat`: `"The chat has nothing to run on"`, `Tray.Fix.Status`: `"Open Status"`, `Tray.Fix.Grant`: `"Allow {{grant}}…"`, `Tray.Fix.Settings`: `"Set a model…"`. Grant and source names reuse the existing Status page keys.

- [ ] **Step 1: Write the failing tests** (in `collection-tray.test.ts`, building `AgentStatus` values by hand):

```ts
it('claude code that works is no problem', () => {
  expect(trayProblems('on', running({ chat: { harness: 'claude-code', label: 'Claude Code', result: 'works' }, modelState: 'not_configured' }))).toEqual([]);
});
it('lists a missing permission with the item that opens its pane', () => {
  expect(trayProblems('on', running({ screen: needs(['accessibility']) }))).toEqual([
    { text: 'Accessibility is not allowed', action: 'allow-accessibility', actionLabel: 'Allow Accessibility…' },
  ]);
});
it('a status without model_state shows no model problem', () => { /* harness model, modelState undefined → [] */ });
it('shows three problems and then how many more, leading to Status', () => { /* five problems → 3 text+action pairs, then { action: 'open-status', label: 'and 2 more' } */ });
it('marks the icon while there is a problem, and only then', () => { /* attention true with one; false with none, also when paused */ });
it('says until when a timed pause lasts, with the other pauses still offered', () => {
  // resumeAt 15:00 today, now 14:00 → first text 'Collection paused until 15:00'; items include 'Resume collection'
  // and a submenu 'Pause collection' with 'For 1 hour', 'Until tomorrow', 'Until I resume'
});
it('says it is resuming once the time passed, with the reason when refused', () => {
  // state 'resuming', resumeRefused set → 'Resuming collection…' then the reason as text
});
it('shows the first read and hides today while it runs', () => {
  // firstRead state 'reading_and_building' → 'Reading your history: 66%'; no 'Today' line even with todayMinutes 200
});
it('shows today when there is time, as an item that opens My tracker', () => {
  // todayMinutes 200 → { action: 'open-tracker', label: 'Today: 3 h 20 min tracked' }; 0 or null → absent
});
it('offers the three pauses while collecting', () => { /* submenu with pause-hour, pause-tomorrow, pause */ });
```

`agent-status.test.ts`: `model_state` and the Claude Code `result` are read; an unknown `model_state` value reads as undefined.

- [ ] **Step 2: Run to verify they fail** — `npx vitest run unit/collection-tray.test.ts unit/agent-status.test.ts` — Expected: FAIL.
- [ ] **Step 3: Implement.** First-read percent uses the onboarding's map (`idle 0, writing_files 33, reading_and_building 66, done 100`) — move it from `app/src/ui/Onboarding.tsx:376` to `dashboard-setup-protocol.ts` as `setupProgress` and import it in both; shown only for `writing_files` and `reading_and_building`. Time format for Today: reuse the tracker's existing minutes formatter in `time-tracker.ts`. The existing `Choose what to collect…` item stays the switch while unanswered; the unanswered problem line has no second action item (its action is that switch).
- [ ] **Step 4: Run** the two test files and `npx tsc --noEmit -p .` — Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "feat(app): the menu bar menu tells problems, the first read and today's time"`.

### Task 7: The model reads everything and pauses for a while

**Files:**

- Modify: `app/src/collection-tray.ts` (`TrayModelDeps`, `TrayModel`)
- Test: `app/unit/collection-tray.test.ts`

**Interfaces:**

- Consumes: Task 6's `trayView`, `trayProblems`; Task 4's `nextMidnight`.

- Produces: `TrayModelDeps` = `{ read; readStatus: () => Promise<AgentStatus>; readSetup: () => Promise<SetupResult>; readToday: () => Promise<number | null>; save: (input: CollectionInput) => Promise<SettingsResult>; render; changed; now: () => Date }`; `TrayModel.refresh()` reads settings, status and setup; `TrayModel.refreshToday()`; `TrayModel.pause(until: 'hour' | 'tomorrow' | 'indefinitely'): Promise<void>`; `TrayModel.resume(): Promise<void>` (replaces `switchTo`).

- [ ] **Step 1: Write the failing tests**

```ts
it('pauses for an hour from now', async () => {
  // now 14:00 → save called with { enabled: false, resumeAt: <15:00 ms> }
});
it('pauses until the next midnight', async () => { /* resumeAt = nextMidnight(now) */ });
it('changes a timed pause to one until resumed', async () => { /* paused with time, pause('indefinitely') → save({ enabled: false }) */ });
it('a status read that fails shows the agent problem', async () => { /* readStatus rejects → problem 'The agent does not answer' */ });
it('an old read does not overwrite a newer change', async () => { /* existing test, kept passing with the new deps */ });
```

- [ ] **Step 2: Run to verify they fail** — `npx vitest run unit/collection-tray.test.ts` — Expected: FAIL.
- [ ] **Step 3: Implement.** Pause and resume keep today's guard (no second change while one is on its way; the "changes" counter drops older reads). `pause` is allowed while `on` or `paused`; `resume` while `paused` or `resuming`.
- [ ] **Step 4: Run** `npx vitest run unit/collection-tray.test.ts` — Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "feat(app): pause collection for an hour or until tomorrow from the menu bar"`.

### Task 8: The icon, the submenu, and reading in the main process

**Files:**

- Modify: `app/assets/tray/on.svg`, `app/assets/tray/paused.svg` (a `MARK` placeholder group), `app/assets/tray/render.sh` (render `onMark`, `pausedMark` and their templates); new PNGs in `app/assets/tray/`
- Modify: `app/src/collection-tray-view.ts`, `app/src/main.ts` (the tray's deps, around line 591)
- Test: `app/unit/collection-tray-view.test.ts`, `app/unit/electron-stand-in.ts` (submenus)

**Interfaces:**

- Consumes: Task 7's `TrayModelDeps`; `readAgentStatus` (`app/src/agent-socket.ts`); the setup handlers' status (`createDashboardSetupHandlers`, `main.ts:421`); Task 5's `todayTracked` with `createDashboardHandlers`; `systemPaneAddress` in `app/src/external.ts` for `allow-<grant>`.

- Produces: four icons per platform; `refreshMs = 5000` and `todayMs = 60_000` pollers.

- [ ] **Step 1: Write the failing tests**

```ts
it('shows the marked icon while there is a problem', async () => {
  // readStatus resolves needs_permission accessibility → tray.image is onMarkTemplate; tooltip 'Construct Browser: Accessibility is not allowed'
});
it('opens the pane of a missing permission', async () => { /* click 'Allow Accessibility…' → calls ['pane accessibility'] */ });
it('pauses for an hour from the submenu', async () => { /* click submenu item 'For 1 hour' → calls ['save false 15:00'] */ });
```

Extend `start()` with stub `readStatus`, `readSetup`, `readToday`, `openPane`, `openPage`.

- [ ] **Step 2: Run to verify they fail** — `npx vitest run unit/collection-tray-view.test.ts` — Expected: FAIL.
- [ ] **Step 3: Implement.** Mark: a filled dot, radius 2.6, centred at (15, 3) in the 18×18 view box, with the ring masked out under it (as `paused.svg` masks its corner). Run `assets/tray/render.sh`. The view deps gain `openPane(grant)` and `openPage(page: 'status' | 'settings' | 'tracker')`; until Task 9, `openPage` only brings the window forward (`openFromTray`).
- [ ] **Step 4: Run** the unit tests, then `npm run pretest` and open the built app; look at the menu bar in light and dark — Expected: tests PASS; the dot reads at menu bar size.
- [ ] **Step 5: Commit** `git commit -m "feat(app): mark the menu bar icon while something needs attention"`.

### Task 9: Open the window at the page an item names (after the Choose fix is merged)

**Files:**

- Modify: `app/src/agent-settings.ts` / `app/src/preload.ts` (replace `SETTINGS_CHOOSE_COLLECTION_CHANNEL` and `onChooseCollection` with `TRAY_SHOW_CHANNEL = 'tray:show'` and `onTrayShow(listener: (target: TrayTarget) => void)`), `app/src/main.ts`, `app/src/ui/App.tsx`
- Test: `app/tests/consent.spec.ts` (the existing Choose test, moved to the new message), new e2e in `app/tests/chat-dock.spec.ts` or a new `app/tests/tray-show.spec.ts`

**Interfaces:**

- Produces: `type TrayTarget = 'question' | 'status' | 'settings' | 'tracker'`; the window: `question` → `showChat('page')`; `status` → `openPage('status')`; `settings` → `openPage('settings')`; `tracker` → `openPage('dashboard')`. A target that is not one of these is ignored.

- [ ] **Step 1: Write the failing e2e tests**: for each target, open the app on the Browser page, send `tray:show` with it from the main process (`BrowserWindow.getAllWindows()[0].webContents.send('tray:show', target)`), and expect that page's `h1` (`Status`, `Settings`, `My tracker`) or `#onboarding-start` for `question`.

- [ ] **Step 2: Run to verify they fail** — `npm run pretest && npx playwright test tests/tray-show.spec.ts` — Expected: FAIL.

- [ ] **Step 3: Implement**; `openPage` in the view deps sends `tray:show` after `openFromTray()`.

- [ ] **Step 4: Run** `npx playwright test tests/tray-show.spec.ts tests/consent.spec.ts` — Expected: PASS.

- [ ] **Step 5: Commit** `git commit -m "feat(app): menu bar items open the window at their page"`.

### Final check

- [ ] `cd agent && cargo test && cargo clippy --all-targets -- -D warnings`
- [ ] `cd app && npx tsc --noEmit -p . && npm run lint && npx vitest run && npx playwright test tests/consent.spec.ts tests/your-data.spec.ts tests/tray-show.spec.ts`
- [ ] Install the build in `/Applications` and try each menu item on the fresh-install state and after answering onboarding.
