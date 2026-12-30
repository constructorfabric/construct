import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import type { ElectronApplication, Page } from '@playwright/test';
import { ask, assistant, configure, input, test as chatTest } from './chat-helpers';
import {
  expect,
  launchApp,
  openApp,
  recordDownloads,
  recordNavigations,
  recordOpenedLinks,
} from './fixtures';
import { closedPort, cookieNames, inPage, paths, siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';
import type { Provider } from './provider';
import { screenshotBothThemes, screenshotWindowBothThemes } from './screenshots';

// The chat's tests, with a local site whose certificate the app accepts unless `trust` is off.
const test = chatTest.extend<{ site: Site; trust: boolean }>({
  trust: [true, { option: true }],
  site: siteFixture,
  app: async ({ session, site, trust }, use) => {
    const app = await launchApp({
      ...session,
      appArgs: trust ? [...session.appArgs, site.trustFlag] : session.appArgs,
      env: { ...session.env, CONSTRUCT_GLASSHOUSE_URL: '' },
    });
    try {
      await use(app);
    } finally {
      // A test that restarts the app has closed this one already.
      await app.close().catch(() => undefined);
    }
  },
});

const panel = (page: Page) => page.locator('#link-panel');
const address = (page: Page) => page.locator('#link-panel-address');
const problem = (page: Page) => page.locator('#link-panel-problem');
const windows = (app: ElectronApplication) =>
  app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length);

/** Has the model answer with these links, asks it, and clicks the first one. */
async function openFromChat(
  page: Page,
  provider: Provider,
  links: readonly { name: string; href: string }[],
): Promise<void> {
  provider.script = {
    chunks: [links.map(({ name, href }) => `[${name}](${href})`).join(' ')],
    pauseMs: 0,
  };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  await assistant(page)
    .getByRole('link', { name: links[0]?.name ?? '' })
    .click();
}

/** The width of the chat's input, which follows the chat's own. */
const chatWidth = (page: Page) => () =>
  input(page).evaluate((element) => element.getBoundingClientRect().width);

test('a link of an answer opens beside the chat, which keeps what is typed and still sends', async ({
  app,
  page,
  provider,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  await screenshotBothThemes(page, 'link-panel-closed');
  provider.script = { chunks: [`See [second](${site.url}/second).`], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  await input(page).fill('a draft');
  await assistant(page).getByRole('link', { name: 'second' }).click();

  await expect(panel(page)).toBeVisible();
  await expect(address(page)).toHaveText(`${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');
  // The chat is still there, beside the page, with what was typed.
  await expect(input(page)).toHaveValue('a draft');
  await expect(input(page)).toBeEditable();
  expect(await outside()).toEqual([]);
  expect(await windows(app)).toBe(1);
  // The page is on the left and the chat on its right, as on the Browser page.
  const [panelBox, chatBox] = await Promise.all([
    panel(page).boundingBox(),
    page.locator('#chat-input').boundingBox(),
  ]);
  expect((panelBox?.x ?? Infinity) + (panelBox?.width ?? 0)).toBeLessThanOrEqual(chatBox?.x ?? 0);
  await screenshotWindowBothThemes(app, page, 'link-panel-open');

  // The chat sends with the page open, and the page stays where it is.
  await input(page).press('Enter');
  await expect(assistant(page)).toHaveCount(2);
  await expect(input(page)).toHaveValue('');
  await expect(address(page)).toHaveText(`${site.url}/second`);
});

test('a slow page shows that it is loading', async ({ page, provider, site }) => {
  await openFromChat(page, provider, [{ name: 'slow', href: `${site.url}/slow` }]);
  await expect(panel(page).getByLabel('Loading')).toBeVisible();
  await screenshotBothThemes(page, 'link-panel-loading');
  site.releaseSlow();
  await expect(panel(page).getByLabel('Loading')).toBeHidden();
});

test('a second link opens in the same panel, and so does a new window of the page', async ({
  app,
  page,
  provider,
  site,
}) => {
  await openFromChat(page, provider, [
    { name: 'home', href: `${site.url}/` },
    { name: 'third', href: `${site.url}/third` },
  ]);
  await expect(address(page)).toHaveText(`${site.url}/`);
  await inPage(app, site.url, "document.getElementById('blank').click()");
  await expect(address(page)).toHaveText(`${site.url}/second`);
  await panel(page).getByRole('button', { name: 'Back' }).click();
  await expect(address(page)).toHaveText(`${site.url}/`);
  await inPage(app, site.url, "document.getElementById('open').click()");
  await expect(address(page)).toHaveText(`${site.url}/second`);

  await assistant(page).getByRole('link', { name: 'third' }).click();
  await expect(address(page)).toHaveText(`${site.url}/third`);
  await expect(panel(page)).toHaveCount(1);
  expect(await windows(app)).toBe(1);
});

test('Back, Forward and Reload move the page, and Close gives the chat back its width', async ({
  app,
  page,
  provider,
  site,
}) => {
  provider.script = { chunks: [`[home](${site.url}/)`], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  // Compare the same composer layout. The Stop button takes space while an answer streams.
  await expect(assistant(page).getByRole('link', { name: 'home' })).toBeVisible();
  await expect(page.locator('#chat-stop-button')).toBeHidden();
  const before = await chatWidth(page)();
  await assistant(page).getByRole('link', { name: 'home' }).click();
  await inPage(app, site.url, "document.getElementById('blank').click()");
  await expect(address(page)).toHaveText(`${site.url}/second`);
  expect(await chatWidth(page)()).toBeLessThan(before);

  await panel(page).getByRole('button', { name: 'Back' }).click();
  await expect(address(page)).toHaveText(`${site.url}/`);
  await panel(page).getByRole('button', { name: 'Forward' }).click();
  await expect(address(page)).toHaveText(`${site.url}/second`);
  const loads = paths(site).filter((p) => p === '/second').length;
  await panel(page).getByRole('button', { name: 'Reload' }).click();
  await expect.poll(() => paths(site).filter((p) => p === '/second').length).toBe(loads + 1);

  await panel(page).getByRole('button', { name: 'Close' }).click();
  await expect(panel(page)).toBeHidden();
  // The chat is as wide as before the link opened.
  await expect.poll(chatWidth(page)).toBe(before);
  // The page went, with its history.
  expect(
    await app.evaluate(
      ({ webContents }, base) =>
        webContents.getAllWebContents().some((c) => c.getURL().startsWith(base)),
      site.url,
    ),
  ).toBe(false);
});

test('a page that cannot open says why, and Reload tries it again', async ({
  page,
  provider,
  site,
}) => {
  const closed = await closedPort();
  await openFromChat(page, provider, [
    { name: 'flaky', href: `${site.url}/flaky` },
    { name: 'refused', href: `https://127.0.0.1:${closed}/` },
  ]);
  // The first request of this address is cut off; Reload asks again, and the second is answered.
  await expect(problem(page)).toHaveText(/^The page cannot open\.\s*Reload$/);
  expect(paths(site).filter((p) => p === '/flaky')).toHaveLength(1);
  await screenshotBothThemes(page, 'link-panel-failed');
  await problem(page).getByRole('button', { name: 'Reload' }).click();
  await expect(problem(page)).toBeHidden();
  expect(paths(site).filter((p) => p === '/flaky')).toHaveLength(2);

  // Nothing listens on this port: the connection is refused.
  await assistant(page).getByRole('link', { name: 'refused' }).click();
  await expect(problem(page)).toContainText('the site refused the connection');
});

test.describe('with a site whose certificate is not trusted', () => {
  test.use({ trust: false });

  test('the page says that the certificate is not trusted', async ({ page, provider, site }) => {
    await openFromChat(page, provider, [{ name: 'home', href: `${site.url}/` }]);
    await expect(problem(page)).toContainText('certificate is not trusted');
    // The handshake failed: the site never saw a request.
    expect(site.hits).toEqual([]);
  });
});

test('Back and Forward after a failed load clear the error and show the page', async ({
  app,
  page,
  provider,
  site,
}) => {
  const closed = await closedPort();
  await openFromChat(page, provider, [
    { name: 'second', href: `${site.url}/second` },
    { name: 'refused', href: `https://127.0.0.1:${closed}/` },
  ]);
  // Back needs the page in the history: a link opened while the page still loads takes its place.
  await expect.poll(() => inPage(app, site.url, 'document.title')).toBe('Test site');
  await assistant(page).getByRole('link', { name: 'refused' }).click();
  await expect(problem(page)).toBeVisible();
  await panel(page).getByRole('button', { name: 'Back' }).click();
  await expect(problem(page)).toBeHidden();
  await expect(address(page)).toHaveText(`${site.url}/second`);
  await panel(page).getByRole('button', { name: 'Forward' }).click();
  await expect(problem(page)).toBeVisible();
});

test('a page or a redirect cannot take the panel to a non-web address, and a window cannot open one', async ({
  app,
  page,
  provider,
  site,
}) => {
  await openFromChat(page, provider, [
    { name: 'second', href: `${site.url}/second` },
    { name: 'to mail', href: `${site.url}/to-mail` },
    { name: 'to file', href: `${site.url}/to-file` },
  ]);
  await expect.poll(() => inPage(app, site.url, 'document.title')).toBe('Test site');
  const urls = () =>
    app.evaluate(({ webContents }) => webContents.getAllWebContents().map((c) => c.getURL()));
  const navigations = await recordNavigations(app, site.url);

  await inPage(app, site.url, "location.href = 'mailto:someone@example.com'; 1");
  await expect
    .poll(navigations)
    .toEqual([{ event: 'will-navigate', url: 'mailto:someone@example.com', prevented: true }]);
  await expect(address(page)).toHaveText(`${site.url}/second`);

  await inPage(
    app,
    site.url,
    "window.open('file:///etc/hosts'); window.open('about:blank'); window.open('mailto:someone@example.com'); 1",
  );
  await page.waitForTimeout(500);
  expect(await windows(app)).toBe(1);
  await expect(address(page)).toHaveText(`${site.url}/second`);

  // A redirect to a mail address is stopped by the product's guard; one to a file never gets as
  // far as the guard: Chromium refuses it.
  for (const name of ['to mail', 'to file']) {
    await assistant(page).getByRole('link', { name }).click();
  }
  await expect.poll(() => paths(site)).toEqual(expect.arrayContaining(['/to-mail', '/to-file']));
  await expect.poll(navigations).toEqual([
    { event: 'will-navigate', url: 'mailto:someone@example.com', prevented: true },
    { event: 'will-redirect', url: 'mailto:someone@example.com', prevented: true },
  ]);
  expect(await urls()).not.toContainEqual(expect.stringMatching(/^(file:\/\/\/etc|mailto:)/));
});

test('the page finds nothing of the app, may copy, and is refused other permissions without a prompt', async ({
  app,
  page,
  provider,
  site,
}) => {
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  expect(
    await inPage(
      app,
      site.url,
      '[typeof window.constructAgent, typeof require, typeof process, typeof module].join()',
    ),
  ).toBe('undefined,undefined,undefined,undefined');
  expect(await inPage(app, site.url, 'Notification.requestPermission()')).toBe('denied');
  expect(
    await inPage(
      app,
      site.url,
      `Promise.all(['clipboard-write', 'camera', 'microphone', 'geolocation', 'notifications'].map(
        (name) => navigator.permissions.query({ name }).then((status) => status.state)))`,
    ),
  ).toEqual(['granted', 'denied', 'denied', 'denied', 'denied']);
  await expect(panel(page)).toBeVisible();
});

test('a page with something unsaved asks before it is left, and stays when told to', async ({
  app,
  page,
  provider,
  site,
}) => {
  await openFromChat(page, provider, [
    { name: 'form', href: `${site.url}/form` },
    { name: 'third', href: `${site.url}/third` },
  ]);
  // The question is answered by the test: Stay first, then Leave.
  await app.evaluate(({ dialog }) => {
    const answers = [1, 0];
    const asked: string[] = [];
    Object.assign(globalThis, { leaveQuestions: asked });
    dialog.showMessageBoxSync = ((_window: unknown, options: { message: string }) => {
      asked.push(options.message);
      return answers.shift() ?? 0;
    }) as typeof dialog.showMessageBoxSync;
  });
  const asked = () => app.evaluate(() => Reflect.get(globalThis, 'leaveQuestions') as string[]);
  // Typing is what lets a page ask.
  await inPage(app, site.url, "document.getElementById('field').value = 'unsaved'; 1");

  await assistant(page).getByRole('link', { name: 'third' }).click();
  await expect.poll(asked).toEqual(['Leave this page?']);
  await page.waitForTimeout(500);
  await expect(address(page)).toHaveText(`${site.url}/form`);
  expect(paths(site)).not.toContain('/third');

  await assistant(page).getByRole('link', { name: 'third' }).click();
  await expect(address(page)).toHaveText(`${site.url}/third`);
  expect(await asked()).toEqual(['Leave this page?', 'Leave this page?']);
});

test('a page that closes itself closes the panel', async ({ app, page, provider, site }) => {
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  await inPage(app, site.url, 'window.close(); 1');
  await expect(panel(page)).toBeHidden();
  expect(await windows(app)).toBe(1);
});

test('when the page process is killed the panel says so and Reload brings the page back', async ({
  app,
  page,
  provider,
  site,
}) => {
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  await expect.poll(() => inPage(app, site.url, 'document.title')).toBe('Test site');
  await app.evaluate(({ webContents }, base) => {
    webContents
      .getAllWebContents()
      .find((c) => c.getURL().startsWith(base))
      ?.forcefullyCrashRenderer();
  }, site.url);
  await expect(problem(page)).toContainText('stopped working');
  await problem(page).getByRole('button', { name: 'Reload' }).click();
  await expect(problem(page)).toBeHidden();
  expect(await inPage(app, site.url, 'document.title')).toBe('Test site');
});

test('Open in system browser hands the page’s address over', async ({
  app,
  page,
  provider,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  await expect(address(page)).toHaveText(`${site.url}/second`);
  await panel(page).getByRole('button', { name: 'Open in system browser' }).click();
  await expect.poll(outside).toEqual([`${site.url}/second`]);
});

test('the page keeps its own cookies after a restart, apart from Glasshouse, and does not name Construct', async ({
  app,
  page,
  provider,
  session,
  site,
}) => {
  await openFromChat(page, provider, [{ name: 'cookie', href: `${site.url}/cookie` }]);
  await expect.poll(() => paths(site)).toContain('/cookie');
  await expect.poll(() => cookieNames(app, 'persist:links')).toEqual(['remembered']);
  expect(await cookieNames(app, 'persist:glasshouse')).toEqual([]);
  expect(await cookieNames(app, '')).toEqual([]);
  const hit = site.hits.find((h) => h.path === '/cookie');
  expect(hit?.userAgent).toContain('Chrome/');
  expect(hit?.userAgent).not.toContain('Construct');
  expect(hit?.userAgent).not.toContain('Electron');
  await app.evaluate(({ session }) => session.fromPartition('persist:links').cookies.flushStore());
  await app.close();

  const second = await openApp({
    ...session,
    env: { ...session.env, CONSTRUCT_GLASSHOUSE_URL: '' },
    appArgs: [...session.appArgs, site.trustFlag],
  });
  try {
    // The window opens a link the way the chat does.
    await second.page.evaluate((url) => window.constructAgent.openInPanel(url), `${site.url}/echo`);
    await expect.poll(() => paths(site)).toContain('/echo');
    expect(site.hits.find((h) => h.path === '/echo')?.cookie).toBe('remembered=yes');
  } finally {
    await second.app.close();
  }
});

test('a download is not saved, and the panel says so', async ({ app, page, provider, site }) => {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-save-'));
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  await expect.poll(() => paths(site)).toContain('/second');
  // The download is offered a place to save to: the file must still not appear.
  const downloads = await recordDownloads(app, 'persist:links', dir);
  await inPage(app, site.url, "location.href = '/download'");
  await expect(page.locator('#link-panel-download')).toBeVisible();
  expect(await downloads()).toEqual([true]);
  expect(readdirSync(dir)).toEqual([]);
  rmSync(dir, { recursive: true, force: true });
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
  provider,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  const base = signIn(site);
  await openFromChat(page, provider, [{ name: 'sign in', href: `${base}/passkey` }]);
  const notice = page.locator('#link-panel-passkey');
  await inPage(app, base, "document.getElementById('sign-in').click()");
  await expect(notice).toBeVisible();
  await expect(notice).toContainText(
    'This page asks for a passkey, which this window cannot use yet.',
  );
  // Two lines at most by default: the details are a click away.
  const details = page.locator('#link-panel-passkey-details');
  await expect(details).toBeHidden();
  expect((await notice.boundingBox())?.height).toBeLessThan(MAX_NOTICE_HEIGHT);
  await screenshotBothThemes(page, 'link-panel-passkey');
  const toggle = notice.getByRole('button', { name: 'Details' });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(details).toBeVisible();
  await expect(details).toContainText('A USB security key that asks for no PIN works here');
  await expect(details).toContainText('signed build');
  await screenshotBothThemes(page, 'link-panel-passkey-details');
  // The keyboard opens and closes it too.
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(details).toBeHidden();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await page.keyboard.press('Space');
  await expect(details).toBeVisible();
  await toggle.click();
  await expect(details).toBeHidden();

  // The system browser gets the page that asked, through the same gate as the bar's button.
  await notice.getByRole('button', { name: 'Open in system browser' }).click();
  await expect.poll(outside).toEqual([`${base}/passkey`]);

  // The page leaves, and so does the sentence about it.
  await inPage(app, base, "location.href = '/second'");
  await expect(address(page)).toHaveText(`${base}/second`);
  await expect(notice).toBeHidden();
});

/** A security key plugged in by USB that holds a passkey of this site, made by the page itself. */
async function pluggedKey(app: ElectronApplication, base: string): Promise<void> {
  await inPage(app, base, '1');
  await app.evaluate(async ({ webContents }, base) => {
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    if (contents === undefined) {
      throw new Error(`no page at ${base}`);
    }
    // The page of the panel is not the window that has the focus, which WebAuthn wants.
    await contents.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true });
    await contents.debugger.sendCommand('WebAuthn.enable', { enableUI: false });
    await contents.debugger.sendCommand('WebAuthn.addVirtualAuthenticator', {
      options: {
        protocol: 'ctap2',
        ctap2Version: 'ctap2_1',
        transport: 'usb',
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });
    await contents.executeJavaScript(
      `navigator.credentials.create({ publicKey: {
        challenge: new Uint8Array(32),
        rp: { id: 'localhost', name: 'Test site' },
        user: { id: new Uint8Array([1]), name: 'alice@example.com', displayName: 'Alice' },
        pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
        authenticatorSelection: { residentKey: 'required', userVerification: 'preferred' },
      } })`,
      true,
    );
  }, base);
}

/** What the next question of the panel's window about an account is answered with, and what it was. */
async function answerAccountQuestion(app: ElectronApplication, button: number): Promise<void> {
  await app.evaluate(({ dialog }, button) => {
    const asked: unknown[] = [];
    Object.assign(globalThis, { accountQuestions: asked });
    dialog.showMessageBox = ((_window: unknown, options: unknown) => {
      asked.push(options);
      return Promise.resolve({ response: button, checkboxChecked: false });
    }) as typeof dialog.showMessageBox;
  }, button);
}

const accountQuestions = (app: ElectronApplication) =>
  app.evaluate(() => Reflect.get(globalThis, 'accountQuestions') as unknown[]);

test('a passkey on a security key signs in as the account the person chooses', async ({
  app,
  page,
  provider,
  site,
}) => {
  const base = signIn(site);
  await openFromChat(page, provider, [{ name: 'sign in', href: `${base}/passkey` }]);
  await pluggedKey(app, base);
  await answerAccountQuestion(app, 0);
  await inPage(app, base, "document.getElementById('sign-in').click()");
  await expect.poll(() => inPage(app, base, 'window.outcome')).toBe('signed in');
  expect(await accountQuestions(app)).toMatchObject([
    { message: 'Sign in to localhost as', buttons: ['Alice (alice@example.com)', 'Cancel'] },
  ]);
  // The request is over, and so is the sentence about it.
  await expect(page.locator('#link-panel-passkey')).toBeHidden();
});

test('a passkey on a security key is not used when the person cancels', async ({
  app,
  page,
  provider,
  site,
}) => {
  const base = signIn(site);
  await openFromChat(page, provider, [{ name: 'sign in', href: `${base}/passkey` }]);
  await pluggedKey(app, base);
  // The second button is Cancel.
  await answerAccountQuestion(app, 1);
  await inPage(app, base, "document.getElementById('sign-in').click()");
  await expect.poll(() => inPage(app, base, 'window.outcome')).toBe('NotAllowedError');
  expect(await accountQuestions(app)).toHaveLength(1);
});

test('Open in system browser gives the address the person opened, not a step of a sign-in', async ({
  app,
  page,
  provider,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  const base = signIn(site);
  // The link redirects to a page that posts a form by itself, and the panel ends on the step that
  // only a POST reaches: opened as it is in another browser, that address is refused.
  await openFromChat(page, provider, [{ name: 'ticket', href: `${base}/flow-start` }]);
  await expect(address(page)).toHaveText(`${base}/flow-step`);
  // The page is the answer to the POST: a GET to the same address is refused by the site.
  expect(await inPage(app, base, "document.querySelector('h1')?.textContent")).toBe('Sign in');

  await panel(page).getByRole('button', { name: 'Open in system browser' }).click();
  await expect.poll(outside).toEqual([`${base}/flow-start`]);

  // The sentence about a passkey has the same button, and gives the same address.
  await inPage(app, base, "document.getElementById('sign-in').click()");
  await page
    .locator('#link-panel-passkey')
    .getByRole('button', { name: 'Open in system browser' })
    .click();
  await expect.poll(outside).toEqual([`${base}/flow-start`, `${base}/flow-start`]);
});

test('the panel stays while another page of the app is open', async ({ page, provider, site }) => {
  await openFromChat(page, provider, [{ name: 'second', href: `${site.url}/second` }]);
  await expect.poll(() => paths(site)).toContain('/second');
  await page.getByRole('button', { name: 'Memory', exact: true }).click();
  await expect(panel(page)).toBeHidden();
  await page.locator('#chat-new').click();
  await expect(address(page)).toHaveText(`${site.url}/second`);
  expect(paths(site).filter((p) => p === '/second')).toHaveLength(1);
});

test('a construct:// page opens beside the chat with its own history, and a web page replaces it', async ({
  app,
  page,
  provider,
  site,
}) => {
  const outside = await recordOpenedLinks(app);
  await openFromChat(page, provider, [
    { name: 'tracker', href: 'construct://time-tracker' },
    { name: 'plan', href: 'construct://plan' },
    { name: 'projects', href: 'construct://projects' },
    { name: 'ticket', href: `${site.url}/second` },
  ]);
  const body = page.locator('#link-panel-page');
  await expect(address(page)).toHaveText('construct://time-tracker');
  await expect(body).toBeVisible();
  await expect(body.getByRole('heading', { name: 'My tracker' })).toBeVisible();
  await expect(panel(page).getByRole('button', { name: 'Back' })).toBeDisabled();
  await expect(panel(page).getByRole('button', { name: 'Open in system browser' })).toHaveCount(0);
  await screenshotBothThemes(page, 'link-panel-construct-page');

  await assistant(page).getByRole('link', { name: 'plan' }).click();
  await expect(address(page)).toHaveText('construct://plan');
  await expect(body.getByRole('heading', { name: 'My plan' })).toBeVisible();
  await panel(page).getByRole('button', { name: 'Back' }).click();
  await expect(address(page)).toHaveText('construct://time-tracker');
  await panel(page).getByRole('button', { name: 'Forward' }).click();
  await expect(address(page)).toHaveText('construct://plan');
  await expect(panel(page).getByRole('button', { name: 'Forward' })).toBeDisabled();
  await expect(panel(page).getByRole('button', { name: 'Reload' })).toHaveCount(0);
  // A new page after Back drops what was ahead.
  await panel(page).getByRole('button', { name: 'Back' }).click();
  await assistant(page).getByRole('link', { name: 'projects' }).click();
  await expect(address(page)).toHaveText('construct://projects');
  await expect(body.getByRole('heading', { name: 'Projects' })).toBeVisible();
  await expect(panel(page).getByRole('button', { name: 'Forward' })).toBeDisabled();

  // A ticket link takes the panel from the page of the app.
  await assistant(page).getByRole('link', { name: 'ticket' }).click();
  await expect(address(page)).toHaveText(`${site.url}/second`);
  await expect(body).toHaveCount(0);
  await expect.poll(() => paths(site)).toContain('/second');
  await assistant(page).getByRole('link', { name: 'plan' }).click();
  await expect(address(page)).toHaveText('construct://plan');
  await panel(page).getByRole('button', { name: 'Close' }).click();
  await expect(panel(page)).toHaveCount(0);
  expect(await outside()).toEqual([]);
});

test('a link to an address the app does not have stays plain text', async ({ page, provider }) => {
  provider.script = { chunks: ['[nowhere](construct://nowhere)'], pauseMs: 0 };
  await configure(page, { address: provider.url });
  await ask(page, 'where');
  await expect(assistant(page).getByText('nowhere')).toBeVisible();
  await expect(assistant(page).getByRole('link', { name: 'nowhere' })).toHaveCount(0);
  await expect(panel(page)).toHaveCount(0);
});
