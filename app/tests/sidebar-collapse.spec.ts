import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { screenshotBothThemes } from './screenshots';

const width = async (page: Page, selector: string) =>
  (await page.locator(selector).boundingBox())?.width ?? Number.NaN;

// The pages the toggle must work on; each is opened from the menu by its name.
const pageNames = ['Memory', 'Status', 'Settings', 'My tracker', 'Glasshouse', 'Browser'] as const;

test('the sidebar collapses to a rail of icons on every page, and expands again', async ({
  page,
}) => {
  const toggle = page.locator('#sidebar-toggle');
  const brand = page.locator('#sidebar').getByText('Construct Browser', { exact: true });
  const logo = page.locator('#sidebar img');
  // The app starts on the Browser page with the sidebar as a rail; New chat leaves it open.
  await expect(toggle).toHaveAccessibleName('Expand sidebar');
  await page.locator('#chat-new').click();
  await expect(toggle).toHaveAccessibleName('Collapse sidebar');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  // Open, the header has the logo and the name of the app.
  await expect(logo).toBeVisible();
  await expect(brand).toBeVisible();
  await expect(page.locator('#chat-new')).toBeVisible();
  const sidebar = await width(page, '#sidebar');
  const main = await width(page, 'main');
  expect(sidebar).toBe(240);

  await toggle.click();
  await expect(toggle).toHaveAccessibleName('Expand sidebar');
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect.poll(() => width(page, '#sidebar')).toBe(48);
  // The page gets all the width the sidebar gives up.
  expect(await width(page, 'main')).toBe(main + sidebar - 48);
  // Collapsed, the header has no logo and no name; New chat stays as an icon with its name, and
  // the list of chats is gone.
  await expect(brand).toHaveCount(0);
  await expect(logo).toHaveCount(0);
  const newChat = page.locator('#chat-new');
  await expect(newChat).toBeVisible();
  await expect(newChat).toHaveAccessibleName('New chat');
  await expect(page.locator('#chat-conversations')).toHaveCount(0);
  await expect(page.locator('#sidebar-agent-state')).toBeVisible();

  // Each page is an icon that keeps its name, and the keyboard focus shows the name in a tooltip.
  const status = page.getByRole('button', { name: 'Status', exact: true });
  expect((await status.boundingBox())?.width).toBe(32);
  const shown = page.getByText('Status', { exact: true });
  await expect(shown).toHaveCount(1);
  await page.getByRole('button', { name: 'Suggestions', exact: true }).focus();
  await page.keyboard.press('Tab');
  await expect(status).toBeFocused();
  await expect(shown).toHaveCount(2);
  await page.mouse.move(1000, 400);
  await page.locator('#chat-input').focus();
  await screenshotBothThemes(page, 'sidebar-rail');

  // Another page keeps the rail: it is the person's choice.
  for (const name of pageNames) {
    await page.getByRole('button', { name, exact: true }).click();
    await expect(page.getByRole('button', { name, exact: true })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(await width(page, '#sidebar')).toBe(48);
  }

  // The toggle works on every page, not only on the chat.
  for (const name of pageNames) {
    await page.getByRole('button', { name, exact: true }).click();
    await expect(toggle).toHaveAccessibleName('Expand sidebar');
    await toggle.click();
    await expect(toggle).toHaveAccessibleName('Collapse sidebar');
    await expect.poll(() => width(page, '#sidebar')).toBe(240);
    await expect(brand).toBeVisible();
    await toggle.click();
    await expect.poll(() => width(page, '#sidebar')).toBe(48);
  }

  await toggle.click();
  await expect.poll(() => width(page, '#sidebar')).toBe(240);
  await page.locator('#chat-new').click();
  await expect(page.locator('#chat-new')).toBeVisible();
});

test('in the smallest window the expanded sidebar fits, and the window itself does not scroll', async ({
  app,
  page,
}) => {
  await app.evaluate(({ BrowserWindow }) => {
    BrowserWindow.getAllWindows()[0]?.setContentSize(720, 480);
  });
  await page.waitForFunction(() => window.innerHeight === 480);
  await page.locator('#chat-new').click();
  await expect(page.locator('#sidebar-agent-state')).toBeVisible();
  expect(await width(page, '#sidebar')).toBe(240);
  expect(
    await page.evaluate(() => ({
      sidebar: document.querySelector('#sidebar')?.getBoundingClientRect().height,
      window: document.documentElement.scrollHeight,
    })),
  ).toEqual({ sidebar: 480, window: 480 });
});
