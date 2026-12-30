import type { Page } from '@playwright/test';
import { expect } from './fixtures';
import { ask, assistant, configure, input, test } from './chat-helpers';
import { screenshotBothThemes } from './screenshots';

const dock = (page: Page) => page.locator('#chat-dock');
const askBar = (page: Page) => page.locator('#ask-bar textarea');
const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Pages' });
const shortcut = process.platform === 'darwin' ? 'Meta+j' : 'Control+j';

test('the sidebar has New chat first, then Browser, Glasshouse and the pages in their order', async ({
  page,
}) => {
  await expect(sidebar(page).getByRole('list').first().getByRole('button')).toHaveText([
    'New chat',
  ]);
  await expect(sidebar(page).getByRole('list').nth(1).getByRole('button')).toHaveText([
    'Browser',
    'Glasshouse',
    'My tracker',
    'Memory',
    'Suggestions',
    'Status',
    'Settings',
  ]);
  await expect(page.locator('#chat-new')).toBeVisible();
});

test('the empty chat greets the person by name at the hour of the day, and asks the plain question without one', async ({
  page,
}) => {
  const title = page.locator('#chat-empty h1');
  const name = await page.evaluate(() => window.constructAgent.getUserName());
  for (const [hour, greeting] of [
    [9, 'Good morning'],
    [14, 'Good afternoon'],
    [21, 'Good evening'],
  ] as const) {
    await page.clock.setFixedTime(new Date(2026, 11, 5, hour, 0, 0));
    await page.reload();
    await page.locator('#chat-new').click();
    await expect(title).toHaveText(name === '' ? 'What can I help with?' : `${greeting}, ${name}`);
  }
});

test('the empty chat shows the two starter cards that the app can answer, and the column head names the chat', async ({
  page,
}) => {
  await expect(page.locator('#chat-empty')).toBeVisible();
  const cards = page
    .locator('#chat-empty')
    .getByRole('list', { name: 'Suggestions' })
    .getByRole('button');
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText('What do you know about me?');
  await expect(page.locator('#chat-empty')).not.toContainText('Plan my day');

  // Beside another page the head names the chat, and one button opens it as the page again.
  await sidebar(page).getByRole('button', { name: 'Memory', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(dock(page).locator('header')).toContainText('New chat');
  await screenshotBothThemes(page, 'chat-empty-beside-page');
  await page.locator('#chat-expand').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
});

test('the chat is a column beside a page, closes to the Ask Construct bar and opens with the shortcut', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['Hello from the agent.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await ask(page, 'hello');
  await expect(assistant(page)).toContainText('Hello from the agent.');
  await input(page).fill('a draft that stays');

  // Another page: the chat becomes a column and is the same chat, with its draft.
  await sidebar(page).getByRole('button', { name: 'Memory', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(assistant(page)).toContainText('Hello from the agent.');
  await expect(input(page)).toHaveValue('a draft that stays');
  await expect(page.getByRole('heading', { name: 'Memory', level: 1 })).toBeVisible();
  await screenshotBothThemes(page, 'chat-beside-page');

  // Close: the chat is hidden, the page stays and the bar takes its place.
  await page.locator('#chat-close').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await expect(input(page)).toBeHidden();
  await expect(askBar(page)).toBeVisible();
  await screenshotBothThemes(page, 'chat-closed-ask-bar');

  // The bar opens the chat again, with the cursor in its box.
  await askBar(page).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(input(page)).toBeFocused();
  await expect(input(page)).toHaveValue('a draft that stays');

  // The shortcut closes the chat and opens it again, on whichever page.
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(input(page)).toBeFocused();

  // The open chat's row in Recents is the whole page again.
  await page.locator('#chat-conversations li').first().getByRole('button').first().click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await expect(assistant(page)).toContainText('Hello from the agent.');
});

test('an answer goes on in the column while the person moves between pages', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['One, ', 'two, ', 'three.'], pauseMs: 100 };
  await configure(page, { address: provider.url });
  await ask(page, 'count');
  await sidebar(page).getByRole('button', { name: 'Status', exact: true }).click();
  await sidebar(page).getByRole('button', { name: 'Settings', exact: true }).click();
  await expect(assistant(page)).toContainText('One, two, three.');
});

test('New chat and a recent chat open a closed chat with the cursor in its box', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['Hello from the agent.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'first question');
  await expect(assistant(page)).toContainText('Hello from the agent.');
  await sidebar(page).getByRole('button', { name: 'Status', exact: true }).click();
  await page.locator('#chat-close').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');

  await page.locator('#chat-new').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await expect(input(page)).toBeFocused();

  await sidebar(page).getByRole('button', { name: 'Status', exact: true }).click();
  await page.locator('#chat-close').click();
  await page.locator('#chat-conversations li').first().getByRole('button').first().click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await expect(input(page)).toBeFocused();
  await expect(assistant(page)).toContainText('Hello from the agent.');
});

test('a thread scrolled up stays where it was while the chat is closed', async ({
  page,
  provider,
}) => {
  const lines = Array.from({ length: 60 }, (_, index) => `Line ${String(index)}\n\n`);
  provider.script = { chunks: lines, pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'a long answer');
  await expect(assistant(page)).toContainText('Line 59');
  const thread = page.locator('#chat-thread');
  await thread.evaluate((element) => {
    element.scrollTop = 200;
  });
  await expect.poll(() => thread.evaluate((element) => element.scrollTop)).toBe(200);

  await sidebar(page).getByRole('button', { name: 'Status', exact: true }).click();
  await page.locator('#chat-close').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect.poll(() => thread.evaluate((element) => element.scrollTop)).toBe(200);
});

test('Glasshouse has the chat on its right like every page, and a strip to open it when it is closed', async ({
  page,
}) => {
  await sidebar(page).getByRole('button', { name: 'Glasshouse', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await page.locator('#chat-close').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  // A web page is drawn over the window, so the bar is not shown: the strip beside the page is.
  await expect(page.locator('#ask-bar')).toHaveCount(0);
  await expect(page.locator('#chat-tab')).toBeVisible();
  await page.locator('#chat-open').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(page.locator('#chat-tab')).toHaveCount(0);
});
