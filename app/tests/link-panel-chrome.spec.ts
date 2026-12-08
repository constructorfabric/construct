import type { ElectronApplication, Page } from '@playwright/test';
import { SYNTHETIC_PASSWORD, writeChromeProfiles } from '../unit/synthetic-chrome';
import {
  SESSION_VALUE,
  SSO_VALUE,
  focusPage,
  hosts,
  keychainFixture,
  launchWithKeychain,
  signedInChrome,
} from './chrome-helpers';
import type { Keychain } from './chrome-helpers';
import { expect, test as base, windowText } from './fixtures';
import { cookieNames, inPage, paths, siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';
import { screenshotBothThemes } from './screenshots';
import { chromeDataDir } from '../src/chrome-session';

/**
 * Copying the person's Chrome sign-in into the panel. Chrome here is a made-up profile in the test's
 * own home folder, with a password that belongs to no one, and the "Keychain" is a script that
 * prints it (an app that is not packaged takes another tool for it): nothing of the machine's own
 * Chrome or Keychain is read. The site is a stand-in on this machine, and its sign-in is on another
 * host, as a single sign-on's is.
 */

const test = base.extend<{ site: Site; keychain: Keychain }>({
  site: siteFixture,
  keychain: keychainFixture,
  app: async ({ session, site, keychain }, use) => {
    const app = await launchWithKeychain(session, site, keychain);
    try {
      await use(app);
    } finally {
      await app.close().catch(() => undefined);
    }
  },
});

const notice = (page: Page) => page.locator('#link-panel-passkey');
const outcome = (page: Page) => page.locator('#link-panel-chrome');
const address = (page: Page) => page.locator('#link-panel-address');
const useChrome = (page: Page) => page.getByRole('button', { name: 'Use my Chrome sign-in' });

/** Opens the site's page in the panel; its sign-in is a page of the identity provider that asks for a passkey. */
async function toPasskeyPage(page: Page, app: ElectronApplication, site: Site): Promise<void> {
  const { app: base, idp } = hosts(site);
  // The app starts on the Browser page; the link panel stands beside the chat.
  await page.locator('#chat-new').click();
  await page.evaluate((url) => window.constructAgent.openInPanel(url), `${base}/account`);
  await expect(address(page)).toHaveText(`${idp}/idp-sign-in`);
  // The panel's page is not the window that has the focus, which WebAuthn wants.
  await inPage(app, idp, '1');
  await focusPage(app, idp);
  await inPage(app, idp, "document.getElementById('sign-in').click()");
  await expect(notice(page)).toBeVisible();
}

test.describe('on macOS', () => {
  test.skip(process.platform !== 'darwin', 'Chrome’s key is in the macOS Keychain.');

  test('a click copies the Chrome sign-in for the sites of the sign-in, and the page opens signed in', async ({
    app,
    keychain,
    page,
    session,
    site,
  }) => {
    signedInChrome(session);
    await toPasskeyPage(page, app, site);
    const { app: base } = hosts(site);

    // Offered with the sites it names, and nothing is read before the click.
    await expect(useChrome(page)).toBeVisible();
    await expect(page.locator('#link-panel-chrome-offer')).toContainText(
      'localhost, idp.localhost',
    );
    expect(keychain.asked()).toBe(0);
    await expect(outcome(page)).toBeHidden();
    await screenshotBothThemes(page, 'link-panel-chrome-offer');

    await useChrome(page).click();
    await expect(address(page)).toHaveText(`${base}/account`);
    await expect
      .poll(() => inPage(app, base, "document.querySelector('h1')?.textContent"))
      .toBe('Signed in as Test Person');
    expect(keychain.asked()).toBe(1);
    // The site got the cookie of Chrome, with its value, and only the named sites' cookies came.
    expect(site.hits.at(-1)?.cookie).toContain(`app-session=${SESSION_VALUE}`);
    expect(paths(site).filter((p) => p === '/account')).toHaveLength(2);
    const names = await cookieNames(app, 'persist:links');
    expect(names).toEqual(expect.arrayContaining(['app-session', 'idp-sso']));
    expect(names).not.toContain('unrelated');
    // The app's own session got none, and the window shows the sentence and no value.
    expect(await cookieNames(app, '')).toEqual([]);
    await expect(outcome(page)).toContainText('Copied your sign-in for localhost, idp.localhost');
    await expect(outcome(page)).toContainText('profile Work');
    const text = await windowText(page);
    for (const secret of [SESSION_VALUE, SSO_VALUE, SYNTHETIC_PASSWORD]) {
      expect(text).not.toContain(secret);
    }
    await screenshotBothThemes(page, 'link-panel-chrome-done');

    await outcome(page).getByRole('button', { name: 'Dismiss' }).click();
    await expect(outcome(page)).toBeHidden();
  });

  test('when macOS gives no key, it says so, copies nothing, and a second try with Allow works', async ({
    app,
    keychain,
    page,
    session,
    site,
  }) => {
    signedInChrome(session);
    keychain.answer('exit 128');
    await toPasskeyPage(page, app, site);
    const { app: base, idp } = hosts(site);

    await useChrome(page).click();
    await expect(outcome(page)).toContainText("macOS did not give this app Chrome's key");
    await expect(outcome(page)).toContainText('Sign in with GitHub');
    await screenshotBothThemes(page, 'link-panel-chrome-keychain');
    expect(await cookieNames(app, 'persist:links')).toEqual([]);
    await expect(address(page)).toHaveText(`${idp}/idp-sign-in`);

    keychain.answer(`printf '%s\\n' '${SYNTHETIC_PASSWORD}'`);
    await useChrome(page).click();
    await expect(address(page)).toHaveText(`${base}/account`);
    await expect
      .poll(() => inPage(app, base, "document.querySelector('h1')?.textContent"))
      .toBe('Signed in as Test Person');
    expect(keychain.asked()).toBe(2);
  });

  test('without a Chrome, or a sign-in in it for these sites, it says so and asks the Keychain nothing', async ({
    app,
    keychain,
    page,
    session,
    site,
  }) => {
    await toPasskeyPage(page, app, site);
    await useChrome(page).click();
    await expect(outcome(page)).toContainText('Google Chrome has no profile on this Mac');
    await expect(outcome(page)).toContainText('system browser');

    // A Chrome that is signed in somewhere else only.
    writeChromeProfiles(chromeDataDir(session.homeDir), [
      {
        folder: 'Default',
        name: 'Work',
        cookies: [{ host: 'news.test', name: 'unrelated', value: 'x', expires: 4_000_000_000 }],
      },
    ]);
    await useChrome(page).click();
    await expect(outcome(page)).toContainText(
      'Chrome has no saved sign-in for localhost, idp.localhost',
    );
    expect(keychain.asked()).toBe(0);
    expect(await cookieNames(app, 'persist:links')).toEqual([]);
  });

  test('the system browser button is still there beside it', async ({
    app,
    page,
    session,
    site,
  }) => {
    signedInChrome(session);
    await toPasskeyPage(page, app, site);
    await expect(
      notice(page).getByRole('button', { name: 'Open in system browser' }),
    ).toBeVisible();
    await expect(notice(page).getByRole('button', { name: 'Use my Chrome sign-in' })).toBeVisible();
  });
});

test('where there is no Chrome key to read, the notice offers the system browser only', async ({
  app,
  page,
  site,
}) => {
  test.skip(process.platform === 'darwin', 'macOS offers the copy.');
  await toPasskeyPage(page, app, site);
  await expect(useChrome(page)).toHaveCount(0);
  await expect(page.locator('#link-panel-chrome-offer')).toHaveCount(0);
});
