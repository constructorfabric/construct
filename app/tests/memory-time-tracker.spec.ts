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

function numbers(): string {
  const total = week.reduce((sum, task) => sum + task.minutes, 0);
  return JSON.stringify({
    total_minutes: total,
    session_count: week.length,
    hidden_project_count: 0,
    groups: week.map((task) => ({
      key: task.name,
      minutes: task.minutes,
      share: task.minutes / total,
      session_count: 1,
      task: { ...task, product: '', ticket: '', unclear: false },
    })),
    activities: [],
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

const names = (page: Page) => page.locator('#memory-cards h2');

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
      await page.getByRole('button', { name: 'Dashboard', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Time tracker', level: 1 })).toBeVisible();
      const rows = page.locator('#spent-time-spent li');
      await expect(rows).toHaveCount(2);
      // The projects of the Time tracker's rows are the cards of Memory.
      await expect(rows.nth(0)).toContainText('Mobile app');
      await expect(rows.nth(1)).toContainText('Roadmap');
      await screenshotBothThemes(page, 'memory-in-line-time-tracker');

      await openMemory(page).click();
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
