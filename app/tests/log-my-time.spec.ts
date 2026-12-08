import type { ElectronApplication, Page } from '@playwright/test';
import { USER_NAME_CHANNEL } from '../src/agent-status';
import { closeChat, expect, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { gridPlaces, settingsReply, widget } from './dashboard-shared';
import { screenshotBothThemes } from './screenshots';

type Fields = Record<string, unknown>;

const cardId = '00000000000000b1';
const sinceText = '8 Dec 00:00';
const whatText = `Log your time since ${sinceText}`;
const lineText = 'Puts the time you tracked on tickets in your own tracker, with your Claude Code.';

/** The suggestion Log my time, as the agent keeps it: no quote, no session, a frozen date. */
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
      { id: 'log_time', label: 'Log it', does: lineText },
      { id: 'dismiss', label: 'Dismiss', does: 'Forget this suggestion.' },
    ],
    state: 'open',
    time_log: { since: '2026-12-08T00:00:00' },
    ...fields,
  };
}

/** What the stand-in agent holds: the suggestion, if any, and every line it was asked. */
interface Agent {
  card: Fields | null;
  /** True while the person has no time on tickets to log: the agent says so and makes no card. */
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
        return JSON.stringify({ error: `Nothing to log since ${sinceText}` });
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
    await openPage(app, page, 'My tracker', 'My tracker');
    await check(page);
  });
}

const button = (page: Page) => page.getByRole('button', { name: /Log my time|Logging/ });
const state = (page: Page) => page.locator('[data-log-state]');

test('the Time tracker presses Log my time: it says when there is nothing to log, then makes the suggestion and runs it', async ({
  session,
}) => {
  const agent: Agent = { card: null, nothing: true, lines: [] };
  await withTracker(session, agent, async (page) => {
    await expect(button(page)).toBeEnabled();
    await expect(state(page)).toHaveAttribute('data-log-state', 'idle');
    await screenshotBothThemes(page, 'log-my-time-ready');

    // No time on tickets to log: the line says since when, and nothing runs.
    await button(page).click();
    await expect(page.locator('[data-log-note]')).toHaveText(`Nothing to log since ${sinceText}`);
    expect(agent.lines).toEqual(['suggestion-time-card']);
    await expect(button(page)).toBeEnabled();
    await screenshotBothThemes(page, 'log-my-time-nothing');

    // Time on tickets turns up: a press makes the suggestion on the spot and runs it.
    agent.nothing = false;
    await button(page).click();
    await expect(state(page)).toHaveAttribute('data-log-state', 'running');
    await expect(button(page)).toBeDisabled();
    await expect(button(page)).toHaveText('Logging…');
    await expect(page.locator('[data-log-note]')).toHaveCount(0);
    expect(agent.lines).toEqual([
      'suggestion-time-card',
      'suggestion-time-card',
      `suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`,
    ]);
    await screenshotBothThemes(page, 'log-my-time-running');

    // The run ends: the button shows what the card does, with the first line of what was done.
    agent.card = logMyTimeCard({
      run: {
        option: 'log_time',
        status: 'done',
        message:
          '**Logged** 1 h 35 min on ATL-14 and 40 min on ATL-9 for 8 Dec.\n\nLeft out: 25 min with no ticket.',
      },
    });
    await expect(state(page)).toHaveAttribute('data-log-state', 'done', { timeout: 15_000 });
    await expect(page.locator('[data-log-done]')).toContainText(
      'Logged 1 h 35 min on ATL-14 and 40 min on ATL-9 for 8 Dec.',
    );
    await expect(button(page)).toBeEnabled();
    await screenshotBothThemes(page, 'log-my-time-done');
  });
});

test('the button runs the open suggestion and does not make a second one', async ({ session }) => {
  const agent: Agent = { card: logMyTimeCard(), nothing: false, lines: [] };
  await withTracker(session, agent, async (page) => {
    await expect(page.locator('[data-log-since]')).toHaveText(`Since ${sinceText}`);
    await button(page).click();
    await expect(state(page)).toHaveAttribute('data-log-state', 'running');
    expect(agent.lines.filter((line) => line.startsWith('suggestion-run '))).toEqual([
      `suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`,
    ]);
    // No second suggestion is asked for the run, and the button waits for the run to end.
    await expect(button(page)).toBeDisabled();
  });
});

test('the suggestion stands in New like any other, with no quote, and Log it runs it', async ({
  session,
}) => {
  const agent: Agent = { card: logMyTimeCard(), nothing: false, lines: [] };
  await withStandIn(session, answer(agent), async (page, app) => {
    await openPage(app, page, 'Suggestions', 'Suggestions');
    await expect(page.locator('[data-tab]')).toHaveText(['New1', 'In progress0', 'Done0']);
    const row = page.locator(`li[data-suggestion="${cardId}"]`);
    await expect(row).toContainText(whatText);
    await expect(row).toContainText('Made from the Time tracker');
    await expect(row.locator('blockquote')).toHaveCount(0);
    await expect(row.getByRole('button', { name: 'Log it', exact: true })).toBeEnabled();
    await expect(row.getByRole('button', { name: 'Dismiss', exact: true })).toBeEnabled();
    await screenshotBothThemes(page, 'log-my-time-suggestion');

    await row.locator('[data-suggestion-open]').click();
    const detail = page.locator(`article[data-suggestion="${cardId}"]`);
    await expect(detail.getByRole('heading', { name: whatText })).toBeVisible();
    await expect(detail).toContainText('From your Time tracker');
    await expect(detail).toContainText('Made from the Time tracker');
    await expect(detail.locator('blockquote')).toHaveCount(0);
    await screenshotBothThemes(page, 'log-my-time-suggestion-detail');

    await detail.getByRole('button', { name: 'Log it', exact: true }).click();
    await expect
      .poll(() => agent.lines.filter((line) => line.startsWith('suggestion-run ')))
      .toEqual([`suggestion-run ${JSON.stringify({ id: cardId, option: 'log_time' })}`]);
  });
});
