import type { ElectronApplication, Page } from '@playwright/test';
import { closeChat, expect, gate, recordOpenedLinks, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { gridPlaces, now, settingsReply, widget } from './dashboard-shared';
import type { StandInWidget } from './dashboard-shared';
import { screenshotBothThemes, screenshotWindowBothThemes } from './screenshots';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';

interface Task {
  readonly name: string;
  readonly product?: string;
  readonly project: string;
  readonly activity: string;
  readonly ticket: string;
  /** Where the ticket opens in its tracker; none for a task whose tracker has no address. */
  readonly ticketUrl?: string;
  readonly epic?: string;
  readonly story?: string;
  readonly minutes: number;
  readonly sessions?: number;
  readonly unclear?: boolean;
}

/** A sample week: 22 hours in nine tasks. */
const weekTasks: readonly Task[] = [
  {
    name: 'Fix iOS login bug',
    product: 'Atlas',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    ticketUrl: 'https://tracker.example/issue/MOB-214',
    minutes: 370,
  },
  {
    name: 'Draft Q1 roadmap',
    product: 'Q1 Planning',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-31',
    minutes: 270,
  },
  {
    name: 'Write onboarding spec',
    project: 'Mobile app',
    activity: 'Documentation',
    ticket: 'MOB-220',
    minutes: 200,
  },
  {
    name: 'Demo for Tuesday review',
    project: 'Website',
    activity: 'Meetings',
    ticket: 'WEB-118',
    minutes: 165,
  },
  {
    name: 'Interview two designers',
    project: 'Team',
    activity: 'Hiring',
    ticket: '',
    minutes: 120,
  },
  {
    name: 'Send Q1 budget to finance',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-29',
    minutes: 75,
  },
  {
    name: 'Pricing page copy review',
    project: 'Website',
    activity: 'Documentation',
    ticket: '',
    minutes: 50,
  },
  { name: '1:1 with Mark', project: 'Team', activity: 'Meetings', ticket: '', minutes: 45 },
  {
    name: 'Reply to Anna on launch date',
    project: 'Website',
    activity: 'Communication',
    ticket: 'WEB-121',
    minutes: 25,
  },
];

/** The same work on the one day. */
const dayTasks: readonly Task[] = [
  {
    name: 'Fix iOS login bug',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    minutes: 125,
  },
  {
    name: 'Send Q1 budget to finance',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-29',
    minutes: 75,
  },
  {
    name: 'Outline Q1 roadmap',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-31',
    minutes: 55,
  },
  { name: 'Prep designer interview', project: 'Team', activity: 'Hiring', ticket: '', minutes: 30 },
  {
    name: 'Reply to Anna on launch date',
    project: 'Website',
    activity: 'Communication',
    ticket: 'WEB-121',
    minutes: 25,
  },
];

interface Request {
  readonly days: readonly { readonly label: string }[];
  readonly widget?: string;
}

interface Agent {
  /** The tasks of the week instead of the sample ones, as the setup matched them to the list. */
  matched?: readonly Task[];
  collecting: boolean;
  empty: boolean;
  document: ReturnType<typeof gridPlaces>;
  hold: Promise<void> | null;
  readonly requests: Request[];
  /** What the window asked for the sessions of a task. */
  readonly sessionRequests: { group?: string; widget?: string; group_by?: string }[];
  /** The sessions a list of a task or a ticket shows. */
  sessions?: readonly SessionLine[];
  /** What a chat answered with: a conversation of one question, so a link of the answer can be clicked. */
  chat?: string;
  /**
   * What the agent answers to `recommendations`, one reply for each question and the last one for
   * every question after; an agent with none does not know the command.
   */
  recommendations?: readonly string[];
  /** The days the window asked the recommendations for, a question each. */
  readonly recommendationDays: (readonly { readonly label: string }[])[];
}

/** A session of the list behind a row, as the agent sends it. */
interface SessionLine {
  readonly ticket: string;
  readonly ticketUrl: string;
}

/** The Time tracker's document: what the agent writes by default. */
const trackerWidgets: readonly StandInWidget[] = [
  widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
  widget('tasks', 'task_list', [0, 6, 12, 11]),
];

function newAgent(overrides: Partial<Agent> = {}): Agent {
  return {
    collecting: true,
    empty: false,
    document: gridPlaces(trackerWidgets),
    hold: null,
    requests: [],
    sessionRequests: [],
    recommendationDays: [],
    ...overrides,
  };
}

/** The agent's key of a task: name, product, activity, ticket and project, joined. */
function taskKey(task: Task): string {
  return [
    task.name,
    task.product ?? 'No product',
    task.activity,
    task.ticket || 'No ticket',
    task.project,
    task.unclear ? '1' : '',
  ].join('\u001f');
}

/** The common list the app ships, as the agent sends it with the tasks. */
const commonList = (
  JSON.parse(
    readFileSync(path.resolve(__dirname, '../../agent/src/activity/common.json'), 'utf8'),
  ) as {
    groups: {
      name: string;
      frequency: string;
      activities: { name: string }[];
    }[];
  }
).groups.flatMap((group) =>
  group.activities.map(({ name }) => ({
    name,
    group: group.name,
    frequency: group.frequency,
  })),
);

function numbersReply(agent: Agent, request: Request): string {
  const tasks =
    agent.matched ?? (agent.empty ? [] : request.days.length === 1 ? dayTasks : weekTasks);
  const total = tasks.reduce((sum, task) => sum + task.minutes, 0);
  return JSON.stringify({
    total_minutes: total,
    session_count: tasks.length,
    hidden_project_count: 0,
    groups: tasks.map((task) => ({
      key: taskKey(task),
      minutes: task.minutes,
      share: task.minutes / total,
      session_count: task.sessions ?? 1,
      task: {
        name: task.name,
        product: task.product ?? '',
        project: task.project,
        activity: task.activity,
        ticket: task.ticket,
        ticket_url: task.ticketUrl ?? '',
        epic: task.epic ?? '',
        story: task.story ?? '',
        unclear: task.unclear === true,
      },
    })),
    activities: tasks.length === 0 ? [] : commonList,
    days: request.days.map((day, index) => ({
      label: day.label,
      minutes: index === 0 ? total : 0,
    })),
  });
}

async function withAgent(
  session: Session,
  agent: Agent,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
  /** The window opens on the chat, not on the tracker, when this is `false`. */
  { onTracker = true }: { readonly onTracker?: boolean } = {},
): Promise<void> {
  await withStandIn(
    session,
    async (line) => {
      if (line.startsWith('dashboard-numbers ')) {
        const request = JSON.parse(line.slice('dashboard-numbers '.length)) as Request;
        agent.requests.push(request);
        await (agent.hold ?? Promise.resolve());
        return numbersReply(agent, request);
      }
      if (line.startsWith('dashboard-sessions ')) {
        agent.sessionRequests.push(
          JSON.parse(line.slice('dashboard-sessions '.length)) as {
            group?: string;
            widget?: string;
            group_by?: string;
          },
        );
        const sessions = (agent.sessions ?? []).map((one) => ({
          start: '2026-11-18T09:00:00Z',
          end: '2026-11-18T10:00:00Z',
          minutes: 60,
          tool: 'claude_code',
          project: 'Mobile app',
          ticket: one.ticket,
          ticket_url: one.ticketUrl,
          session: 'a1b2c3d4',
        }));
        return JSON.stringify({ total: sessions.length || 3, next_offset: null, sessions });
      }
      if (agent.chat !== undefined && line === 'chat-list') {
        return JSON.stringify({
          conversations: [
            { conversation: 'c-1', title: 'Where is my tracker', time: '2026-11-18T10:00:00Z' },
          ],
        });
      }
      if (agent.chat !== undefined && line.startsWith('chat-get ')) {
        return [
          JSON.stringify({ kind: 'turn', role: 'user', text: 'Where is my tracker' }),
          JSON.stringify({ kind: 'turn', role: 'assistant', text: agent.chat }),
        ].join('\n');
      }
      if (line.startsWith('recommendations ')) {
        const request = JSON.parse(line.slice('recommendations '.length)) as Pick<Request, 'days'>;
        agent.recommendationDays.push(request.days);
        const replies = agent.recommendations;
        return replies === undefined
          ? JSON.stringify({ error: 'unknown command' })
          : (replies[Math.min(agent.recommendationDays.length, replies.length) - 1] ?? '');
      }
      if (line === 'dashboard-get') {
        return JSON.stringify({ document: agent.document });
      }
      if (line === 'settings-get') {
        return settingsReply(agent.collecting);
      }
      return JSON.stringify({
        status: 'running',
        version: '0.1.0',
        pid: 42,
        model: 'example-model',
      });
    },
    async (page, app) => {
      await page.clock.install({ time: now });
      await page.reload();
      if (onTracker) {
        await page.getByRole('button', { name: 'My tracker', exact: true }).click();
      }
      await check(page, app);
    },
  );
}

test('the Time tracker shows the week: time spent by projects and the tasks', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(page.getByRole('heading', { name: 'My tracker', level: 1 })).toBeVisible();
    await expect(page.locator('#dashboard-period')).toHaveText('This week · Nov 16 – Nov 22');
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    const rows = page.locator('#spent-time-spent li');
    await expect(rows).toHaveCount(4);
    await expect(rows.first()).toContainText('Mobile app');
    await expect(rows.first()).toContainText('2 tasks');
    await expect(rows.first()).toContainText('9 h 30 min · 43%');
    await expect(rows.nth(2)).toContainText('4 h · 18%');
    // The head carries the name, the period and the switch: no update time, no report button.
    await expect(page.getByText(/^Updated /)).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Report for the lead' })).toHaveCount(0);

    // The same time, added up by activity types and by tickets: each way adds up to the total.
    for (const [by, count] of [
      ['activity', 6],
      ['ticket', 7],
    ] as const) {
      await page.locator(`#spent-by-${by}`).click();
      await expect(rows).toHaveCount(count);
    }
    await expect(rows.last()).toContainText('No ticket');
    await expect(rows.first()).toContainText('MOB-214');
    await page.locator('#spent-by-project').click();

    // The tasks, longest first, with their project, activity and ticket.
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks).toHaveCount(9);
    // The whole line of a task: with a product it leads the meta line, with none or the project's own name nothing does.
    await expect(tasks.first()).toHaveText(
      /^Fix iOS login bug\s*Atlas · Mobile app · Development · MOB-214\s*6 h 10 min$/,
    );
    await expect(tasks.nth(1)).toHaveText(
      /^Draft Q1 roadmap\s*Q1 planning · Planning · PLAN-31\s*4 h 30 min$/,
    );
    await expect(tasks.nth(4)).toHaveText(
      /^Interview two designers\s*Team · Hiring · No ticket\s*2 h$/,
    );

    await screenshotBothThemes(page, 'time-tracker-week');
    await tasks.nth(1).scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-task-lines');
    // The window asks for each block by its id, with the seven days of the week.
    expect(agent.requests.some((r) => r.widget === 'time-spent' && r.days.length === 7)).toBe(true);
  });
});

test('the Day switch counts one day and the arrows step by a day', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    // The switch is one group of tabs, the open view selected.
    const tabs = page.getByRole('tablist', { name: 'Day or week' });
    await expect(tabs.getByRole('tab')).toHaveText(['Day', 'Week']);
    await expect(tabs.getByRole('tab', { name: 'Week' })).toHaveAttribute('aria-selected', 'true');
    await page.locator('#tracker-view-day').click();
    await expect(tabs.getByRole('tab', { name: 'Day' })).toHaveAttribute('aria-selected', 'true');
    await expect(tabs.getByRole('tab', { name: 'Week' })).toHaveAttribute('aria-selected', 'false');
    await expect(page.locator('#dashboard-period')).toHaveText('Today · Wed, Nov 18');
    await expect(page.locator('#value-time-spent')).toHaveText('5 h 10 min');
    await expect(page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' })).toHaveCount(5);
    // There is no tracked time in the future.
    await expect(page.locator('#tracker-next')).toBeDisabled();
    await page.locator('#tracker-previous').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Yesterday · Tue, Nov 17');
    await expect(page.locator('#tracker-next')).toBeEnabled();
    await page.locator('#tracker-next').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Today · Wed, Nov 18');
    await screenshotBothThemes(page, 'time-tracker-day');
    await page.locator('#tracker-view-week').click();
    await page.locator('#tracker-previous').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Last week · Nov 9 – Nov 15');
  });
});

test('the task list is filtered by project and by activity', async ({ session }) => {
  await withAgent(session, newAgent(), async (page) => {
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks).toHaveCount(9);
    await page.getByLabel('Project', { exact: true }).selectOption('Website');
    await expect(tasks).toHaveCount(3);
    await page.getByLabel('Activity', { exact: true }).selectOption('Documentation');
    await expect(tasks).toHaveCount(1);
    await expect(tasks.first()).toContainText('Pricing page copy review');
    await page.getByLabel('Project', { exact: true }).selectOption('Team');
    await expect(page.getByText('No tasks match the filters.')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-no-match');
  });
});

/** Takes the file a page offers for download in the page, so no dialog of the system opens. */
async function stubDownload(page: Page): Promise<void> {
  await page.evaluate(() => {
    const made = URL.createObjectURL.bind(URL);
    Reflect.set(window, 'exported', []);
    URL.createObjectURL = (blob: Blob | MediaSource): string => {
      (Reflect.get(window, 'exported') as unknown[]).push(blob);
      return made(blob);
    };
    HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement): void {
      Reflect.set(window, 'exportedName', this.download);
    };
  });
}

test('Export CSV gives a row for each task and the totals by project and by activity type', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    await stubDownload(page);
    // The button stands in the Tasks toolbar, with the download icon, not in the page head.
    const exportButton = page.locator('#widget-tasks #tracker-export');
    await expect(exportButton).toHaveText('Export CSV');
    await expect(exportButton.locator('svg')).toHaveCount(1);
    await exportButton.click();
    const { bytes, text } = await page.evaluate(async () => {
      const blobs = Reflect.get(window, 'exported') as Blob[];
      const blob = blobs[0];
      return {
        bytes: blob === undefined ? [] : [...new Uint8Array(await blob.slice(0, 3).arrayBuffer())],
        text: (await blob?.text()) ?? '',
      };
    });
    // The byte-order mark makes Excel read the file as UTF-8 (`text()` itself drops it).
    expect(bytes).toEqual([0xef, 0xbb, 0xbf]);
    const lines = text.split('\r\n');
    expect(lines[0]).toBe('Period,Project,Activity type,Task,Ticket,Hours');
    expect(lines[1]).toBe(
      '2026-11-16 to 2026-11-22,Mobile app,Development,Fix iOS login bug,MOB-214,6.17',
    );
    expect(lines).toContain('Total,,,,,22.00');
    expect(lines).toContain('By project,,,,,Hours,Share');
    expect(lines).toContain('Mobile app,,,,,9.50,43%');
    expect(lines).toContain('By activity type,,,,,Hours,Share');
    expect(lines.slice(1, 10)).toHaveLength(9);
    expect(await page.evaluate(() => Reflect.get(window, 'exportedName'))).toBe(
      'time-tracker-week-2026-11-16.csv',
    );
  });
});

test('the name of a task in the task list opens the sessions of its task', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await page.getByRole('button', { name: 'Open the sessions of Fix iOS login bug' }).click();
    await expect(page.getByRole('dialog')).toContainText('Fix iOS login bug');
    await expect(page.getByRole('dialog')).not.toContainText('\u001f');
    await expect(page.locator('#drill-count')).toHaveText('0 of 3 sessions');
    // The window asked for the sessions of that task, by the agent's own key, of the list's block.
    const [asked] = agent.sessionRequests;
    expect(asked).toMatchObject({
      group: taskKey(weekTasks[0] as Task),
      widget: 'tasks',
    });
  });
});

const panel = (page: Page) => page.locator('#link-panel');

/** A made-up tracker on this machine: each address answers with the page of the ticket it names. */
async function startTicketSite(): Promise<{
  readonly url: string;
  readonly close: () => Promise<void>;
}> {
  const server = createServer((request, response) => {
    const ticket = (request.url ?? '').split('/').pop() ?? '';
    response.writeHead(200, { 'content-type': 'text/html' });
    response.end(
      `<!doctype html><meta charset="utf-8"><title>${ticket}</title>
       <body style="font-family:system-ui;margin:0;background:#f6f7f9;color:#1c2330">
       <header style="background:#2b4a8b;color:#fff;padding:14px 24px;font-weight:600">Example tracker</header>
       <main style="padding:24px 32px"><h1 style="margin:0 0 8px">${ticket}</h1>
       <p style="color:#566">Open · Priority: High · Assignee: Demo user</p>
       <p>A made-up ticket the test opens.</p></main></body>`,
    );
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  return {
    url: `http://127.0.0.1:${port}`,
    close: () =>
      new Promise<void>((resolve) => {
        server.closeAllConnections();
        server.close(() => {
          resolve();
        });
      }),
  };
}

/** The week's tasks, with an address on `site` for the tickets MOB-214 and MOB-220. */
const tasksOnSite = (site: string): readonly Task[] =>
  weekTasks.map((task) =>
    task.ticket === 'MOB-214' || task.ticket === 'MOB-220'
      ? { ...task, ticketUrl: `${site}/issue/${task.ticket}` }
      : task,
  );

/** Where the main process has put the web pages it draws over the window, in the window's pixels. */
const drawnViews = (app: ElectronApplication) =>
  app.evaluate(({ BrowserWindow }) =>
    (BrowserWindow.getAllWindows()[0]?.contentView.children ?? [])
      .filter((child) => 'webContents' in child && child.getVisible())
      .map((child) => child.getBounds()),
  );

/** What a person reads on the tracker: the period, the view, the grouping and the first rows. */
async function trackerAsSeen(page: Page): Promise<unknown> {
  return {
    period: await page.locator('#dashboard-period').textContent(),
    day: await page.locator('#tracker-view-day').getAttribute('aria-selected'),
    tabs: await page
      .locator('[id^="spent-by-"]')
      .evaluateAll((tabs) => tabs.map((tab) => `${tab.id}:${tab.getAttribute('aria-pressed')}`)),
    rows: await page.locator('#spent-time-spent li').allTextContents(),
  };
}

test('a ticket opens in the app’s own browser beside the tracker, which keeps its tabs, day and view', async ({
  session,
}) => {
  const site = await startTicketSite();
  try {
    const agent = newAgent({ matched: tasksOnSite(site.url) });
    await withAgent(session, agent, async (page, app) => {
      const outside = await recordOpenedLinks(app);
      // The person is looking at one day, the time grouped by tickets.
      await page.locator('#tracker-view-day').click();
      await page.locator('#spent-by-ticket').click();
      await expect(page.locator('#spent-by-ticket')).toHaveAttribute('aria-pressed', 'true');
      await expect(page.locator('#dashboard-period')).toHaveText('Today · Wed, Nov 18');
      const seen = await trackerAsSeen(page);
      await expect(page.locator('#chat-dock')).toBeVisible();
      expect(await drawnViews(app)).toEqual([]);

      await page
        .locator('#spent-time-spent')
        .getByRole('button', { name: 'Open MOB-214 in its tracker' })
        .click();
      await expect(panel(page)).toBeVisible();
      await expect(page.locator('#link-panel-address')).toHaveText(`${site.url}/issue/MOB-214`);
      // The web page is a view of the window's own: the browser of the app, not the system's.
      await expect.poll(async () => (await drawnViews(app)).length).toBe(1);
      const [view] = await drawnViews(app);
      // Nothing of the tracker is under it: the cards and the controls end before the view.
      for (const selector of [
        '#widget-time-spent',
        '#widget-tasks',
        '#spent-by-ticket',
        '#tracker-view-week',
        '#dashboard-period',
      ]) {
        const box = await page.locator(selector).boundingBox();
        expect(box, selector).not.toBeNull();
        expect((box?.x ?? 0) + (box?.width ?? 0), selector).toBeLessThanOrEqual((view?.x ?? 0) + 1);
      }
      // The view is wide enough to read a ticket in.
      expect(view?.width).toBeGreaterThanOrEqual(300);
      // The same day, the same grouping, the same rows; the chat column gave its room.
      expect(await trackerAsSeen(page)).toEqual(seen);
      await expect(page.locator('#chat-dock')).toBeHidden();
      await screenshotWindowBothThemes(app, page, 'time-tracker-ticket-window');

      // The tabs still work with the window open.
      await page.locator('#spent-by-project').click();
      await expect(page.locator('#spent-by-project')).toHaveAttribute('aria-pressed', 'true');
      await page.locator('#spent-by-ticket').click();
      expect(await trackerAsSeen(page)).toEqual(seen);

      // The system browser and the sessions were not opened.
      expect(await outside()).toEqual([]);
      await expect(page.getByRole('dialog')).toHaveCount(0);
      expect(agent.sessionRequests).toEqual([]);

      // Closing the window gives the tracker back as it was, and the chat its column.
      await panel(page).getByRole('button', { name: 'Close' }).click();
      await expect(panel(page)).toHaveCount(0);
      await expect(page.locator('#chat-dock')).toBeVisible();
      expect(await drawnViews(app)).toEqual([]);
      expect(await trackerAsSeen(page)).toEqual(seen);
      await screenshotWindowBothThemes(app, page, 'time-tracker-ticket-closed');
    });
  } finally {
    await site.close();
  }
});

test('the ticket id of the task list is a control of its own: it opens beside the tracker, or, with no address, its sessions', async ({
  session,
}) => {
  const site = await startTicketSite();
  try {
    const agent = newAgent({ matched: tasksOnSite(site.url) });
    await withAgent(session, agent, async (page, app) => {
      const outside = await recordOpenedLinks(app);
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(1400, 900);
      });
      await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(1400);
      const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
      await tasks.first().scrollIntoViewIfNeeded();
      // The id is a button apart from the name of the task, not a part of it, and the name is
      // still the control of the task's sessions.
      await expect(tasks.first().getByRole('button')).toHaveText(['Fix iOS login bug', 'MOB-214']);
      expect(await tasks.first().locator('button button').count()).toBe(0);
      // A ticket with no address is a control too, and a task with no ticket has none.
      await expect(tasks.nth(1).getByRole('button')).toHaveText(['Draft Q1 roadmap', 'PLAN-31']);
      await expect(tasks.nth(4).getByRole('button')).toHaveText(['Interview two designers']);
      await expect(panel(page)).toHaveCount(0);
      // And it looks like one: the dotted line says so where the text around it has none, and it
      // has the name in a tooltip.
      const unlinked = tasks.nth(1).getByRole('button', { name: 'Open the sessions of PLAN-31' });
      expect(
        await unlinked.evaluate((element) => {
          const style = getComputedStyle(element);
          return {
            line: style.textDecorationLine,
            style: style.textDecorationStyle,
            cursor: style.cursor,
          };
        }),
      ).toEqual({ line: 'underline', style: 'dotted', cursor: 'pointer' });
      await expect(unlinked).toHaveAttribute('title', 'PLAN-31');

      // The keyboard reaches it: Tab leaves the name for the id, Enter opens the ticket.
      await tasks
        .first()
        .getByRole('button', { name: /Fix iOS login bug/ })
        .focus();
      await page.keyboard.press('Tab');
      await expect(page.getByRole('button', { name: 'Open MOB-214 in its tracker' })).toBeFocused();
      await page.keyboard.press('Enter');
      await expect(panel(page)).toBeVisible();
      await expect(page.locator('#link-panel-address')).toHaveText(`${site.url}/issue/MOB-214`);
      await expect.poll(async () => (await drawnViews(app)).length).toBe(1);
      await screenshotWindowBothThemes(app, page, 'time-tracker-task-ticket-window');
      // The tracker stays on the same week, with its list, and the other ticket is one click away.
      await expect(page.locator('#dashboard-period')).toHaveText('This week · Nov 16 – Nov 22');
      await expect(page.locator('#value-time-spent')).toHaveText('22 h');
      await page.getByRole('button', { name: 'Open MOB-220 in its tracker' }).click();
      await expect(page.locator('#link-panel-address')).toHaveText(`${site.url}/issue/MOB-220`);
      await expect(panel(page)).toHaveCount(1);
      expect(await outside()).toEqual([]);
      await expect(page.getByRole('dialog')).toHaveCount(0);
      expect(agent.sessionRequests).toEqual([]);

      // PLAN-31 has no address: its id opens the sessions of the ticket, as in the Time spent rows.
      await page.getByRole('button', { name: 'Open the sessions of PLAN-31' }).first().click();
      await expect(page.getByRole('dialog')).toContainText('PLAN-31');
      expect(agent.sessionRequests).toHaveLength(1);
      expect(agent.sessionRequests[0]).toMatchObject({ group: 'PLAN-31', group_by: 'ticket' });
      await page.keyboard.press('Escape');
      await expect(page.getByRole('dialog')).toHaveCount(0);

      // And the name of that task still opens the sessions of the task.
      await page.getByRole('button', { name: 'Open the sessions of Draft Q1 roadmap' }).click();
      await expect(page.getByRole('dialog')).toContainText('Draft Q1 roadmap');
      expect(agent.sessionRequests[1]).toMatchObject({ widget: 'tasks' });
      await page.keyboard.press('Escape');
      await panel(page).getByRole('button', { name: 'Close' }).click();
      await expect(panel(page)).toHaveCount(0);
      await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    });
  } finally {
    await site.close();
  }
});

test('a ticket in the Time spent rows opens in the browser window, and one with no address opens its sessions', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page, app) => {
    const outside = await recordOpenedLinks(app);
    await page.locator('#spent-by-ticket').click();
    const spent = page.locator('#spent-time-spent');
    await spent.getByRole('button', { name: 'Open MOB-214 in its tracker' }).click();
    await expect(panel(page)).toBeVisible();
    await expect(page.locator('#link-panel-address')).toHaveText(
      'https://tracker.example/issue/MOB-214',
    );
    expect(await outside()).toEqual([]);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(agent.sessionRequests).toEqual([]);
    // The rows are still there beside the window. PLAN-31, which has no address, opens its
    // sessions, grouped by ticket, and says so with a dotted line, as an id in the Tasks list does;
    // an id with an address has a solid one.
    const look = (element: HTMLElement) => {
      const style = getComputedStyle(element);
      return { line: style.textDecorationLine, style: style.textDecorationStyle };
    };
    const unlinked = spent.getByRole('button', { name: 'Open the sessions of PLAN-31' });
    expect(await unlinked.evaluate(look)).toEqual({ line: 'underline', style: 'dotted' });
    expect(
      await spent.getByRole('button', { name: 'Open MOB-214 in its tracker' }).evaluate(look),
    ).toEqual({ line: 'underline', style: 'solid' });
    await unlinked.click();
    await expect(page.getByRole('dialog')).toContainText('PLAN-31');
    expect(agent.sessionRequests[0]).toMatchObject({ group: 'PLAN-31', group_by: 'ticket' });
  });
});

test('a ticket in the sessions of a task opens in the browser window, not the system browser', async ({
  session,
}) => {
  const agent = newAgent({
    sessions: [{ ticket: 'MOB-214', ticketUrl: 'https://tracker.example/issue/MOB-214' }],
  });
  await withAgent(session, agent, async (page, app) => {
    const outside = await recordOpenedLinks(app);
    await page.getByRole('button', { name: 'Open the sessions of Fix iOS login bug' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'Open MOB-214 in its tracker' }).click();
    // The list gives way to the window; the tracker under it is as it was.
    await expect(dialog).toHaveCount(0);
    await expect(panel(page)).toBeVisible();
    await expect(page.locator('#link-panel-address')).toHaveText(
      'https://tracker.example/issue/MOB-214',
    );
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    expect(await outside()).toEqual([]);
  });
});

test('a ticket opened from the tracker in the panel beside the chat leaves the tracker under it', async ({
  session,
}) => {
  const site = await startTicketSite();
  try {
    const agent = newAgent({
      matched: tasksOnSite(site.url),
      chat: 'It is here: [tracker](construct://time-tracker)',
    });
    await withAgent(
      session,
      agent,
      async (page, app) => {
        // The app starts on the Browser page with the chat in a column; the panel is beside the chat as the page.
        await page.locator('#chat-new').click();
        await page.locator('#chat-conversations li').first().click();
        await page.locator('[data-role=assistant]').getByRole('link', { name: 'tracker' }).click();
        const held = page.locator('#link-panel-page');
        await expect(held).toBeVisible();
        await expect(page.locator('#link-panel-address')).toHaveText('construct://time-tracker');
        // The person is on one day, grouped by tickets.
        await page.locator('#tracker-view-day').click();
        await page.locator('#spent-by-ticket').click();
        const seen = await trackerAsSeen(page);
        await screenshotWindowBothThemes(app, page, 'time-tracker-panel');

        await held.getByRole('button', { name: 'Open MOB-214 in its tracker' }).first().click();
        await expect(page.locator('#link-panel-address')).toHaveText(`${site.url}/issue/MOB-214`);
        await expect.poll(async () => (await drawnViews(app)).length).toBe(1);
        // The tracker is out of sight, not gone, and Back leads to it.
        await expect(held).toBeHidden();
        await expect(held).toHaveCount(1);
        await expect(panel(page).getByRole('button', { name: 'Back' })).toBeEnabled();
        await screenshotWindowBothThemes(app, page, 'time-tracker-panel-ticket');

        // Back gives the tracker back as it was.
        await panel(page).getByRole('button', { name: 'Back' }).click();
        await expect(held).toBeVisible();
        await expect(page.locator('#link-panel-address')).toHaveText('construct://time-tracker');
        expect(await drawnViews(app)).toEqual([]);
        expect(await trackerAsSeen(page)).toEqual(seen);

        // So does Close, which ends the ticket and not the panel.
        await held.getByRole('button', { name: 'Open MOB-214 in its tracker' }).first().click();
        await expect(held).toBeHidden();
        await panel(page).getByRole('button', { name: 'Close' }).click();
        await expect(held).toBeVisible();
        await expect(page.locator('#link-panel-address')).toHaveText('construct://time-tracker');
        expect(await trackerAsSeen(page)).toEqual(seen);
        // A second Close ends the panel.
        await panel(page).getByRole('button', { name: 'Close' }).click();
        await expect(panel(page)).toHaveCount(0);
      },
      { onTracker: false },
    );
  } finally {
    await site.close();
  }
});

test('the grouping the block is written with keeps its tab when another one is chosen', async ({
  session,
}) => {
  const agent = newAgent({
    document: gridPlaces([
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'task' }),
      trackerWidgets[1] as StandInWidget,
    ]),
  });
  await withAgent(session, agent, async (page) => {
    const tabs = page.locator('[id^="spent-by-"]');
    const rows = page.locator('#spent-time-spent li');
    await expect(tabs).toHaveText(['Projects', 'Activity types', 'Tickets', 'Tasks']);
    await expect(page.locator('#spent-by-task')).toHaveAttribute('aria-pressed', 'true');
    await expect(rows).toHaveCount(9);
    // Projects, Tickets and back: the Tasks tab does not go.
    for (const [by, count] of [
      ['project', 4],
      ['ticket', 7],
      ['task', 9],
      ['activity', 6],
      ['task', 9],
    ] as const) {
      await page.locator(`#spent-by-${by}`).click();
      await expect(page.locator(`#spent-by-${by}`)).toHaveAttribute('aria-pressed', 'true');
      await expect(rows).toHaveCount(count);
      await expect(tabs).toHaveText(['Projects', 'Activity types', 'Tickets', 'Tasks']);
    }
  });
});

test('the page shows the time spent as bars that add up to the total, in the Week and the Day view', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    const bar = page.locator('#spent-bar-time-spent');
    /** The minutes each part of the bar stands for. */
    const parts = () =>
      bar
        .locator('span')
        .evaluateAll((spans) => spans.map((span) => Number((span as HTMLElement).style.flexGrow)));
    const sum = (minutes: readonly number[]) => minutes.reduce((total, one) => total + one, 0);

    // The week: 22 h by project, and by activity and by ticket, each way as long as the total.
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    await expect(bar).toHaveAttribute('aria-label', 'Time spent, 22 h in total, by projects');
    expect(await parts()).toEqual([570, 345, 240, 165]);
    for (const by of ['activity', 'ticket']) {
      await page.locator(`#spent-by-${by}`).click();
      await expect.poll(async () => sum(await parts())).toBe(1320);
    }
    await page.locator('#spent-by-project').click();
    // The parts fill the bar, in the proportion of their time.
    const widths = await bar
      .locator('span')
      .evaluateAll((spans) => spans.map((span) => span.getBoundingClientRect().width));
    const full = await bar.evaluate((element) => element.getBoundingClientRect().width);
    expect(Math.abs(sum(widths) - full)).toBeLessThan(8);
    expect(Math.abs((widths[0] as number) / sum(widths) - 570 / 1320)).toBeLessThan(0.01);
    await screenshotBothThemes(page, 'time-tracker-bars-week');

    // The day: 5 h 10 min, in the order of the rows under the bar.
    await page.locator('#tracker-view-day').click();
    await expect(page.locator('#value-time-spent')).toHaveText('5 h 10 min');
    await expect.poll(parts).toEqual([130, 125, 30, 25]);
    expect(sum(await parts())).toBe(310);
    await expect(page.locator('#spent-time-spent li')).toHaveCount(4);
    await screenshotBothThemes(page, 'time-tracker-bars-day');
  });
});

test('the page waits while the agent reads the history', async ({ session }) => {
  const release = gate();
  const agent = newAgent({ hold: release.promise });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#dashboard-reading')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-reading');
    release.release();
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
  });
});

test('a week with no time says there is nothing to show', async ({ session }) => {
  await withAgent(session, newAgent({ empty: true }), async (page) => {
    await expect(page.locator('#dashboard-empty')).toBeVisible();
    await expect(page.getByText('Nothing to show')).toBeVisible();
    // The export belongs to the Tasks toolbar, and an empty week has no Tasks card.
    await expect(page.locator('#tracker-export')).toHaveCount(0);
    await screenshotBothThemes(page, 'time-tracker-nothing');
  });
});

test('with collection off the page says so and points to Settings', async ({ session }) => {
  await withAgent(session, newAgent({ collecting: false, empty: true }), async (page) => {
    await expect(page.locator('#dashboard-off')).toBeVisible();
    await expect(page.getByText('Collection is off')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-off');
    await page.locator('#dashboard-open-settings').click();
    await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
  });
});

test('a block the chat adds or regroups shows without a reload', async ({ session }) => {
  const agent = newAgent({ document: gridPlaces([trackerWidgets[1] as StandInWidget]) });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#tasks-tasks')).toBeVisible();
    await expect(page.locator('#spent-time-spent')).toHaveCount(0);
    // The chat adds the time spent above the tasks.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'activity' }),
      widget('tasks', 'task_list', [0, 6, 12, 11]),
    ]);
    await expect(page.locator('#spent-time-spent')).toBeVisible();
    // It opens on the grouping the document names.
    await expect(page.locator('#spent-by-activity')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('#spent-time-spent li').first()).toContainText('Development');
    // It moves the tasks above the time spent.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 11, 12, 6], { group_by: 'activity' }),
      widget('tasks', 'task_list', [0, 0, 12, 11]),
    ]);
    // It regroups the time spent by tickets.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 11, 12, 6], { group_by: 'ticket' }),
      widget('tasks', 'task_list', [0, 0, 12, 11]),
    ]);
    await expect(page.locator('#spent-by-ticket')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('#spent-time-spent li').first()).toContainText('MOB-214');
    await expect
      .poll(async () => {
        const spent = await page.locator('#widget-time-spent').boundingBox();
        const list = await page.locator('#widget-tasks').boundingBox();
        return spent !== null && list !== null && spent.y > list.y;
      })
      .toBe(true);
  });
});

test('a document the person changed keeps drawing its old widgets', async ({ session }) => {
  const old = gridPlaces([
    widget('total', 'total', [0, 0, 12, 2]),
    widget('by-project', 'table', [0, 2, 12, 5], { group_by: 'project' }),
  ]);
  await withAgent(session, newAgent({ document: old }), async (page) => {
    // The page of a document with none of the Time tracker's blocks is the Dashboard it was.
    await expect(page.getByRole('heading', { name: 'Dashboard', level: 1 })).toBeVisible();
    await expect(page.locator('#tracker-export')).toHaveCount(0);
    await expect(page.locator('#widget-by-project h2')).toHaveText('Time by project');
    await expect(page.locator('#value-total')).toBeVisible();
  });
});

/** A week where the setup matched the work to the common list: a long session became two tasks. */
const matchedTasks: readonly Task[] = [
  {
    name: 'Competitors of the Learn app in Turkey',
    project: 'Learn',
    activity: 'Competitive landscape review',
    ticket: '',
    minutes: 150,
    sessions: 2,
  },
  {
    name: 'Parents who buy the Learn app',
    project: 'Learn',
    activity: 'Persona definition',
    ticket: '',
    minutes: 90,
  },
  {
    name: 'Size the reading market in Poland',
    project: 'Learn',
    activity: 'Market analysis',
    ticket: '',
    minutes: 120,
    unclear: true,
  },
  {
    name: 'Fix iOS login bug',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    minutes: 370,
  },
];

test('the Time tracker shows the common activities with time and occurrences', async ({
  session,
}) => {
  const agent = newAgent({ matched: matchedTasks });
  await withAgent(session, agent, async (page) => {
    const list = page.locator('section[aria-label="Activities"]');
    await expect(list).toBeVisible();
    // Only the activities with time are there, each in its group; the others are left out.
    await expect(list.locator('li')).toHaveCount(4);
    await expect(list.getByText('Identify the opportunity')).toBeVisible();
    await expect(list.getByText('Define target customers')).toBeVisible();
    await expect(list.getByText('Outside PM work')).toBeVisible();
    await expect(list.getByText('Target:')).toHaveCount(0);
    const review = list.locator('li', { hasText: 'Competitive landscape review' });
    await expect(review).toContainText('2 occurrences');
    await expect(review).toContainText('Competitors of the Learn app in Turkey');
    await expect(review).toContainText('2 h 30 min');
    await expect(review).not.toContainText('Needs review');
    await expect(list.locator('li', { hasText: 'Persona definition' })).toContainText(
      '1 occurrence',
    );
    // An unclear occurrence is marked for review.
    await expect(list.locator('li', { hasText: 'Market analysis' })).toContainText('Needs review');
    // The task information of the same work carries no such label.
    const unclear = page.locator('#tasks-tasks li', {
      hasText: 'Size the reading market in Poland',
    });
    await expect(unclear).toHaveCount(1);
    await expect(page.locator('#tasks-tasks')).not.toContainText('Needs review');
    // An activity with no work is left out, and so is a group with none.
    await expect(list.locator('li', { hasText: 'Trend identification' })).toHaveCount(0);
    await expect(list.getByText('Not recorded')).toHaveCount(0);
    await expect(list.locator('li', { hasText: 'Development' })).toContainText('Fix iOS login bug');
    await expect(page.locator('#tasks-tasks')).toContainText('Mobile app · Development');
    await list.scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-activities');
  });
});

test('with only unmatched work the activities say there is none with time', async ({ session }) => {
  const listed = new Set(commonList.map(({ name }) => name));
  const agent = newAgent({ matched: weekTasks.filter((task) => !listed.has(task.activity)) });
  await withAgent(session, agent, async (page) => {
    const list = page.locator('section[aria-label="Activities"]');
    await expect(list.locator('li')).toHaveCount(0);
    await expect(list.getByText('No activities with time in this period.')).toBeVisible();
    await list.scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-activities-none');
  });
});

// The agent moves an urgent request into an activity of its own (its tests cover that); this
// covers the drawing only: a task of an activity outside the common list shows in the rows by
// activity type and in the task list.
test('a task of an activity outside the common list shows by activity type and in the tasks', async ({
  session,
}) => {
  const urgent: Task = {
    name: 'Fix the checkout for the launch partner',
    project: 'Website',
    activity: 'Urgent request',
    ticket: 'WEB-130',
    minutes: 95,
  };
  const agent = newAgent({ matched: [urgent, ...weekTasks.slice(0, 4)] });
  await withAgent(session, agent, async (page) => {
    await page.locator('#spent-by-activity').click();
    const rows = page.locator('#spent-time-spent li');
    await expect(rows.filter({ hasText: 'Urgent request' })).toContainText('1 h 35 min · 9%');
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks.filter({ hasText: 'Website · Urgent request · WEB-130' })).toHaveCount(1);
    await screenshotBothThemes(page, 'time-tracker-urgent-request');
  });
});

// The agent counts the groupings (its tests cover the numbers); this covers the drawing: each
// way of adding up the week shows its rows, with the time of no epic, story, incoming task or
// meeting as one "Unassigned" row, and every way adds up to the one total.
test('the time is added up by task, incoming task, meeting, epic and story with the unassigned time', async ({
  session,
}) => {
  const grouped: readonly Task[] = [
    {
      name: 'Fix iOS login bug',
      project: 'Mobile app',
      activity: 'Development',
      ticket: 'MOB-214',
      epic: 'Mobile sign-in',
      story: 'Login on iOS',
      minutes: 370,
    },
    {
      name: 'Write onboarding spec',
      project: 'Mobile app',
      activity: 'Documentation',
      ticket: 'MOB-220',
      epic: 'Mobile sign-in',
      minutes: 200,
    },
    {
      name: 'Fix the checkout for the launch partner',
      project: 'Website',
      activity: 'Urgent request',
      ticket: 'WEB-130',
      minutes: 95,
    },
    {
      name: 'Demo for Tuesday review',
      project: 'Website',
      activity: 'Meetings',
      ticket: 'WEB-118',
      minutes: 165,
    },
    { name: '1:1 with Mark', project: 'Team', activity: 'Meetings', ticket: '', minutes: 45 },
    {
      name: 'Pricing page copy review',
      project: 'Website',
      activity: 'Documentation',
      ticket: '',
      minutes: 50,
    },
  ];
  const agent = newAgent({ matched: grouped });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('15 h 25 min');
    const rows = page.locator('#spent-time-spent li');
    const expected = {
      task: [6, 'Fix iOS login bug'],
      incoming: [2, 'Fix the checkout for the launch partner'],
      meeting: [3, 'Demo for Tuesday review'],
      epic: [2, 'Mobile sign-in'],
      story: [2, 'Login on iOS'],
    } as const;
    // The tabs are the design's three; another grouping shows while the block is grouped by it.
    await expect(page.locator('[id^="spent-by-"]')).toHaveCount(3);
    for (const [by, [count, first]] of Object.entries(expected)) {
      agent.document = gridPlaces([
        widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: by }),
        trackerWidgets[1] as StandInWidget,
      ]);
      await expect(page.locator(`#spent-by-${by}`)).toHaveAttribute('aria-pressed', 'true');
      await expect(rows).toHaveCount(count);
      await expect(rows.first()).toContainText(first);
      if (by !== 'task') {
        await expect(rows.last()).toContainText('Unassigned');
      }
      await screenshotBothThemes(page, `time-tracker-by-${by}`);
    }
    // The unassigned time of a grouping is what the rows before it leave of the total.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'epic' }),
      trackerWidgets[1] as StandInWidget,
    ]);
    await expect(page.locator('#spent-by-epic')).toHaveAttribute('aria-pressed', 'true');
    await expect(rows.first()).toContainText('9 h 30 min · 62%');
    await expect(rows.last()).toContainText('5 h 55 min · 38%');
  });
});

/** Work whose names differ a lot in length: the legend and the rows must hold whatever they say. */
const longNames: readonly Task[] = [
  {
    name: 'Fix iOS login bug',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    ticketUrl: 'https://tracker.example/issue/MOB-214',
    minutes: 370,
  },
  {
    name: 'Agree the rollout plan with every team that depends on the new login before the launch week starts',
    project:
      'Cross-team launch programme for the mobile and web clients of the second half of the year',
    activity: 'Cross-team coordination and stakeholder alignment workshops',
    ticket: 'PLAN-31',
    minutes: 300,
  },
  {
    name: 'Write onboarding spec',
    project: 'Mobile app',
    activity: 'Documentation',
    ticket: 'MOB-220',
    minutes: 200,
  },
  {
    name: 'Demo for Tuesday review',
    project: 'Website',
    activity: 'Meetings',
    ticket: 'WEB-118',
    minutes: 165,
  },
  {
    name: 'Interview two designers',
    project: 'Team',
    activity: 'Hiring and onboarding of the designers who join the platform team in spring',
    ticket: '',
    minutes: 120,
  },
  { name: '1:1 with Mark', project: 'Team', activity: 'Planning', ticket: '', minutes: 45 },
];

/** Where the parts of each legend entry of Time spent stand, in the window's pixels. */
interface EntryBoxes {
  readonly cell: Box;
  readonly dot: Box;
  /** The column the name and its note stand in. */
  readonly column: Box;
  readonly name: Box;
  readonly number: Box;
  /** The width of the text of the name, and of the number, as drawn. */
  readonly nameText: number;
  readonly numberText: number;
  /** The note under the name: its text, its tooltip, and whether it is cut. */
  readonly note: { readonly text: string; readonly title: string; readonly cut: boolean };
  /** The height of one line of the name. */
  readonly line: number;
  readonly lines: number;
}
interface Box {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

async function legendBoxes(page: Page): Promise<EntryBoxes[]> {
  return page.locator('#spent-time-spent li').evaluateAll((entries) =>
    entries.map((entry) => {
      const box = (element: Element | null): Box => {
        const found = element?.getBoundingClientRect();
        return {
          x: found?.x ?? Number.NaN,
          y: found?.y ?? Number.NaN,
          width: found?.width ?? Number.NaN,
          height: found?.height ?? Number.NaN,
        };
      };
      const name = entry.querySelector('button');
      const line = Number.parseFloat(name === null ? '' : getComputedStyle(name).lineHeight);
      const textWidth = (element: Element | null): number => {
        const range = document.createRange();
        if (element !== null) {
          range.selectNodeContents(element);
        }
        return range.getBoundingClientRect().width;
      };
      const note = entry.querySelector<HTMLElement>('span[title]');
      return {
        cell: box(entry),
        dot: box(entry.querySelector('[aria-hidden="true"]')),
        column: box(entry.children[1] ?? null),
        name: box(name),
        number: box(entry.lastElementChild),
        nameText: textWidth(name),
        numberText: textWidth(entry.lastElementChild),
        note: {
          text: note?.textContent ?? '',
          title: note?.title ?? '',
          cut: note === null ? false : note.scrollWidth > note.clientWidth,
        },
        line,
        lines: Math.round(box(name).height / line),
      };
    }),
  );
}

/** What a grid of legend entries must hold, at any width: the dot and the number at the first line, the same columns. */
function expectLegendGrid(entries: readonly EntryBoxes[]): void {
  expect(entries.length).toBeGreaterThan(3);
  for (const entry of entries) {
    // The dot stands level with the first line of the name, however many lines the name takes.
    const middle = entry.name.y + entry.line / 2;
    expect(Math.abs(entry.dot.y + entry.dot.height / 2 - middle), 'the dot').toBeLessThanOrEqual(2);
    // The number stands at the first line too, and the name never goes under it.
    expect(Math.abs(entry.number.y - entry.name.y), 'the number').toBeLessThanOrEqual(2);
    expect(entry.name.x + entry.name.width, 'the name').toBeLessThanOrEqual(entry.number.x + 1);
    // A long name wraps or is cut at two lines: it never takes the cell over.
    expect(entry.lines, 'the lines of the name').toBeLessThanOrEqual(2);
    // The number ends where the cell ends, and its column is as wide as the number: the name has
    // the rest of the cell, none of it held back for a number that is longer than this one.
    expect(
      Math.abs(entry.number.x + entry.number.width - (entry.cell.x + entry.cell.width)),
      'the number edge',
    ).toBeLessThanOrEqual(1);
    expect(entry.number.width - entry.numberText, 'the room of the number').toBeLessThanOrEqual(1);
    expect(entry.number.x - (entry.column.x + entry.column.width), 'the gap').toBeLessThanOrEqual(
      9,
    );
    // The name is as wide as its text, or as its column when it wraps: its click and its focus
    // ring are its own, not the whole column's.
    expect(entry.name.width, 'the width of the name').toBeLessThanOrEqual(
      Math.max(entry.nameText + 1, entry.lines > 1 ? entry.column.width : 0),
    );
    // A note that is cut says in full what it is.
    if (entry.note.cut) {
      expect(entry.note.title, 'the tooltip of a cut note').toBe(entry.note.text);
    }
  }
  // The cells of one column are as wide as each other and the same distance from its edges: the
  // name and the number begin at the same x in every cell, so the entries read as a table.
  const columns = new Map<number, EntryBoxes[]>();
  for (const entry of entries) {
    const key = Math.round(entry.cell.x);
    columns.set(key, [...(columns.get(key) ?? []), entry]);
  }
  for (const [, column] of columns) {
    for (const entry of column) {
      expect(entry.cell.width).toBeCloseTo(column[0]?.cell.width ?? 0, 0);
      expect(entry.name.x - entry.cell.x).toBeCloseTo(
        (column[0]?.name.x ?? 0) - (column[0]?.cell.x ?? 0),
        0,
      );
    }
  }
  // The cells of one row are as tall as each other.
  const rows = new Map<number, EntryBoxes[]>();
  for (const entry of entries) {
    const key = Math.round(entry.cell.y);
    rows.set(key, [...(rows.get(key) ?? []), entry]);
  }
  for (const [, row] of rows) {
    for (const entry of row) {
      expect(entry.cell.height).toBeCloseTo(row[0]?.cell.height ?? 0, 0);
    }
  }
}

test('the legend of Time spent keeps the dot, the name and the numbers on one grid, whatever a name is long', async ({
  session,
}) => {
  const agent = newAgent({ matched: longNames });
  await withAgent(session, agent, async (page, app) => {
    await expect(page.locator('#value-time-spent')).toHaveText('20 h');
    // The page has the room the window gives it, with the chat column shut, as a person reads it.
    await closeChat(page);
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(1400, 1000);
    });
    await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(1400);
    await page.locator('#spent-by-activity').click();
    await expect(page.locator('#spent-by-activity')).toHaveAttribute('aria-pressed', 'true');
    const entries = await legendBoxes(page);
    expectLegendGrid(entries);
    // The long names are in the legend, wrapped inside their cells.
    await expect(page.locator('#spent-time-spent li').nth(1)).toContainText(
      'Cross-team coordination and stakeholder alignment workshops',
    );
    expect(Math.max(...entries.map((entry) => entry.lines))).toBe(2);
    await screenshotWindowBothThemes(app, page, 'time-tracker-legend');

    await page.locator('#spent-by-project').click();
    expectLegendGrid(await legendBoxes(page));
    await page.locator('#spent-by-ticket').click();
    expectLegendGrid(await legendBoxes(page));

    // The half of a screen, the narrowest the window goes: one column of cells, the same rules.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(720, 1000);
    });
    await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(720);
    for (const by of ['activity', 'project', 'ticket'] as const) {
      await page.locator(`#spent-by-${by}`).click();
      expectLegendGrid(await legendBoxes(page));
    }
    // Nothing of the page runs past its edge.
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth),
    ).toBeLessThanOrEqual(0);
    await page.locator('#spent-by-activity').click();
    await screenshotWindowBothThemes(app, page, 'time-tracker-legend-narrow');
  });
});

test('the rows of the task list and the activities keep the same rhythm as the legend', async ({
  session,
}) => {
  const agent = newAgent({ matched: longNames });
  await withAgent(session, agent, async (page, app) => {
    await expect(page.locator('#value-time-spent')).toHaveText('20 h');
    await closeChat(page);
    const rows = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(rows).toHaveCount(6);
    const measure = async (selector: string) =>
      page.locator(selector).evaluateAll((items) =>
        items.map((item) => {
          const style = getComputedStyle(item);
          const last = item.lastElementChild?.getBoundingClientRect();
          const first = item.firstElementChild?.getBoundingClientRect();
          return {
            above: style.paddingTop,
            below: style.paddingBottom,
            nameLeft: first?.x ?? Number.NaN,
            timeRight: (last?.x ?? Number.NaN) + (last?.width ?? Number.NaN),
            timeTop: last?.y ?? Number.NaN,
            top: first?.y ?? Number.NaN,
          };
        }),
      );
    for (const width of [1400, 720]) {
      await app.evaluate(({ BrowserWindow }, size) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(size, 1000);
      }, width);
      await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(width);
      const tasks = await measure('#tasks-tasks li');
      const activities = await measure('section[aria-label="Activities"] li');
      expect(tasks.length).toBeGreaterThan(3);
      expect(activities.length).toBeGreaterThan(0);
      for (const row of [...tasks, ...activities]) {
        // The time stands at the first line of the row, flush to the same right edge.
        expect(Math.abs(row.timeTop - row.top), 'the time').toBeLessThanOrEqual(2);
        expect(row.timeRight).toBeCloseTo(tasks[0]?.timeRight ?? 0, 0);
        expect(row.nameLeft).toBeCloseTo(tasks[0]?.nameLeft ?? 0, 0);
        // Every row has the same space above and below it, and it is the legend's.
        expect(row.above).toBe(tasks[0]?.above);
        expect(row.below).toBe(tasks[0]?.below);
      }
      await screenshotWindowBothThemes(app, page, `time-tracker-tasks-${String(width)}`);
    }
  });
});

/** What the agent answers to `recommendations`: three cards, the first of them to build a skill. */
const recommendationCards = JSON.stringify({
  ok: true,
  state: 'done',
  recommendations: [
    {
      category: 'Automate',
      activity: 'Status reporting',
      title: 'Build a skill for the weekly status report',
      minutes_per_week: { low: 38, high: 56 },
      why: 'The report has the same parts each week. Tracked: Status reporting on 12 of the last 30 days, 45 min each on average. Assuming 50–75% of that time is saved: save 38–56 min/week, excluding setup.',
    },
    {
      category: 'Consolidate',
      activity: 'Meetings',
      title: 'Fewer, longer meeting slots',
      minutes_per_week: { low: 15, high: 30 },
      why: 'Fewer, longer occurrences cut the time to pick the work up again. Tracked: Meetings on 20 of the last 30 days. Assuming 15–30% of that time is saved: save 15–30 min/week, excluding setup.',
    },
    {
      category: 'Focus',
      activity: 'Requirements writing',
      title: 'A fixed slot for writing requirements',
      minutes_per_week: { low: 12, high: 12 },
      why: 'One fixed slot without interruptions cuts the time lost to switching. Tracked: Requirements writing on 8 of the last 30 days.',
    },
  ],
});

const recommendationsWorking = JSON.stringify({ ok: true, state: 'working', recommendations: [] });

test('My tracker shows up to three recommendations to save time, each with a Why?', async ({
  session,
}) => {
  const agent = newAgent({ recommendations: [recommendationsWorking, recommendationCards] });
  await withAgent(session, agent, async (page, app) => {
    // A window the size of a desk screen has the three cards side by side, and so the screenshots do.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setSize(1400, 1000);
    });
    const card = page.locator('#recommendations');
    await expect(card.getByRole('heading', { name: 'Insights & recommendations' })).toBeVisible();
    // The agent is asking the person's model: the card waits, then shows the cards.
    await expect(page.locator('#recommendations-working')).toBeVisible();
    const rows = card.locator('li');
    await expect(rows).toHaveCount(3);
    await expect(page.locator('#recommendations-working')).toHaveCount(0);
    await expect(rows.nth(0)).toContainText('Automate');
    await expect(rows.nth(0)).toContainText('Build a skill for the weekly status report');
    await expect(rows.nth(0)).toContainText('Estimated time saved');
    await expect(rows.nth(0)).toContainText('38–56');
    await expect(rows.nth(0)).toContainText('min / week');
    await expect(rows.nth(1)).toContainText('Consolidate');
    await expect(rows.nth(1)).toContainText('15–30');
    await expect(rows.nth(2)).toContainText('Focus');
    await expect(rows.nth(2)).toContainText('12');
    // The card stands between the time spent and the tasks, the three cards side by side.
    const top = async (selector: string): Promise<number> =>
      (await page.locator(selector).boundingBox())?.y ?? Number.NaN;
    expect(await top('#widget-time-spent')).toBeLessThan(await top('#recommendations'));
    expect(await top('#recommendations')).toBeLessThan(await top('#widget-tasks'));
    await expect(async () => {
      expect(await top('#recommendation-0')).toBe(await top('#recommendation-2'));
    }).toPass({ timeout: 5_000 });

    // The cards as the design has them: the reasons closed, the card at the top of the window.
    await card.evaluate((element) => {
      element.scrollIntoView();
    });
    await screenshotBothThemes(page, 'time-tracker-recommendations');

    // The reason is behind "Why?" and ends with the assumptions of the saving.
    const why = rows.nth(0).locator('details');
    await expect(why.locator('p')).toBeHidden();
    await why.getByText('Why?').click();
    await expect(why.locator('p')).toContainText('Assuming 50–75% of that time is saved');
    await screenshotBothThemes(page, 'time-tracker-recommendations-why');

    // The agent is asked for the last 30 days, the window's today the last of them.
    const days = agent.recommendationDays.at(-1) ?? [];
    expect(days).toHaveLength(30);
    expect(days[0]?.label).toBe('2026-10-20');
    expect(days.at(-1)?.label).toBe('2026-11-18');
    // The Time tracker above it is whole.
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
  });
});

test('My tracker says so when no work recurs often enough to recommend a change', async ({
  session,
}) => {
  const none = JSON.stringify({ ok: true, state: 'done', recommendations: [] });
  await withAgent(session, newAgent({ recommendations: [none] }), async (page) => {
    await expect(page.locator('#recommendations-empty')).toContainText(
      'Recommendations will appear as more activity is tracked.',
    );
    await expect(page.locator('#recommendations li')).toHaveCount(0);
  });
});

/** Pages the person has made of the Time tracker's two widgets: more widgets, taken off, moved. */
const customisedLayouts: readonly {
  readonly name: string;
  readonly widgets: readonly StandInWidget[];
  /** The widgets from the top of the page to its end; those of one list stand side by side. */
  readonly order: readonly (readonly string[])[];
}[] = [
  {
    name: 'a time per day under the tasks',
    widgets: [
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'activity' }),
      widget('tasks', 'task_list', [0, 6, 12, 11]),
      widget('per-day', 'bars_per_day', [0, 17, 12, 5]),
    ],
    order: [['time-spent'], ['recommendations'], ['tasks'], ['per-day']],
  },
  {
    name: 'widgets added above the time spent',
    widgets: [
      widget('by-activity', 'table', [0, 0, 6, 5], { group_by: 'activity' }),
      widget('per-day', 'bars_per_day', [6, 0, 6, 5]),
      widget('time-spent', 'time_spent', [0, 5, 12, 6], { group_by: 'project' }),
      widget('tasks', 'task_list', [0, 11, 12, 11]),
      widget('end-of-day', 'day_summary', [0, 22, 12, 3]),
    ],
    order: [['by-activity', 'per-day'], ['time-spent'], ['recommendations'], ['tasks']],
  },
  {
    name: 'the tasks taken off',
    widgets: [
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
      widget('per-day', 'bars_per_day', [0, 6, 12, 5]),
    ],
    order: [['time-spent'], ['recommendations'], ['per-day']],
  },
];

for (const layout of customisedLayouts) {
  test(`My tracker shows the recommendations on a page of its own: ${layout.name}`, async ({
    session,
  }) => {
    const agent = newAgent({
      document: gridPlaces(layout.widgets),
      recommendations: [recommendationCards],
    });
    await withAgent(session, agent, async (page, app) => {
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setSize(1400, 1000);
      });
      const card = page.locator('#recommendations');
      await expect(card.getByRole('heading', { name: 'Insights & recommendations' })).toBeVisible();
      await expect(card.locator('li')).toHaveCount(3);
      // Every widget the person put on the page is still there, the card among them in its place.
      const selector = (id: string): string =>
        id === 'recommendations' ? '#recommendations' : `#widget-${id}`;
      const tops: number[][] = [];
      for (const ids of layout.order) {
        const row: number[] = [];
        for (const id of ids) {
          await expect(page.locator(selector(id))).toBeVisible();
          row.push((await page.locator(selector(id)).boundingBox())?.y ?? Number.NaN);
        }
        tops.push(row);
      }
      for (const [index, row] of tops.entries()) {
        const next = tops[index + 1];
        if (next !== undefined) {
          expect(Math.max(...row)).toBeLessThan(Math.min(...next));
        }
      }
    });
  });
}

test('an agent that does not know recommendations leaves the card out and the tracker whole', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    await expect(page.locator('#tasks-tasks')).toBeVisible();
    await expect(page.locator('#recommendations')).toHaveCount(0);
    await expect(page.locator('#recommendations-working')).toHaveCount(0);
  });
});
