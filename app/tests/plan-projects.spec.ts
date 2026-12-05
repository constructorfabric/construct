import { expect, test } from './fixtures';
import { screenshotBothThemes } from './screenshots';

test('the Plan page shows goals and tasks of a day or a week, from sample data', async ({
  page,
}) => {
  // Wednesday 25 November 2026, so that the sample tasks fall on known days.
  await page.clock.install({ time: new Date(2026, 10, 25, 10, 0, 0) });
  await page.reload();
  await page.getByRole('button', { name: 'Plan', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
  await expect(page.locator('#plan-sample')).toContainText('Sample data');
  await expect(page.getByRole('heading', { name: 'Goals of the day' })).toBeVisible();
  await expect(page.locator('#plan-goals li')).toHaveText([
    'Review the open pull requests',
    'Write the release notes',
    'Reply to the partner questions',
  ]);
  await expect(page.locator('#plan-tasks li').first()).toContainText('Late since');
  await screenshotBothThemes(page, 'plan-day');

  await page.locator('#plan-view-week').click();
  await expect(page.getByRole('heading', { name: 'Goals of the week' })).toBeVisible();
  await expect(page.locator('#plan-period')).toContainText('This week · Nov 23 – Nov 29');
  await expect(page.locator('#plan-goals li')).toHaveText([
    'Ship the new desktop design',
    'Close the open onboarding bugs',
    'Plan the next sprint',
  ]);
  await expect(page.locator('#plan-tasks li')).toHaveCount(4);
  await screenshotBothThemes(page, 'plan-week');

  await page.locator('#plan-next').click();
  await expect(page.locator('#plan-tasks li')).toHaveText([/Review the agent socket change/]);
  await page.locator('#plan-today').click();
  await expect(page.locator('#plan-period')).toContainText('This week · Nov 23 – Nov 29');

  // Switching between day and week starts from today again.
  await page.locator('#plan-next').click();
  await page.locator('#plan-view-day').click();
  await expect(page.locator('#plan-period')).toContainText('Today');
});

test('the Projects page is a placeholder with sample projects', async ({ page }) => {
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
  await expect(page.locator('#projects-sample')).toContainText('Sample data');
  await expect(page.locator('#projects-list li')).toHaveCount(3);
  await screenshotBothThemes(page, 'projects');
});
