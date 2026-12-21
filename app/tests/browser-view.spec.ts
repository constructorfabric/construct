import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { ask, assistant, configure, input, test as chatTest } from './chat-helpers';
import { expect, openApp, recordDownloads, recordOpenedLinks } from './fixtures';
import { cookieNames, inPage, paths, siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';
import { screenshotBothThemes, screenshotWindowBothThemes } from './screenshots';

// The chat's tests, with a local site whose certificate the app accepts. The app starts with no
// start address for the Browser page (`CONSTRUCT_BROWSER_URL` is empty in the fixtures), so no test
// reaches the internet unless it gives one of its own.
const test = chatTest.extend<{ site: Site }>({
  site: siteFixture,
  app: async ({ session, site }, use) => {
    const app = await electron.launch({
      args: [...session.appArgs, site.trustFlag],
      env: session.env,
    });
    try {
      await use(app);
    } finally {
      // A test that restarts the app has closed this one already.
      await app.close().catch(() => undefined);
    }
  },
});

const browser = (page: Page) => page.locator('#browser');
const addressBar = (page: Page) => page.locator('#browser-address');
const dock = (page: Page) => page.locator('#chat-dock');
const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Pages' });
// The button of each tab that shows it: the first of its row, before the one that closes it. The
// last item of the list is the button that adds a tab.
const tabButtons = (page: Page) =>
  page.locator('#browser-tabs > li:not(:last-child) > button:first-child');
const problem = (page: Page) => page.locator('#browser-problem');

async function go(page: Page, address: string): Promise<void> {
  await addressBar(page).fill(address);
  await addressBar(page).press('Enter');
}

/** The left edge of a box on the page. */
async function left(locator: Locator): Promise<number> {
  const box = await locator.boundingBox();
  if (box === null) {
    throw new Error('the box is not on the page');
  }
  return box.x;
}

test('opens by itself when the app starts, with no address to open, and the chat on its right', async ({
  app,
  page,
}) => {
  await expect(browser(page)).toBeVisible();
  await expect(sidebar(page).getByRole('button', { name: 'Browser', exact: true })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await expect(page.locator('#browser-hint')).toHaveText(
    'Type an address or something to search for above to open a page.',
  );
  // Only the tab and the bar: no page was made, so no web page is drawn over the window.
  await expect(tabButtons(page)).toHaveText(['New tab']);
  expect(
    await app.evaluate(({ webContents }) =>
      webContents
        .getAllWebContents()
        .map((contents) => contents.getURL())
        .filter((url) => /^https?:/.test(url)),
    ),
  ).toEqual([]);

  // The chat is a column, and it stands on the right of the browser.
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await expect(input(page)).toBeVisible();
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
  await screenshotBothThemes(page, 'browser-start');
});

test('the chat is on the right of the browser, and of every other page too', async ({ page }) => {
  for (const name of ['Memory', 'Status', 'Settings']) {
    await sidebar(page).getByRole('button', { name, exact: true }).click();
    await expect(dock(page)).toHaveAttribute('data-mode', 'side');
    await expect.poll(() => left(dock(page))).toBeGreaterThan(300);
  }
  await sidebar(page).getByRole('button', { name: 'Browser', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
});

test('opens its start address in the first tab at start, and a tab added after it is blank', async ({
  session,
  site,
}) => {
  const start = `${site.url}/second`;
  const opened = await openApp({
    ...session,
    appArgs: [...session.appArgs, site.trustFlag],
    env: { ...session.env, CONSTRUCT_BROWSER_URL: start },
  });
  try {
    const { app, page } = opened;
    await expect(browser(page)).toBeVisible();
    await expect(addressBar(page)).toHaveValue(start);
    await expect.poll(() => paths(site)).toContain('/second');
    await expect(tabButtons(page)).toHaveText(['Test site']);
    await expect(page.locator('#browser-empty')).toBeHidden();
    await screenshotWindowBothThemes(app, page, 'browser-start-address');

    // A tab that is added after it is blank, with the hint, and the first stays as it was.
    await page.locator('#browser-new-tab').click();
    await expect(tabButtons(page)).toHaveText(['Test site', 'New tab']);
    await expect(page.locator('#browser-empty')).toBeVisible();
    await expect(addressBar(page)).toHaveValue('');
    expect(site.hits.filter((hit) => hit.path === '/second')).toHaveLength(1);

    // Closing the first tab does not open the address again: the last tab stays blank.
    await page.getByRole('button', { name: 'Close Test site' }).click();
    await expect(tabButtons(page)).toHaveText(['New tab']);
    await expect(page.locator('#browser-empty')).toBeVisible();
    await sidebar(page).getByRole('button', { name: 'Memory', exact: true }).click();
    await sidebar(page).getByRole('button', { name: 'Browser', exact: true }).click();
    await expect(page.locator('#browser-empty')).toBeVisible();
    expect(site.hits.filter((hit) => hit.path === '/second')).toHaveLength(1);
  } finally {
    await opened.app.close();
  }
});

test('opens any site by its address, with Back, Forward and Reload, and names neither Electron nor Construct', async ({
  app,
  page,
  site,
}) => {
  await go(page, `${site.url}/`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/`);
  await expect(page.locator('#browser-empty')).toBeHidden();
  await expect.poll(() => paths(site)).toContain('/');
  await expect(tabButtons(page)).toHaveText(['Test site']);
  const hit = site.hits.find((each) => each.path === '/');
  expect(hit?.userAgent).toContain('Chrome/');
  expect(hit?.userAgent).not.toContain('Construct');
  expect(hit?.userAgent).not.toContain('Electron');
  await screenshotWindowBothThemes(app, page, 'browser-site');

  // An address with no scheme gets https.
  await go(page, `${site.url.replace('https://', '')}/third`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await expect.poll(() => paths(site)).toContain('/third');

  await page.getByRole('button', { name: 'Back', exact: true }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/`);
  await page.getByRole('button', { name: 'Forward' }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  const loads = paths(site).filter((each) => each === '/third').length;
  await page.getByRole('button', { name: 'Reload' }).click();
  await expect.poll(() => paths(site).filter((each) => each === '/third').length).toBe(loads + 1);
});

test('refuses an address that is not a web one, and makes no page for it', async ({
  app,
  page,
  site,
}) => {
  await go(page, `${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  for (const text of ['file:///etc/hosts', 'javascript:alert(1)', 'mailto:someone@example.com']) {
    await go(page, text);
    await expect(page.locator('#browser-refused')).toHaveText(
      'Only http and https addresses open here.',
    );
    await expect(addressBar(page)).toHaveValue(text);
  }
  await go(page, `${site.url}/third`);
  await expect(page.locator('#browser-refused')).toBeHidden();
  expect(
    await app.evaluate(({ webContents }) =>
      webContents
        .getAllWebContents()
        .map((contents) => contents.getURL())
        .filter((url) => /^(mailto|javascript):|^file:\/\/\/etc/.test(url)),
    ),
  ).toEqual([]);
});

test('a page that asks for a new window gets a new tab, and tabs open, switch and close', async ({
  app,
  page,
  site,
}) => {
  await go(page, `${site.url}/counter`);
  await expect(tabButtons(page)).toHaveText(['Test site']);
  await inPage(app, `${site.url}/counter`, "document.getElementById('plus').click(); 1");
  await inPage(app, `${site.url}/counter`, "document.getElementById('product').click(); 1");
  await expect(tabButtons(page)).toHaveCount(2);
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await expect(page.locator('#browser-tabs [aria-current="true"]')).toHaveCount(1);
  await screenshotWindowBothThemes(app, page, 'browser-tabs');

  await tabButtons(page).first().click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/counter`);
  // The first page kept running, as it was, while the other tab was shown.
  expect(await inPage(app, `${site.url}/counter`, "document.getElementById('n').textContent")).toBe(
    '1',
  );

  // A tab with no page shows the hint, and the others stay.
  await page.locator('#browser-new-tab').click();
  await expect(tabButtons(page)).toHaveCount(3);
  await expect(page.locator('#browser-empty')).toBeVisible();
  await expect(addressBar(page)).toHaveValue('');
  await go(page, `${site.url}/third`);
  await expect(tabButtons(page)).toHaveCount(3);

  await page.getByRole('button', { name: 'Close Test site' }).last().click();
  await expect(tabButtons(page)).toHaveCount(2);
  await page.getByRole('button', { name: 'Close Test site' }).last().click();
  await expect(tabButtons(page)).toHaveCount(1);
  await page.getByRole('button', { name: 'Close Test site' }).click();
  // The last tab stays, with no page.
  await expect(tabButtons(page)).toHaveText(['New tab']);
  await expect(page.locator('#browser-empty')).toBeVisible();
  expect(
    await app.evaluate(
      ({ webContents }, base) =>
        webContents.getAllWebContents().some((c) => c.getURL().startsWith(base)),
      site.url,
    ),
  ).toBe(false);
});

test('a page that cannot open says why, and Reload tries it again', async ({ page, site }) => {
  await go(page, `${site.url}/flaky`);
  await expect(problem(page)).toHaveText(/^The page cannot open\.\s*Reload$/);
  await screenshotBothThemes(page, 'browser-failed');
  await problem(page).getByRole('button', { name: 'Reload' }).click();
  await expect(problem(page)).toBeHidden();
  expect(paths(site).filter((each) => each === '/flaky')).toHaveLength(2);
});

test('a link of a chat answer opens in the browser, and the chat stays on its right with what was typed', async ({
  page,
  provider,
  site,
}) => {
  provider.script = {
    chunks: [`See [second](${site.url}/second) and [third](${site.url}/third).`],
    pauseMs: 0,
  };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  await input(page).fill('a draft');
  // The chat is the page; with another page open it is a column.
  await sidebar(page).getByRole('button', { name: 'Browser', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');

  await assistant(page).getByRole('link', { name: 'second' }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  await expect(tabButtons(page)).toHaveCount(1);
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
  await expect(input(page)).toHaveValue('a draft');
  await expect(input(page)).toBeEditable();

  // Another link opens in a tab of its own, and the first page stays.
  await assistant(page).getByRole('link', { name: 'third' }).click();
  await expect(tabButtons(page)).toHaveCount(2);
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
});

test('a link clicked in a chat column on another page brings the browser up, with the chat on its right', async ({
  page,
  provider,
  site,
}) => {
  provider.script = { chunks: [`See [second](${site.url}/second).`], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  await sidebar(page).getByRole('button', { name: 'Memory', exact: true }).click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  await assistant(page).getByRole('link', { name: 'second' }).click();
  await expect(browser(page)).toBeVisible();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
  await expect(assistant(page)).toContainText('See second.');
});

test('the chat as the page covers the browser, which keeps its pages, and the chat closes and comes back', async ({
  page,
  site,
}) => {
  await go(page, `${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  await page.locator('#chat-new').click();
  await expect(dock(page)).toHaveAttribute('data-mode', 'page');
  await expect(browser(page)).toBeHidden();
  await sidebar(page).getByRole('button', { name: 'Browser', exact: true }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);

  // The shortcut closes the chat, which gives its room to the browser, and opens it again on the right.
  const shortcut = process.platform === 'darwin' ? 'Meta+j' : 'Control+j';
  const width = (await browser(page).boundingBox())?.width ?? 0;
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'closed');
  await expect
    .poll(async () => (await browser(page).boundingBox())?.width ?? 0)
    .toBeGreaterThan(width);
  await page.keyboard.press(shortcut);
  await expect(dock(page)).toHaveAttribute('data-mode', 'side');
  expect(await left(dock(page))).toBeGreaterThan(await left(browser(page)));
});

test('keeps its own cookies after a restart, apart from Glasshouse and the link panel', async ({
  app,
  page,
  session,
  site,
}) => {
  await go(page, `${site.url}/cookie`);
  await expect.poll(() => cookieNames(app, 'persist:browser')).toEqual(['remembered']);
  expect(await cookieNames(app, 'persist:glasshouse')).toEqual([]);
  expect(await cookieNames(app, 'persist:links')).toEqual([]);
  expect(await cookieNames(app, '')).toEqual([]);
  await app.evaluate(({ session }) =>
    session.fromPartition('persist:browser').cookies.flushStore(),
  );
  await app.close();

  const second = await openApp({ ...session, appArgs: [...session.appArgs, site.trustFlag] });
  try {
    // The browser is open again on its own, and a page of it sends the cookie it kept.
    await expect(second.page.locator('#browser')).toBeVisible();
    await second.page.locator('#browser-address').fill(`${site.url}/echo`);
    await second.page.locator('#browser-address').press('Enter');
    await expect.poll(() => paths(site)).toContain('/echo');
    expect(site.hits.find((each) => each.path === '/echo')?.cookie).toBe('remembered=yes');
  } finally {
    await second.app.close();
  }
});

test('the page finds nothing of the app, may copy, and is refused other permissions without a prompt', async ({
  app,
  page,
  site,
}) => {
  await go(page, `${site.url}/second`);
  expect(
    await inPage(
      app,
      site.url,
      '[typeof window.constructAgent, typeof require, typeof process, typeof module].join()',
    ),
  ).toBe('undefined,undefined,undefined,undefined');
  expect(
    await inPage(
      app,
      site.url,
      `Promise.all(['clipboard-write', 'camera', 'microphone', 'geolocation', 'notifications'].map(
        (name) => navigator.permissions.query({ name }).then((status) => status.state)))`,
    ),
  ).toEqual(['granted', 'denied', 'denied', 'denied', 'denied']);
});

test('a download is not saved, and the browser says so', async ({ app, page, site }) => {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-save-'));
  await go(page, `${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  const downloads = await recordDownloads(app, 'persist:browser', dir);
  await inPage(app, site.url, "location.href = '/download'");
  await expect(page.locator('#browser-download')).toBeVisible();
  expect(await downloads()).toEqual([true]);
  expect(readdirSync(dir)).toEqual([]);
  rmSync(dir, { recursive: true, force: true });
});

test('Open in system browser hands the page’s address over', async ({ app, page, site }) => {
  const outside = await recordOpenedLinks(app);
  // Nothing to hand over while no page is open.
  await expect(page.getByRole('button', { name: 'Open in system browser' })).toBeDisabled();
  await go(page, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await page.getByRole('button', { name: 'Open in system browser' }).click();
  await expect.poll(outside).toEqual([`${site.url}/second`]);
});

/**
 * The site under a name that WebAuthn accepts: a page on an IP address cannot ask for a passkey
 * (its relying party must be a domain), and the test certificate is trusted for any name.
 */
const signIn = (site: Site) => site.url.replace('127.0.0.1', 'localhost');

/** Two lines of the notice's text with its padding: by default it takes no more. */
const MAX_NOTICE_HEIGHT = 80;

test('a page that waits for a passkey says what the window cannot do, and offers the system browser', async ({
  app,
  page,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  const base = signIn(site);
  await go(page, `${base}/passkey`);
  const notice = page.locator('#browser-passkey');
  await inPage(app, base, "document.getElementById('sign-in').click()");
  await expect(notice).toBeVisible();
  await expect(notice).toContainText(
    'This page asks for a passkey, which this window cannot use yet.',
  );
  // Two lines at most by default: the details are a click away.
  const details = page.locator('#browser-passkey-details');
  await expect(details).toBeHidden();
  expect((await notice.boundingBox())?.height).toBeLessThan(MAX_NOTICE_HEIGHT);
  await screenshotBothThemes(page, 'browser-passkey');
  const toggle = notice.getByRole('button', { name: 'Details' });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(details).toBeVisible();
  await expect(details).toContainText('A USB security key that asks for no PIN works here');
  await expect(details).toContainText('signed build');
  await screenshotBothThemes(page, 'browser-passkey-details');
  // The keyboard opens and closes it too.
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(details).toBeHidden();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await page.keyboard.press('Space');
  await expect(details).toBeVisible();
  await toggle.click();
  await expect(details).toBeHidden();

  await notice.getByRole('button', { name: 'Open in system browser' }).click();
  await expect.poll(outside).toEqual([`${base}/passkey`]);

  // The page leaves, and so does the sentence about it.
  await inPage(app, base, "location.href = '/second'");
  await expect(addressBar(page)).toHaveValue(`${base}/second`);
  await expect(notice).toBeHidden();
});

test('opens what is typed as an address, and searches for the rest', async ({
  app,
  page,
  site,
}) => {
  // The pages of the browser's session are stopped before they leave the machine.
  await app.evaluate(({ session }) => {
    const asked: string[] = [];
    Object.assign(globalThis, { browserLinks: asked });
    session.fromPartition('persist:browser').webRequest.onBeforeRequest((details, callback) => {
      if (details.resourceType === 'mainFrame' && !details.url.startsWith('https://127.0.0.1')) {
        asked.push(details.url);
        callback({ cancel: true });
      } else {
        callback({});
      }
    });
  });
  const asked = () => app.evaluate(() => Reflect.get(globalThis, 'browserLinks') as string[]);

  await go(page, 'cats and dogs');
  await expect.poll(asked).toEqual(['https://duckduckgo.com/?q=cats%20and%20dogs']);
  await go(page, 'example.com/docs');
  await expect.poll(asked).toContain('https://example.com/docs');
  // An address of the test's own site opens as it is, with no search.
  await go(page, `${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  expect((await asked()).filter((address) => address.includes('/second'))).toEqual([]);
});

test('keeps a page as a bookmark, lists it on a tab with no page, and keeps it after a restart', async ({
  app,
  page,
  session,
  site,
}) => {
  const bookmark = page.locator('#browser-bookmark');
  await expect(bookmark).toBeDisabled();
  await go(page, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  // The page is kept under the title it has once it has loaded.
  await expect(tabButtons(page)).toHaveText(['Test site']);
  await expect(bookmark).toHaveAttribute('aria-pressed', 'false');
  await bookmark.click();
  await expect(bookmark).toHaveAttribute('aria-pressed', 'true');
  await expect(bookmark).toHaveAccessibleName('Remove this bookmark');

  await page.locator('#browser-new-tab').click();
  const list = page.locator('#browser-bookmarks');
  await expect(list.getByRole('button')).toHaveText(['Test site']);
  await screenshotBothThemes(page, 'browser-bookmarks');
  await list.getByRole('button', { name: 'Test site' }).click();
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect(tabButtons(page)).toHaveCount(2);

  await app.close();
  const second = await openApp({ ...session, appArgs: [...session.appArgs, site.trustFlag] });
  try {
    await expect(second.page.locator('#browser-bookmarks').getByRole('button')).toHaveText([
      'Test site',
    ]);
    // Pressed again, the star forgets it.
    await second.page.locator('#browser-bookmarks').getByRole('button').click();
    await expect(second.page.locator('#browser-bookmark')).toHaveAttribute('aria-pressed', 'true');
    await second.page.locator('#browser-bookmark').click();
    await expect(second.page.locator('#browser-bookmark')).toHaveAttribute('aria-pressed', 'false');
  } finally {
    await second.app.close();
  }
});
