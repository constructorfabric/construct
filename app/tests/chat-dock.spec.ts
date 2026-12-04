import type { Page } from '@playwright/test';
import { expect } from './fixtures';
import { ask, assistant, configure, input, test } from './chat-helpers';
import { screenshotBothThemes } from './screenshots';

const dock = (page: Page) => page.locator('#chat-dock');
const askBar = (page: Page) => page.locator('#ask-bar textarea');
const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Pages' });
const shortcut = process.platform === 'darwin' ? 'Meta+j' : 'Control+j';

test('the sidebar lists the pages in the design order, then New chat', async ({ page }) => {
  await expect(sidebar(page).getByRole('list').first().getByRole('button')).toHaveText([
    'Chat',
    'Glasshouse',
    'My tracker',
    'Memory',
    'Status',
    'Settings',
  ]);
  await expect(page.locator('#chat-new')).toBeVisible();
});

test('the empty chat greets the person by name, and asks the plain question without one', async ({
  page,
}) => {
  const title = page.locator('#chat-empty h1');
  const name = await page.evaluate(() => window.constructAgent.getUserName());
  if (name === '') {
    await expect(title).toHaveText('What can I help with?');
  } else {
    await expect(title).toHaveText(new RegExp(`^Good (morning|afternoon|evening), ${name}$`));
  }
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

  // Chat in the menu is the whole page again.
  await sidebar(page).getByRole('button', { name: 'Chat', exact: true }).click();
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
