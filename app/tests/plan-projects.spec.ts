import { expect, test } from './fixtures';
import { screenshotBothThemes } from './screenshots';

test('the Plan page shows goals and tasks of a day or a week, from sample data', async ({
  page,
}) => {
  await page.getByRole('button', { name: 'Plan', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Plan', level: 1 })).toBeVisible();
  await expect(page.locator('#plan-sample')).toContainText('Sample data');
  await expect(page.getByRole('heading', { name: 'Goals of the day' })).toBeVisible();
  await expect(page.locator('#plan-goals li')).toHaveCount(3);
  await expect(page.locator('#plan-tasks li').first()).toContainText('Late since');
  await screenshotBothThemes(page, 'plan-day');

  await page.locator('#plan-view-week').click();
  await expect(page.getByRole('heading', { name: 'Goals of the week' })).toBeVisible();
  await expect(page.locator('#plan-period')).toContainText('This week');
  await screenshotBothThemes(page, 'plan-week');

  await page.locator('#plan-next').click();
  await expect(page.locator('#plan-tasks-empty, #plan-tasks')).toBeVisible();
  await page.locator('#plan-today').click();
  await expect(page.locator('#plan-period')).toContainText('This week');
});

test('the Projects page is a placeholder with sample projects', async ({ page }) => {
  await page.getByRole('button', { name: 'Projects', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Projects', level: 1 })).toBeVisible();
  await expect(page.locator('#projects-sample')).toContainText('Sample data');
  await expect(page.locator('#projects-list li')).toHaveCount(3);
  await screenshotBothThemes(page, 'projects');
});
