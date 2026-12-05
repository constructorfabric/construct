import type { Page } from '@playwright/test';
import { expect, runningReply, secondsAgo, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

const width = async (page: Page, selector: string) =>
  (await page.locator(selector).boundingBox())?.width ?? Number.NaN;

test('the sidebar collapses to a rail of icons that keeps every page, and expands again', async ({
  page,
}) => {
  const toggle = page.locator('#sidebar-toggle');
  await expect(toggle).toHaveAccessibleName('Collapse sidebar');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(page.locator('#chat-new')).toBeVisible();
  const sidebar = await width(page, '#sidebar');
  const main = await width(page, 'main');
  expect(sidebar).toBe(224);
  const left = async () => (await toggle.boundingBox())?.x;
  const toggleLeft = await left();

  await toggle.click();
  await expect(toggle).toHaveAccessibleName('Expand sidebar');
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect.poll(() => width(page, '#sidebar')).toBe(48);
  // The toggle stays where it was, over the column of the icons.
  expect(await left()).toBe(toggleLeft);
  const chat = page.getByRole('button', { name: 'Chat', exact: true });
  expect((await chat.boundingBox())?.x).toBe(toggleLeft);
  // The page gets all the width the sidebar gives up.
  expect(await width(page, 'main')).toBe(main + sidebar - 48);
  // The rail has the pages and the agent's dot; the chat list and its New chat are gone.
  await expect(page.locator('#chat-new')).toHaveCount(0);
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
  await status.click();
  await expect(status).toHaveAttribute('aria-current', 'page');
  expect(await width(page, '#sidebar')).toBe(48);

  await toggle.click();
  await expect(toggle).toHaveAccessibleName('Collapse sidebar');
  await expect.poll(() => width(page, '#sidebar')).toBe(224);
  await page.getByRole('button', { name: 'Chat', exact: true }).click();
  await expect(page.locator('#chat-new')).toBeVisible();
});

test('in the smallest window the expanded sidebar fits, and the window itself does not scroll', async ({
  session,
}) => {
  const reply = runningReply({
    connectors: {
      'claude-code': { turns: 1, skipped: 0, scanning: false, last_turn: secondsAgo(5) },
      codex: { turns: 0, skipped: 0, scanning: false },
      chatgpt: { turns: 0, skipped: 0, scanning: false },
      claude: { turns: 0, skipped: 0, scanning: false },
    },
    screen: { state: 'collecting', samples_today: 42, last_sample: secondsAgo(5), grants: [] },
  });
  await withStandIn(session, reply, async (page, app) => {
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(720, 480);
    });
    await page.waitForFunction(() => window.innerHeight === 480);
    await expect(page.locator('#sidebar-screen')).toBeVisible();
    expect(await width(page, '#sidebar')).toBe(224);
    expect(
      await page.evaluate(() => ({
        sidebar: document.querySelector('#sidebar')?.getBoundingClientRect().height,
        window: document.documentElement.scrollHeight,
      })),
    ).toEqual({ sidebar: 480, window: 480 });
  });
});
