import type { Page } from '@playwright/test';
import { gridPlaces, settingsReply, widget } from './dashboard-shared';
import { expect, test } from './fixtures';
import { newHost, openMemory, thingHeader, withHostAndAgent } from './memory-host';
import { screenshotBothThemes } from './screenshots';

/** A recorded week: each task with its project, activity, product and minutes. */
const week = [
  {
    name: 'Fix login',
    project: 'Mobile app',
    activity: 'Development',
    product: 'Atlas',
    minutes: 180,
  },
  {
    name: 'Write the spec',
    project: 'Mobile app',
    activity: 'Documentation',
    product: '',
    minutes: 90,
  },
  { name: 'Plan the quarter', project: 'Roadmap', activity: 'Planning', product: '', minutes: 60 },
];

const document = gridPlaces([
  widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
  widget('tasks', 'task_list', [0, 6, 12, 11]),
]);

function numbers(
  rows: readonly {
    name: string;
    project: string;
    activity: string;
    product?: string;
    minutes: number;
  }[] = week,
  activities: readonly { name: string; group: string; frequency: string }[] = [],
): string {
  const total = rows.reduce((sum, task) => sum + task.minutes, 0);
  return JSON.stringify({
    total_minutes: total,
    session_count: rows.length,
    hidden_project_count: 0,
    groups: rows.map((task) => ({
      key: task.name,
      minutes: task.minutes,
      share: task.minutes / total,
      session_count: 1,
      task: { product: '', ...task, ticket: '', unclear: false },
    })),
    activities,
    days: [{ label: 'Mon', minutes: total }],
  });
}

/**
 * Answers only a request of a block of the Time tracker for the seven days of a week, as the page
 * and Memory ask for: the same week each time, so Memory counts it this week and last week.
 */
function numbersFor(line: string): string {
  const asked = JSON.parse(line.slice('dashboard-numbers '.length)) as {
    days?: unknown[];
    widget?: string;
  };
  return asked.days?.length === 7 && (asked.widget === 'time-spent' || asked.widget === 'tasks')
    ? numbers()
    : JSON.stringify({ error: 'not a request of the Time tracker' });
}

const names = (page: Page) => page.locator('#memory-cards h3');

test('Memory lists the projects and activities the Time tracker counted, under its names', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    // Named by the folder in the profile; the Time tracker's name is the one Memory shows.
    { id: 'p-mobile', kind: 'project', value: { name: 'mobile app', status: 'Active' } },
    // The week never counted it.
    { id: 'p-old', kind: 'project', value: { name: 'Old idea' } },
    { id: 'a-dev', kind: 'activity', value: { name: 'development' } },
    { id: 'a-never', kind: 'activity', value: { name: 'Gardening' } },
  ];
  await withHostAndAgent(
    session,
    host,
    (line) =>
      line.startsWith('dashboard-numbers ')
        ? numbersFor(line)
        : line === 'dashboard-get'
          ? JSON.stringify({ document })
          : line.startsWith('settings-get')
            ? settingsReply(true)
            : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 }),
    async (page) => {
      host.announce();
      await page.getByRole('button', { name: 'My tracker', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'My tracker', level: 1 })).toBeVisible();
      const rows = page.locator('#spent-time-spent li');
      await expect(rows).toHaveCount(2);
      // The projects of the Time tracker's rows are the cards of Memory.
      await expect(rows.nth(0)).toContainText('Mobile app');
      await expect(rows.nth(1)).toContainText('Roadmap');
      await screenshotBothThemes(page, 'memory-in-line-time-tracker');

      await openMemory(page).click();
      // Only the projects the Time tracker counted, under its names; the profile's Old idea it
      // did not count is not listed.
      await page.getByRole('tab', { name: /^Projects/ }).click();
      await expect(page.getByRole('tab', { name: /^Projects/ })).toContainText('2');
      await expect(names(page)).toHaveText(['Mobile app', 'Roadmap']);
      const cards = page.locator('#memory-cards');
      // A card shows no long lists of time, tasks or activities: they are on the page.
      const roadmap = cards.locator('[data-kind]', { hasText: 'Roadmap' });
      await expect(roadmap).not.toContainText('Plan the quarter');
      await expect(roadmap).not.toContainText('Planning 2 h');
      await expect(cards.locator('[data-kind]', { hasText: 'Mobile app' })).not.toContainText(
        'this week',
      );
      // A card only the Time tracker knows has no time of change to show, and no "Time tracker" tag.
      await expect(roadmap).not.toContainText('Time tracker');
      await expect(cards.locator('[data-source="time-tracker"]')).toHaveCount(1);
      await screenshotBothThemes(page, 'memory-in-line-projects');

      // A project only the Time tracker knows opens a page of its tasks and activities.
      await cards.getByRole('button', { name: 'Roadmap', exact: true }).click();
      const tracked = page.locator('#memory-thing[data-source="time-tracker"]');
      // The way back and the title are the whole header.
      const header = thingHeader(page);
      await expect(header.getByRole('heading', { name: 'Roadmap', level: 1 })).toBeVisible();
      await expect(header).toHaveText('Work · ProjectsRoadmap');
      await expect(tracked).toContainText('Plan the quarter');
      // What only the Time tracker counted is said in one quiet line, not in a banner.
      await expect(tracked.locator('#memory-tracked-note')).toHaveText(
        'Counted by the Time tracker; nothing about it is stored yet.',
      );
      await expect(tracked.getByRole('alert')).toHaveCount(0);
      await screenshotBothThemes(page, 'memory-tracked-project');
      await tracked.getByRole('button', { name: 'Planning', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Planning', level: 1 })).toBeVisible();
      await expect(page.locator('#memory-thing')).toContainText('Roadmap');
      // Roadmap is not in the profile, so it may be a folder: it is in the task, not in a list.
      await expect(page.locator('#memory-thing [data-section="Related"]')).toHaveCount(0);
      await page.locator('#memory-back').click();

      await page.getByRole('tab', { name: /^Activities/ }).click();
      await expect(names(page)).toHaveText(['Development', 'Documentation', 'Planning']);
      await screenshotBothThemes(page, 'memory-in-line-activities');

      // A product the week counted is a card too; its page links to its projects only.
      await page.getByRole('tab', { name: /^Products/ }).click();
      await expect(names(page)).toHaveText(['Atlas']);
      await cards.getByRole('button', { name: 'Atlas', exact: true }).click();
      await expect(
        thingHeader(page).getByRole('heading', { name: 'Atlas', level: 1 }),
      ).toBeVisible();
      await expect(thingHeader(page)).toHaveText('Work · ProductsAtlas');
      await expect(tracked.getByRole('button', { name: 'Mobile app', exact: true })).toBeVisible();
      await expect(tracked).not.toContainText('Activities');
      await screenshotBothThemes(page, 'memory-tracked-product');
      await tracked.getByRole('button', { name: 'Mobile app', exact: true }).click();
      // The profile holds Mobile app: its own page opens, with the things the Time tracker links to it.
      const own = page.locator('#memory-thing:not([data-source])');
      await expect(
        thingHeader(page).getByRole('heading', { name: 'Mobile app', level: 1, exact: true }),
      ).toBeVisible();
      await expect(thingHeader(page)).toHaveText('Work · ProjectsMobile appForget');
      await expect(own.locator('[data-section="Related"]').getByRole('listitem')).toHaveText([
        /^Atlas\s*Product$/,
        /^Development\s*Activity$/,
        /^Documentation\s*Activity$/,
      ]);
      // Its tasks and its time are in the tracker.
      await expect(own).not.toContainText('Fix login');
      await expect(own).not.toContainText('4 h 30 min');
      await screenshotBothThemes(page, 'memory-profile-with-tracker');
      // The matched activity opens its profile page.
      await own.getByRole('button', { name: 'Development', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Development', level: 1 })).toBeVisible();
    },
  );
});

test('the page of a product lists its projects under Related, without folders, times and tasks', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    {
      id: 'd-construct',
      kind: 'product',
      value: { name: 'Construct', summary: 'A desktop browser.', platform: 'macOS' },
    },
    {
      id: 'p-onboarding',
      kind: 'project',
      value: { name: 'Onboarding', summary: 'The first run of the app.' },
    },
    { id: 'p-mobile', kind: 'project', value: { name: 'Mobile app' } },
    { id: 'd-glasshouse', kind: 'product', value: { name: 'Glasshouse' } },
    { id: 'd-agent', kind: 'product', value: { name: 'Agent' } },
    { id: 't-design', kind: 'team', value: { name: 'Design' } },
  ];
  host.links = [
    { from: 'p-onboarding', to: 'd-construct', kind: 'about' },
    ...['d-glasshouse', 'd-agent', 't-design'].map((from) => ({
      from,
      to: 'd-construct',
      kind: 'related_to',
    })),
  ];
  host.learned = { 'd-construct': [{ tool: 'mcp.manage_facts', count: 4 }] };
  const construct = { activity: 'Development', product: 'Construct' };
  const rows = [
    { name: 'Draw the loader', project: 'Onboarding', minutes: 120, ...construct },
    { name: 'Fix login', project: 'Mobile app', minutes: 60, ...construct },
    // The Time tracker names it by its folder; the profile holds no such project.
    { name: 'Rename the twin', project: 'knowledge-twin-pm', minutes: 30, ...construct },
  ];
  await withHostAndAgent(
    session,
    host,
    (line) =>
      line.startsWith('dashboard-numbers ')
        ? numbers(rows)
        : line === 'dashboard-get'
          ? JSON.stringify({ document })
          : line.startsWith('settings-get')
            ? settingsReply(true)
            : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 }),
    async (page) => {
      host.announce();
      await openMemory(page).click();
      await page.getByRole('tab', { name: /^Products/ }).click();
      await page
        .locator('#memory-cards')
        .getByRole('button', { name: 'Construct', exact: true })
        .click();
      await expect(thingHeader(page)).toHaveText('Work · ProductsConstructForget');
      const thing = page.locator('#memory-thing');
      await expect(thing.getByRole('heading', { level: 2 })).toHaveText([
        'Summary',
        'Learned from',
        'Related',
      ]);
      const related = thing.locator('[data-section="Related"]');
      const shown = [
        /^Agent\s*Product$/,
        /^Design\s*Team$/,
        /^Glasshouse\s*Product$/,
        /^Mobile app\s*Project$/,
      ];
      await expect(related.getByRole('listitem')).toHaveText(shown);
      await related.evaluate((el) => {
        el.scrollIntoView({ block: 'end' });
      });
      await screenshotBothThemes(page, 'memory-product-related');
      await related.getByRole('button', { name: 'Show full history (1 more)' }).click();
      await expect(related.getByRole('listitem')).toHaveText([
        ...shown,
        /^Onboarding\s*Project\s*The first run of the app\.$/,
      ]);
      await thingHeader(page).scrollIntoViewIfNeeded();
      await screenshotBothThemes(page, 'memory-product');
      await page.locator('#memory-back').click();
      await expect(page.getByRole('tab', { name: /^Products/ })).toHaveAttribute(
        'aria-selected',
        'true',
      );
    },
  );
});

test('forgetting an activity in Memory leaves the Time tracker, keeps its time, and a later session brings it back', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    { id: 'a-market', kind: 'activity', value: { name: 'Market analysis' } },
    { id: 'a-dev', kind: 'activity', value: { name: 'Development' } },
  ];
  let forgotten = false;
  let later = false;
  const asked: string[] = [];
  const tasks = (): Parameters<typeof numbers>[0] =>
    [
      { name: 'Size the market', project: 'Atlas', activity: 'Market analysis', minutes: 120 },
      { name: 'Fix login', project: 'Mobile app', activity: 'Development', minutes: 180 },
      ...(later
        ? [{ name: 'Look at rivals', project: 'Atlas', activity: 'Market analysis', minutes: 45 }]
        : []),
    ].map((task) =>
      forgotten && task.name === 'Size the market' ? { ...task, activity: 'Not classified' } : task,
    );
  const counted = (): string =>
    numbers(tasks(), [
      { name: 'Market analysis', group: 'Strategy', frequency: 'weekly' },
      { name: 'Development', group: 'Delivery', frequency: 'daily' },
    ]);
  await withHostAndAgent(
    session,
    host,
    (line) => {
      if (line.startsWith('dashboard-forget-activity ')) {
        asked.push(line.slice('dashboard-forget-activity '.length));
        forgotten = true;
        return JSON.stringify({ ok: true, sessions: 1 });
      }
      return line.startsWith('dashboard-numbers ')
        ? counted()
        : line === 'dashboard-get'
          ? JSON.stringify({ document })
          : line.startsWith('settings-get')
            ? settingsReply(true)
            : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 });
    },
    async (page) => {
      host.announce();
      const tracker = page.getByRole('button', { name: 'My tracker', exact: true });
      await tracker.click();
      const activities = page.getByRole('region', { name: 'Activities' });
      await expect(activities).toContainText('Market analysis');
      await expect(page.locator('#spent-time-spent')).toContainText('5 h');
      // The tasks and the Activities section are what changes: show them.
      await activities.evaluate((el) => {
        el.scrollIntoView({ block: 'end' });
      });
      await screenshotBothThemes(page, 'forget-activity-before');

      await openMemory(page).click();
      await page.getByRole('tab', { name: /^Activities/ }).click();
      await expect(names(page)).toHaveText(['Development', 'Market analysis']);
      await page
        .locator('#memory-cards')
        .getByRole('button', { name: 'Market analysis', exact: true })
        .click();
      await page.getByRole('button', { name: 'Forget Market analysis' }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Yes, forget' }).click();
      await expect(page.locator('#memory-delete-done')).toContainText(
        'Market analysis is forgotten',
      );
      expect(asked).toEqual([JSON.stringify({ activity: 'Market analysis' })]);
      expect(host.deletes).toEqual(['a-market']);
      // The recount does not bring it back to Memory.
      await expect(names(page)).toHaveText(['Development']);
      // The next recount (every 15 s) counts the time as Not classified, which is no activity:
      // Memory lists neither it nor the forgotten activity.
      await expect(names(page)).toHaveText(['Development']);
      await screenshotBothThemes(page, 'forget-activity-memory');

      await tracker.click();
      // Its time stays in the total, its task shows Not classified, and the section no longer
      // counts the activity.
      await expect(page.locator('#spent-time-spent')).toContainText('5 h');
      await expect(page.getByText('Atlas · Not classified')).toBeVisible();
      await expect(activities).not.toContainText('Market analysis');
      await expect(activities).toContainText('Development');
      await activities.evaluate((el) => {
        el.scrollIntoView({ block: 'end' });
      });
      await screenshotBothThemes(page, 'forget-activity-after');

      // A later session matched to the activity again brings it back.
      later = true;
      await openMemory(page).click();
      await page.getByRole('tab', { name: /^Activities/ }).click();
      await expect(names(page)).toContainText(['Market analysis'], { timeout: 30_000 });
    },
  );
});

test('a name the Time tracker writes another way takes the profile entry the agent matches it to', async ({
  session,
}) => {
  const host = newHost(session);
  host.nodes = [
    {
      id: 'p-onboarding',
      kind: 'project',
      value: { name: 'Construct onboarding', status: 'Active' },
    },
  ];
  const rows = [
    { name: 'Fix the setup', project: 'construct', activity: 'Development', minutes: 90 },
  ];
  const asked: string[] = [];
  await withHostAndAgent(
    session,
    host,
    (line) => {
      if (line.startsWith('memory-match ')) {
        asked.push(line.slice('memory-match '.length));
        // The model fails at the first ask; the next one has its answer.
        return JSON.stringify(
          asked.length === 1
            ? { ok: true, state: 'unavailable', matches: [] }
            : {
                ok: true,
                state: 'done',
                matches: [{ kind: 'project', name: 'construct', id: 'p-onboarding' }],
              },
        );
      }
      return line.startsWith('dashboard-numbers ')
        ? numbers(rows)
        : line === 'dashboard-get'
          ? JSON.stringify({ document })
          : line.startsWith('settings-get')
            ? settingsReply(true)
            : JSON.stringify({ status: 'running', version: '0.1.0', pid: 42 });
    },
    async (page) => {
      host.announce();
      await openMemory(page).click();
      await page.getByRole('tab', { name: /^Projects/ }).click();
      const cards = page.locator('#memory-cards');
      // Until the agent answers, the name stands alone and the profile entry is hidden, and the
      // page says the matching failed for now.
      await expect(names(page)).toHaveText(['construct']);
      await expect(cards.locator('[data-source="time-tracker"]')).toHaveCount(1);
      await expect(page.locator('#memory-matching')).toContainText('tries again shortly');
      // The next look has the match: the card is the profile's, under the Time tracker's name.
      await expect(cards.locator('[data-source="time-tracker"]')).toHaveCount(0, {
        timeout: 10_000,
      });
      await expect(names(page)).toHaveText(['construct']);
      await expect(page.locator('#memory-matching')).toHaveCount(0);
      expect(JSON.parse(asked[0] ?? '{}')).toEqual({
        kinds: [
          {
            kind: 'project',
            names: ['construct'],
            candidates: [{ id: 'p-onboarding', name: 'Construct onboarding', summary: '' }],
          },
        ],
      });
      await cards.getByRole('button', { name: 'construct', exact: true }).click();
      await expect(page.locator('#memory-thing:not([data-source])')).toBeVisible();
      await expect(
        thingHeader(page).getByRole('heading', { name: 'construct', level: 1 }),
      ).toBeVisible();
      await expect(thingHeader(page)).toHaveText('Work · ProjectsconstructForget');
      await screenshotBothThemes(page, 'memory-matched-by-agent');
    },
  );
});
