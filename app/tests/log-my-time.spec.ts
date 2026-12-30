import type { ElectronApplication, Page } from '@playwright/test';
import { USER_NAME_CHANNEL } from '../src/agent-status';
import { closeChat, expect, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { gridPlaces, settingsReply, widget } from './dashboard-shared';
import { screenshotBothThemes } from './screenshots';

type Fields = Record<string, unknown>;

const cardId = '00000000000000b1';
const sinceText = '8 Dec 00:00';
const whatText = `Submit spent time since ${sinceText}`;
const lineText =
  'Adds the time tracked on your tickets since then to your own tracker: one work item per ticket and day, with a comment made from your task names. Only that time counts, and time with no ticket is left out.';
const logItText =
  "Runs your own coding agent once, with the time tool of your tracker's connector. Nothing is added anywhere else.";
const skipText =
  'Skips it: the time since then stays unsubmitted, and the next suggestion starts now.';

/** The suggestion Log my time, as the agent keeps it: no quote, no session, a frozen period. */
function logMyTimeCard(fields: Fields = {}): Fields {
  return {
    id: cardId,
    kind: 'idea',
    from: 'you',
    what: whatText,
    line: lineText,
    source: 'time-tracker',
    session: '',
    time: new Date(Date.now() - 20 * 60_000).toISOString(),
    quote: '',
    choices: [
      { id: 'log_time', label: 'Submit it', does: logItText },
      { id: 'dismiss', label: 'Dismiss', does: skipText },
    ],
    state: 'open',
    time_log: { since: '2026-12-08T00:00:00+01:00', until: '2026-12-08T10:00:00+01:00' },
    ...fields,
  };
}

/** What the stand-in agent holds: the suggestion, if any, and every line it was asked. */
interface Agent {
  card: Fields | null;
  /** True while the person has no time on tickets to submit: the agent says so and makes no card. */
  nothing: boolean;
  readonly lines: string[];
}

const samples = [
  { name: 'Fix the export of the report', project: 'Atlas', ticket: 'ATL-14', minutes: 95 },
  { name: 'Review the notes of the planning', project: 'Atlas', ticket: 'ATL-9', minutes: 40 },
  { name: 'Answer the questions of the support', project: 'Orchard', ticket: '', minutes: 25 },
];

/** The numbers of the tracker the stand-in answers with: a few made-up tasks. */
function numbersReply(days: readonly { readonly label: string }[]): string {
  const total = samples.reduce((sum, task) => sum + task.minutes, 0);
  return JSON.stringify({
    total_minutes: total,
    session_count: samples.length,
    hidden_project_count: 0,
    groups: samples.map((task) => ({
      key: [task.name, 'No product', 'Development', task.ticket || 'No ticket', task.project].join(
        '\u001f',
      ),
      minutes: task.minutes,
      share: task.minutes / total,
      session_count: 1,
      task: {
        name: task.name,
        product: '',
        project: task.project,
        activity: 'Development',
        ticket: task.ticket,
        ticket_url: '',
        epic: '',
        story: '',
        unclear: false,
      },
    })),
    activities: [],
    days: days.map((day, index) => ({ label: day.label, minutes: index === 0 ? total : 0 })),
  });
}

const trackerDocument = gridPlaces([
  widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
  widget('tasks', 'task_list', [0, 6, 12, 11]),
]);

function answer(agent: Agent): (line: string) => string {
  return (line) => {
    if (line.startsWith('dashboard-numbers ')) {
      const request = JSON.parse(line.slice('dashboard-numbers '.length)) as {
        days: { label: string }[];
      };
      return numbersReply(request.days);
    }
    if (line === 'dashboard-get') {
      return JSON.stringify({ document: trackerDocument });
    }
    if (line === 'settings-get') {
      return settingsReply(true);
    }
    if (line === 'chat-list') {
      return JSON.stringify({ conversations: [] });
    }
    if (line === 'suggestions-all') {
      return JSON.stringify({ suggestions: agent.card === null ? [] : [agent.card] });
    }
    if (line === 'suggestion-time-card') {
      agent.lines.push(line);
      if (agent.card?.state === 'open' && agent.card.run === undefined) {
        return JSON.stringify({ suggestion: agent.card });
      }
      if (agent.nothing) {
        return JSON.stringify({ error: `Nothing to submit since ${sinceText}` });
      }
      agent.card = logMyTimeCard();
      return JSON.stringify({ suggestion: agent.card });
    }
    if (line.startsWith('suggestion-run ')) {
      agent.lines.push(line);
      if (agent.card === null) {
        return JSON.stringify({ error: 'no open suggestion has this id' });
      }
      agent.card.run = { option: 'log_time', status: 'running', message: '' };
      return JSON.stringify({ suggestion: agent.card });
    }
    if (line.startsWith('suggestion-preview ')) {
      return JSON.stringify({ uses: { skills: [], preferences: [] } });
    }
    if (line.startsWith('suggestion-progress ')) {
      return JSON.stringify({ running: false, session: 'run-1', last: 0, entries: [] });
    }
    if (line.startsWith('suggestion-dismiss ')) {
      agent.lines.push(line);
      return JSON.stringify({ suggestion: { ...agent.card, state: 'dismissed' } });
    }
    return JSON.stringify({
      status: 'running',
      version: '0.1.0',
      pid: 42,
      model: 'example-model',
    });
  };
}

/** Shows another name than the account's in the sidebar, so that a screenshot shows nobody real. */
async function showAccountName(app: ElectronApplication, page: Page): Promise<void> {
  await app.evaluate(
    ({ ipcMain }, { channel, shown }) => {
      ipcMain.removeHandler(channel);
      ipcMain.handle(channel, () => shown);
    },
    { channel: USER_NAME_CHANNEL, shown: 'Alex Morgan' },
  );
  await page.reload();
}

/** Opens the page with the room the chat takes, and a name that is made up. */
async function openPage(
  app: ElectronApplication,
  page: Page,
  name: string,
  heading: string,
): Promise<void> {
  await showAccountName(app, page);
  await page.getByRole('button', { name, exact: name === 'My tracker' }).click();
  await closeChat(page);
  await expect(page.getByRole('heading', { name: heading, level: 1 })).toBeVisible();
}

async function withTracker(
  session: Session,
  agent: Agent,
  check: (page: Page) => Promise<void>,
): Promise<void> {
  await withStandIn(session, answer(agent), async (page, app) => {
    // Before the page is loaded again, so that all its timers are on the clock `soon` moves.
    await page.clock.install();
    await openPage(app, page, 'My tracker', 'My tracker');
    await check(page);
  });
}

/** Moves the page's clock from one look at the agent to the next, until `check` passes. */
async function soon(page: Page, check: (quick: { timeout: number }) => Promise<void>) {
  await expect(async () => {
    await page.clock.fastForward(5_000);
    await check({ timeout: 1_000 });
  }).toPass({ timeout: 15_000 });
}

const button = (page: Page) => page.getByRole('button', { name: /Submit spent time|Submitting/ });
const state = (page: Page) => page.locator('[data-log-state]');

const report =
  '**Submitted** 1 h 35 min on ATL-14 and 40 min on ATL-9 for 8 Dec.\n\nLeft out: 25 min with no ticket.';

/** The card after a run that ended with `outcome` in its last line. */
function doneCard(outcome: string, state = 'open'): Fields {
  return logMyTimeCard({
    state,
    run: { option: 'log_time', status: 'done', message: report },
    time_log: {
      since: '2026-12-08T00:00:00+01:00',
      until: '2026-12-08T10:00:00+01:00',
      outcome,
    },
  });
}

/** Where the button and its row are: they must stay where they are whatever the line says. */
async function placeOf(page: Page): Promise<{ button: string; row: string }> {
  const place = async (locator: ReturnType<Page['locator']>): Promise<string> => {
    const box = await locator.boundingBox();
    return box === null ? 'none' : [box.x, box.y, box.width, box.height].map(Math.round).join(',');
  };
  return { button: await place(button(page)), row: await place(state(page)) };
}

test('the Time tracker presses Submit spent time: it says when there is nothing to submit, then makes the suggestion and runs it', async ({
  session,
}) => {
  const agent: Agent = { card: null, nothing: true, lines: [] };
  await withTracker(session, agent, async (page) => {
    await expect(button(page)).toBeEnabled();
    await expect(state(page)).toHaveAttribute('data-log-state', 'idle');
    const idle = await placeOf(page);
    await screenshotBothThemes(page, 'log-my-time-ready');

    // No time on tickets to submit: the line says since when, and nothing runs. Nothing moves.
    await button(page).click();
    await expect(page.locator('[data-log-note]')).toHaveText(
      `Nothing to submit since ${sinceText}`,
    );
    expect(agent.lines).toEqual(['suggestion-time-card']);
    await expect(button(page)).toBeEnabled();
    expect(await placeOf(page)).toEqual(idle);
    await screenshotBothThemes(page, 'log-my-time-nothing');

    // Time on tickets turns up: a press makes the suggestion on the spot and runs it.
    agent.nothing = false;
    await button(page).click();
    await expect(state(page)).toHaveAttribute('data-log-state', 'running');
    await expect(button(page)).toBeDisabled();
    await expect(button(page)).toHaveText('Submitting…');
    await expect(page.locator('[data-log-note]')).toHaveCount(0);
    await expect(page.locator('[data-log-since]')).toHaveText(whatText);
    expect(agent.lines).toEqual([
      'suggestion-time-card',
      'suggestion-time-card',
      `suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`,
    ]);
    await screenshotBothThemes(page, 'log-my-time-running');

    // The run ends: the button shows what the card did, with the first line of what was done.
    agent.card = doneCard('all');
    await soon(page, async (quick) => {
      await expect(state(page)).toHaveAttribute('data-log-state', 'done', quick);
    });
    await expect(page.locator('[data-log-done]')).toContainText(
      'Submitted 1 h 35 min on ATL-14 and 40 min on ATL-9 for 8 Dec.',
    );
    await expect(page.locator('[data-log-done]')).toContainText('Done');
    await expect(page.locator('[data-log-done]')).not.toContainText('partly');
    await expect(button(page)).toBeEnabled();
    await screenshotBothThemes(page, 'log-my-time-done');
  });
});

test('the line of the button sits in a place of its own: nothing moves when it comes, and it is announced', async ({
  session,
}) => {
  const agent: Agent = { card: logMyTimeCard(), nothing: false, lines: [] };
  await withTracker(session, agent, async (page) => {
    const live = page.locator('[data-log-status]');
    await expect(live).toHaveAttribute('role', 'status');
    await expect(live).toHaveAttribute('aria-live', 'polite');
    await expect(page.locator('[data-log-since]')).toHaveText(whatText);
    const ready = await placeOf(page);

    // A report, then a long one, then a problem: the button and its row stay where they are.
    agent.card = doneCard('all');
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-done]')).toBeVisible(quick);
    });
    expect(await placeOf(page)).toEqual(ready);
    agent.card = logMyTimeCard({
      run: { option: 'log_time', status: 'done', message: `${'Added a lot of time. '.repeat(30)}` },
    });
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-done]')).toContainText('Added a lot of time.', quick);
    });
    expect(await placeOf(page)).toEqual(ready);
    agent.card = logMyTimeCard({
      run: { option: 'log_time', status: 'failed', message: 'Your Claude Code is not signed in' },
    });
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-problem]')).toContainText('Needs a look', quick);
    });
    await expect(page.locator('[data-log-problem]')).toContainText(
      'Your Claude Code is not signed in',
    );
    expect(await placeOf(page)).toEqual(ready);
  });
});

test('a run that did not submit all of it is not shown as plain done, and a closed card shows no report', async ({
  session,
}) => {
  const agent: Agent = { card: doneCard('partly'), nothing: false, lines: [] };
  await withTracker(session, agent, async (page) => {
    await expect(state(page)).toHaveAttribute('data-log-state', 'done');
    await expect(page.locator('[data-log-done]')).toHaveAttribute('data-log-outcome', 'partly');
    await expect(page.locator('[data-log-done]')).toContainText('Done, partly submitted');
    await screenshotBothThemes(page, 'log-my-time-partly');

    agent.card = doneCard('nothing');
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-done]')).toContainText('Done, nothing submitted', quick);
    });
    agent.card = doneCard('unknown');
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-done]')).toContainText('Done, not confirmed', quick);
    });

    // The person closes the card: its report is not shown again by the button.
    agent.card = doneCard('partly', 'closed');
    await soon(page, async (quick) => {
      await expect(state(page)).toHaveAttribute('data-log-state', 'idle', quick);
    });
    await expect(page.locator('[data-log-done]')).toHaveCount(0);
    await expect(button(page)).toBeEnabled();
  });
});

test('the button runs the open suggestion and does not make a second one', async ({ session }) => {
  const agent: Agent = { card: logMyTimeCard(), nothing: false, lines: [] };
  await withTracker(session, agent, async (page) => {
    await expect(page.locator('[data-log-since]')).toHaveText(whatText);
    await button(page).click();
    await expect(state(page)).toHaveAttribute('data-log-state', 'running');
    expect(agent.lines.filter((line) => line.startsWith('suggestion-run '))).toEqual([
      `suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`,
    ]);
    // No second suggestion is asked for the run, and the button waits for the run to end.
    await expect(button(page)).toBeDisabled();
  });
});

test('the suggestion stands in New like any other, with no quote, and Submit it runs it', async ({
  session,
}) => {
  const agent: Agent = { card: logMyTimeCard(), nothing: false, lines: [] };
  await withStandIn(session, answer(agent), async (page, app) => {
    await openPage(app, page, 'Suggestions', 'Suggestions');
    await expect(page.locator('[data-tab]')).toHaveText(['New1', 'In progress0', 'Done0']);
    const row = page.locator(`li[data-suggestion="${cardId}"]`);
    await expect(row).toContainText(whatText);
    await expect(row).toContainText('From your Time tracker');
    await expect(row.locator('blockquote')).toHaveCount(0);
    await expect(row.getByRole('button', { name: 'Submit it', exact: true })).toBeEnabled();
    await expect(row.getByRole('button', { name: 'Dismiss', exact: true })).toBeEnabled();
    await screenshotBothThemes(page, 'log-my-time-suggestion');

    await row.locator('[data-suggestion-open]').click();
    const detail = page.locator(`article[data-suggestion="${cardId}"]`);
    await expect(detail.getByRole('heading', { name: whatText })).toBeVisible();
    await expect(detail.locator('blockquote')).toHaveCount(0);
    // Each sentence is there once, and Dismiss says that the time it skips stays unsubmitted.
    await expect(detail.getByText('From your Time tracker')).toHaveCount(1);
    await expect(detail.getByText(lineText)).toHaveCount(1);
    await expect(detail.getByText(logItText)).toHaveCount(1);
    await expect(detail.getByText(skipText)).toHaveCount(1);
    await expect(detail.getByText(/stays unsubmitted/)).toBeVisible();
    await screenshotBothThemes(page, 'log-my-time-suggestion-detail');

    await detail.getByRole('button', { name: 'Submit it', exact: true }).click();
    await expect
      .poll(() => agent.lines.filter((line) => line.startsWith('suggestion-run ')))
      .toEqual([`suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`]);
  });
});

test('a run that submitted only part of it is marked on its row and on its page', async ({
  session,
}) => {
  const agent: Agent = { card: doneCard('partly'), nothing: false, lines: [] };
  await withStandIn(session, answer(agent), async (page, app) => {
    await openPage(app, page, 'Suggestions', 'Suggestions');
    await page.locator('[data-tab="done"]').click();
    const row = page.locator(`li[data-suggestion="${cardId}"]`);
    await expect(row.locator('[data-row-logged="partly"]')).toHaveText('Partly submitted');
    await screenshotBothThemes(page, 'log-my-time-partly-row');
    await row.locator('[data-suggestion-open]').click();
    const detail = page.locator(`article[data-suggestion="${cardId}"]`);
    await expect(detail.locator('[data-detail-logged="partly"]')).toContainText('Partly submitted');
    await screenshotBothThemes(page, 'log-my-time-partly-detail');
  });
});

const unsureText =
  ' Some of this time may be in your tracker already: an earlier run for this period had called your tracker\'s tool when it was cut off (or the agent restarted while it ran), or did not say what it submitted. Submit it adds a line only when it can see in your tracker that it is missing. Look in your tracker first: what you find there is not counted here. "Submit all not reported, even if the tracker has it" adds all the listed time that no run reported as added, and time that is in your tracker already is then in it twice. Dismiss skips the period.';
const checkedLabel = 'Submit all not reported, even if the tracker has it';
const checkedText =
  'Use it only after you looked in your tracker. It adds every line listed that no run reported as added, as if no earlier run had been unclear. A line that is in your tracker already and in no report is added a second time.';
/** What a run would add, as the card keeps it: a ticket, a day, minutes. */
const pending = [
  { ticket: 'ATL-14', day: '2026-12-08', minutes: 95 },
  { ticket: 'ATL-9', day: '2026-12-08', minutes: 40 },
  { ticket: 'ATL-9', day: '2026-12-07', minutes: 120 },
];
const unsureChoices = [
  { id: 'log_time', label: 'Submit it', does: logItText },
  { id: 'log_checked', label: checkedLabel, does: checkedText },
  { id: 'dismiss', label: 'Dismiss', does: skipText },
];

test('a period that may be in the tracker already says so, and the person who looked can submit what is left', async ({
  session,
}) => {
  const agent: Agent = {
    card: logMyTimeCard({
      line: `${lineText}${unsureText}`,
      choices: unsureChoices,
      time_log: {
        since: '2026-12-08T00:00:00+01:00',
        until: '2026-12-08T10:00:00+01:00',
        outcome: 'unknown',
        unsure: true,
        pending,
      },
    }),
    nothing: false,
    lines: [],
  };
  await withStandIn(session, answer(agent), async (page, app) => {
    await openPage(app, page, 'Suggestions', 'Suggestions');
    const row = page.locator(`li[data-suggestion="${cardId}"]`);
    await expect(row.getByRole('button', { name: 'Submit it', exact: true })).toBeEnabled();
    await expect(row.getByRole('button', { name: checkedLabel, exact: true })).toBeEnabled();
    await expect(row.getByRole('button', { name: 'Dismiss', exact: true })).toBeEnabled();
    // The option says what it does under its button, on the row, where it is pressed.
    const option = row.locator('[data-option="log_checked"]');
    await expect(option.locator('[data-option-does]')).toHaveText(checkedText);
    await expect(row.locator('[data-option-does]')).toHaveCount(1);
    const button = option.getByRole('button', { name: checkedLabel, exact: true });
    const does = option.locator('[data-option-does]');
    const [buttonBox, doesBox] = [await button.boundingBox(), await does.boundingBox()];
    expect(doesBox?.y ?? 0).toBeGreaterThan((buttonBox?.y ?? 0) + (buttonBox?.height ?? 0) - 1);
    await screenshotBothThemes(page, 'log-my-time-unsure');

    await row.locator('[data-suggestion-open]').click();
    const detail = page.locator(`article[data-suggestion="${cardId}"]`);
    await expect(detail.getByText(/may be in your tracker already/)).toHaveCount(1);
    await expect(detail.getByText(/Look in your tracker first/)).toBeVisible();
    await expect(detail.getByText(checkedText)).toHaveCount(1);
    // The card lists what each press adds: the tickets, the days and the minutes.
    const lines = detail.locator('[data-planned-lines="new"] [data-planned-line]');
    await expect(lines).toHaveText([
      'ATL-14, 2026-12-08: 1 h 35 min',
      'ATL-9, 2026-12-08: 40 min',
      'ATL-9, 2026-12-07: 2 h',
    ]);
    await screenshotBothThemes(page, 'log-my-time-unsure-detail');

    // The second option is pressed on purpose: it runs the same run, under its own name.
    await detail.getByRole('button', { name: checkedLabel, exact: true }).click();
    await expect
      .poll(() => agent.lines.filter((line) => line.startsWith('suggestion-run ')))
      .toEqual([`suggestion-run ${JSON.stringify({ id: cardId, option: 'log_checked' })}`]);
  });
});

test('a card that is not unsure lists its lines too, and says nothing of a second option', async ({
  session,
}) => {
  const agent: Agent = {
    card: logMyTimeCard({
      time_log: {
        since: '2026-12-08T00:00:00+01:00',
        until: '2026-12-08T10:00:00+01:00',
        pending: pending.slice(0, 1),
      },
    }),
    nothing: false,
    lines: [],
  };
  await withStandIn(session, answer(agent), async (page, app) => {
    await openPage(app, page, 'Suggestions', 'Suggestions');
    const row = page.locator(`li[data-suggestion="${cardId}"]`);
    await expect(row.locator('[data-option-does]')).toHaveCount(0);
    await row.locator('[data-suggestion-open]').click();
    const detail = page.locator(`article[data-suggestion="${cardId}"]`);
    await expect(detail.locator('[data-planned-line]')).toHaveText([
      'ATL-14, 2026-12-08: 1 h 35 min',
    ]);
    await expect(detail.getByRole('button', { name: checkedLabel })).toHaveCount(0);
  });
});

test('the button for a period that may be in the tracker says so and points to the option, not to nothing submitted', async ({
  session,
}) => {
  const unsureCard = (fields: Fields = {}, log: Fields = {}): Fields =>
    logMyTimeCard({
      line: `${lineText}${unsureText}`,
      choices: unsureChoices,
      ...fields,
      time_log: {
        since: '2026-12-08T00:00:00+01:00',
        until: '2026-12-08T10:00:00+01:00',
        unsure: true,
        pending,
        ...log,
      },
    });
  const doneUnsure = (outcome: string): Fields =>
    unsureCard(
      {
        run: { option: 'log_time', status: 'done', message: 'I could not see my own work items.' },
      },
      { outcome },
    );
  const agent: Agent = { card: unsureCard({}), nothing: false, lines: [] };
  await withTracker(session, agent, async (page) => {
    // Ready: a press runs Submit it, which adds only what it sees is missing, and that is said.
    await expect(page.locator('[data-log-since][data-log-unsure]')).toContainText(
      'May be in your tracker',
    );
    await expect(page.locator('[data-log-since]')).toContainText(`press "${checkedLabel}"`);
    await screenshotBothThemes(page, 'log-my-time-unsure-ready');

    // The run added nothing: the button does not end with "nothing submitted" but with the way on.
    agent.card = doneUnsure('nothing');
    const done = page.locator('[data-log-done]');
    await soon(page, async (quick) => {
      await expect(done).toHaveAttribute('data-log-unsure', '', quick);
    });
    await expect(done).toContainText('Done, check your tracker');
    await expect(done).toContainText(`press "${checkedLabel}" in Suggestions`);
    await expect(done).not.toContainText('nothing submitted');
    await screenshotBothThemes(page, 'log-my-time-unsure-done');

    // The same for a run that said it submitted some.
    agent.card = doneUnsure('partly');
    await soon(page, async (quick) => {
      await expect(done).toContainText('Done, check your tracker', quick);
    });
    await expect(done).not.toContainText('partly submitted');

    // A run that was cut off after it began shows its reason, and the way on.
    agent.card = unsureCard(
      { run: { option: 'log_time', status: 'failed', message: 'Stopped' } },
      { outcome: 'unknown' },
    );
    const problem = page.locator('[data-log-problem]');
    await soon(page, async (quick) => {
      await expect(problem).toContainText('Stopped', quick);
    });
    await expect(problem).toHaveAttribute('data-log-unsure', '');
    await expect(problem).toContainText(`press "${checkedLabel}"`);

    // A period that is sure again says what it says: nothing submitted.
    agent.card = doneCard('nothing');
    await soon(page, async (quick) => {
      await expect(page.locator('[data-log-done]')).toContainText('Done, nothing submitted', quick);
    });
    await expect(page.locator('[data-log-unsure]')).toHaveCount(0);
  });
});
