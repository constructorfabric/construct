import type { ElectronApplication, Page } from '@playwright/test';
import { expect, openApp } from './fixtures';
import { ask, assistant, configure, input, test } from './chat-helpers';
import { screenshotBothThemes } from './screenshots';

const dock = (page: Page) => page.locator('#chat-dock');
const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Pages' });
const grip = (page: Page) => page.locator('#chat-resize');
const shortcut = process.platform === 'darwin' ? 'Meta+j' : 'Control+j';

// Every page of the menu, and a name on it that the page has when it is shown.
const pages = [
  'Browser',
  'Glasshouse',
  'My tracker',
  'Memory',
  'Suggestions',
  'Status',
  'Settings',
] as const;

const openPage = (page: Page, name: string) =>
  sidebar(page).getByRole('button', { name, exact: true }).click();

const dockWidth = async (page: Page): Promise<number> =>
  (await dock(page).boundingBox())?.width ?? Number.NaN;

test('the chat is a column on the right of every page, with the page beside it and the sidebar before it', async ({
  page,
}) => {
  for (const name of pages) {
    await openPage(page, name);
    await expect(dock(page)).toHaveAttribute('data-mode', 'side');
    await expect(sidebar(page).getByRole('button', { name, exact: true })).toHaveAttribute(
      'aria-current',
      'page',
    );
    const rects = await page.evaluate(() => {
      const box = (element: Element | null) => element?.getBoundingClientRect() ?? null;
      const area = [...document.querySelectorAll('main > div:not(#ask-bar):not(#chat-tab)')].at(-1);
      return {
        window: window.innerWidth,
        sidebar: box(document.querySelector('#sidebar'))?.right ?? 0,
        dock: box(document.querySelector('#chat-dock')),
        area: box(area ?? null),
      };
    });
    // Window: [sidebar][page][chat]. The chat reaches the right edge; the page is between.
    expect(rects.dock?.right).toBeCloseTo(rects.window, 0);
    expect(rects.dock?.left ?? 0).toBeGreaterThan(rects.sidebar + 200);
    expect(rects.area?.left ?? Infinity).toBeGreaterThanOrEqual(rects.sidebar - 1);
    expect(rects.area?.right ?? Infinity).toBeLessThanOrEqual((rects.dock?.left ?? 0) + 1);
    await screenshotBothThemes(page, `chat-right-${name.toLowerCase().replace(' ', '-')}`);
  }
});

test('the conversation stays the same one when the person moves between pages', async ({
  page,
  provider,
}) => {
  provider.script = { chunks: ['Right here.'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'where are you');
  await expect(assistant(page)).toHaveText('Right here.');
  await input(page).fill('a draft');
  for (const name of pages) {
    await openPage(page, name);
    await expect(assistant(page)).toHaveText('Right here.');
    await expect(input(page)).toHaveValue('a draft');
  }
});

test('the person drags the edge of the column or moves it with the arrow keys, and every page and the next run keep that width', async ({
  session,
}) => {
  const first = await openApp(session);
  let width: number;
  try {
    const page = first.page;
    const before = await dockWidth(page);
    await grip(page).focus();
    for (let press = 0; press < 5; press += 1) {
      await page.keyboard.press('ArrowLeft');
    }
    await expect.poll(() => dockWidth(page)).toBe(before + 120);
    // The other way narrows it, and the least width holds.
    for (let press = 0; press < 40; press += 1) {
      await page.keyboard.press('ArrowRight');
    }
    await expect.poll(() => dockWidth(page)).toBe(288);

    // A drag moves the edge to the pointer.
    const edge = await grip(page).boundingBox();
    if (edge === null) {
      throw new Error('the edge is not on the page');
    }
    const y = edge.y + edge.height / 2;
    await page.mouse.move(edge.x + 2, y);
    await page.mouse.down();
    // A little, so that the width fits every page, also those with the sidebar open.
    await page.mouse.move(edge.x - 90, y, { steps: 6 });
    await page.mouse.up();
    await expect.poll(() => dockWidth(page)).toBeGreaterThan(340);
    width = await dockWidth(page);

    // Another page has the same width, and so has a reload of the window.
    await openPage(page, 'Memory');
    expect(await dockWidth(page)).toBe(width);
    await page.reload();
    await expect(dock(page)).toHaveAttribute('data-mode', 'side');
    expect(await dockWidth(page)).toBe(width);
    await screenshotBothThemes(page, 'chat-right-wide');
  } finally {
    await first.app.close();
  }
  const second = await openApp(session);
  try {
    await expect(dock(second.page)).toHaveAttribute('data-mode', 'side');
    expect(await dockWidth(second.page)).toBe(width);
  } finally {
    await second.app.close();
  }
});

test('a chat that was closed stays closed on the next run, and one that was opened again stays open', async ({
  session,
}) => {
  const first = await openApp(session);
  try {
    await first.page.locator('#chat-close').click();
    await expect(dock(first.page)).toHaveAttribute('data-mode', 'closed');
  } finally {
    await first.app.close();
  }
  const second = await openApp(session);
  try {
    await expect(dock(second.page)).toHaveAttribute('data-mode', 'closed');
    // The start page is a web page: the strip beside it opens the chat.
    await second.page.locator('#chat-open').click();
    await expect(dock(second.page)).toHaveAttribute('data-mode', 'side');
  } finally {
    await second.app.close();
  }
  const third = await openApp(session);
  try {
    await expect(dock(third.page)).toHaveAttribute('data-mode', 'side');
  } finally {
    await third.app.close();
  }
});

const resizeWindow = (app: ElectronApplication, width: number, height: number) =>
  app.evaluate(
    ({ BrowserWindow }, size) => {
      BrowserWindow.getAllWindows()[0]?.setContentSize(size.width, size.height);
    },
    { width, height },
  );

const stored = (page: Page) =>
  page.evaluate(() => window.localStorage.getItem('construct.chat-dock'));

test('in a narrow window the open chat is the page, a page that is chosen gives it back, and the narrow window leaves what is remembered alone', async ({
  app,
  page,
}) => {
  await resizeWindow(app, 760, 560);
  await page.waitForFunction(() => window.innerWidth <= 800);
  // The column has no room beside a page here, so it is the whole page.
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await screenshotBothThemes(page, 'chat-narrow-page');

  await openPage(page, 'Memory');
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await expect(page.getByRole('heading', { name: 'Memory', level: 1 })).toBeVisible();
  await expect(page.locator('#ask-bar')).toBeVisible();
  await screenshotBothThemes(page, 'chat-narrow-closed');

  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  // Nothing the person did here is kept for the wide window.
  expect(await stored(page)).toBeNull();

  await resizeWindow(app, 1100, 700);
  await page.waitForFunction(() => window.innerWidth > 1000);
  // The person closed it by hand, so it stays closed; the key opens the column.
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
});

test('a chat that a narrow window gave its page to comes back as the column when the window is wide again', async ({
  app,
  page,
}) => {
  await resizeWindow(app, 760, 560);
  await page.waitForFunction(() => window.innerWidth <= 800);
  await openPage(page, 'Memory');
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await resizeWindow(app, 1100, 700);
  await page.waitForFunction(() => window.innerWidth > 1000);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
});

test('a chat opened as the page and then given back as the column is remembered as open', async ({
  session,
}) => {
  const first = await openApp(session);
  try {
    await first.page.locator('#chat-close').click();
    await expect(dock(first.page)).toHaveAttribute('data-mode', 'closed');
    // New chat opens the chat as the page; a page chosen after it makes the chat a column again.
    await first.page.locator('#chat-new').click();
    await expect(dock(first.page)).toHaveAttribute('data-mode', 'page');
    await openPage(first.page, 'Memory');
    await expect(dock(first.page)).toHaveAttribute('data-mode', 'side');
  } finally {
    await first.app.close();
  }
  const second = await openApp(session);
  try {
    await expect(dock(second.page)).toHaveAttribute('data-mode', 'side');
  } finally {
    await second.app.close();
  }
});
