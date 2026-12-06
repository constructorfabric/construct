import type { Page } from '@playwright/test';
import { gridPlaces, settingsReply, widget } from './dashboard-shared';
import { expect, test } from './fixtures';
import { newHost, openMemory, withHostAndAgent } from './memory-host';
import { screenshotBothThemes } from './screenshots';

/** A recorded week: each task with its project, activity and minutes. */
const week = [
  { name: 'Fix login', project: 'Mobile app', activity: 'Development', minutes: 180 },
  { name: 'Write the spec', project: 'Mobile app', activity: 'Documentation', minutes: 90 },
  { name: 'Plan the quarter', project: 'Roadmap', activity: 'Planning', minutes: 60 },
];

const document = gridPlaces([
  widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
  widget('tasks', 'task_list', [0, 6, 12, 11]),
]);

function numbers(
  rows: typeof week = week,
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
      task: { ...task, product: '', ticket: '', unclear: false },
    })),
    activities,
    days: [{ label: 'Mon', minutes: total }],
  });
}

/** Answers only a request for the seven days of a block of the Time tracker, as the page asks. */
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
      await expect(page.getByRole('heading', { name: 'Time tracker', level: 1 })).toBeVisible();
      const rows = page.locator('#spent-time-spent li');
      await expect(rows).toHaveCount(2);
      // The projects of the Time tracker's rows are the cards of Memory.
      await expect(rows.nth(0)).toContainText('Mobile app');
      await expect(rows.nth(1)).toContainText('Roadmap');
      await screenshotBothThemes(page, 'memory-in-line-time-tracker');

      await openMemory(page).click();
      await page.getByRole('tab', { name: /^Projects/ }).click();
      await expect(page.getByRole('tab', { name: /^Projects/ })).toContainText('2');
      await expect(names(page)).toHaveText(['Mobile app', 'Roadmap']);
      await expect(page.locator('#memory-found')).toHaveText('Construct found 2 projects');
      await screenshotBothThemes(page, 'memory-in-line-projects');

      await page.getByRole('tab', { name: /^Activities/ }).click();
      await expect(names(page)).toHaveText(['Development', 'Documentation', 'Planning']);
      await screenshotBothThemes(page, 'memory-in-line-activities');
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
  const tasks = (): typeof week =>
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
