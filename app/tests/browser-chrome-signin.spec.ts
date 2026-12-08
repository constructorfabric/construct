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
import { cookieNames, inPage, siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';
import { chromeDataDir } from '../src/chrome-session';

/**
 * Copying the person's Chrome sign-in into the Browser page, which keeps its session on disk. Chrome
 * is a made-up profile in the test's own home folder and the "Keychain" a script that prints a
 * made-up password (see `chrome-helpers.ts`): nothing of the machine's own Chrome or Keychain is
 * read. The site is a stand-in on this machine, whose sign-in is on another host.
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

const notice = (page: Page) => page.locator('#browser-passkey');
const outcome = (page: Page) => page.locator('#browser-chrome');
// The button of each tab that shows it: the last item of the list is the button that adds a tab.
const tabButtons = (page: Page) =>
  page.locator('#browser-tabs > li:not(:last-child) > button:first-child');
const addressBar = (page: Page) => page.locator('#browser-address');
const useChrome = (page: Page) => page.getByRole('button', { name: 'Use my Chrome sign-in' });
const signedInPage = (app: ElectronApplication, base: string) =>
  inPage(app, base, "document.querySelector('h1')?.textContent");

async function go(page: Page, address: string): Promise<void> {
  await addressBar(page).fill(address);
  await addressBar(page).press('Enter');
}

/** Opens the site's page; its sign-in is a page of the identity provider that asks for a passkey. */
async function toPasskeyPage(page: Page, app: ElectronApplication, site: Site): Promise<void> {
  const { app: base, idp } = hosts(site);
  await go(page, `${base}/account`);
  await expect(addressBar(page)).toHaveValue(`${idp}/idp-sign-in`);
  await inPage(app, idp, '1');
  await focusPage(app, idp);
  await inPage(app, idp, "document.getElementById('sign-in').click()");
  await expect(notice(page)).toBeVisible();
}

test.describe('on macOS', () => {
  test.skip(process.platform !== 'darwin', 'Chrome’s key is in the macOS Keychain.');

  test('a click copies the Chrome sign-in into the browser’s session and the tab opens signed in', async ({
    app,
    keychain,
    page,
    session,
    site,
  }) => {
    signedInChrome(session);
    await toPasskeyPage(page, app, site);
    const { app: base } = hosts(site);

    // Offered beside the system browser, with the sites it names; nothing is read before the click.
    await expect(
      notice(page).getByRole('button', { name: 'Open in system browser' }),
    ).toBeVisible();
    await expect(useChrome(page)).toBeVisible();
    await expect(page.locator('#browser-chrome-offer')).toContainText('localhost, idp.localhost');
    expect(keychain.asked()).toBe(0);
    await expect(outcome(page)).toBeHidden();

    await useChrome(page).click();
    await expect(addressBar(page)).toHaveValue(`${base}/account`);
    await expect.poll(() => signedInPage(app, base)).toBe('Signed in as Test Person');
    expect(keychain.asked()).toBe(1);
    expect(site.hits.at(-1)?.cookie).toContain(`app-session=${SESSION_VALUE}`);

    // The cookies went to the browser's own session, which is on disk, and to no other; a site
    // that was not named stayed in Chrome.
    const names = await cookieNames(app, 'persist:browser');
    expect(names).toEqual(expect.arrayContaining(['app-session', 'idp-sso']));
    expect(names).not.toContain('unrelated');
    expect(await cookieNames(app, 'persist:links')).toEqual([]);
    expect(await cookieNames(app, '')).toEqual([]);

    await expect(outcome(page)).toContainText('Copied your sign-in for localhost, idp.localhost');
    await expect(outcome(page)).toContainText('profile Work');
    const text = await windowText(page);
    for (const secret of [SESSION_VALUE, SSO_VALUE, SYNTHETIC_PASSWORD]) {
      expect(text).not.toContain(secret);
    }
    await outcome(page).getByRole('button', { name: 'Dismiss' }).click();
    await expect(outcome(page)).toBeHidden();
  });

  test('the sign-in stays in the browser between runs, with no second question', async ({
    app,
    keychain,
    page,
    session,
    site,
  }) => {
    signedInChrome(session);
    await toPasskeyPage(page, app, site);
    const { app: base } = hosts(site);
    await useChrome(page).click();
    await expect.poll(() => signedInPage(app, base)).toBe('Signed in as Test Person');
    await app.close();

    const again = await launchWithKeychain(session, site, keychain);
    try {
      const window = await again.firstWindow();
      await expect(window.locator('#browser')).toBeVisible();
      await go(window, `${base}/account`);
      await expect(addressBar(window)).toHaveValue(`${base}/account`);
      await expect.poll(() => signedInPage(again, base)).toBe('Signed in as Test Person');
      expect(keychain.asked()).toBe(1);
    } finally {
      await again.close().catch(() => undefined);
    }
  });

  test('when macOS gives no key, the tab stays as it was, and a second try with Allow works', async ({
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
    expect(await cookieNames(app, 'persist:browser')).toEqual([]);
    await expect(addressBar(page)).toHaveValue(`${idp}/idp-sign-in`);

    keychain.answer(`printf '%s\\n' '${SYNTHETIC_PASSWORD}'`);
    await useChrome(page).click();
    await expect(addressBar(page)).toHaveValue(`${base}/account`);
    await expect.poll(() => signedInPage(app, base)).toBe('Signed in as Test Person');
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
    expect(await cookieNames(app, 'persist:browser')).toEqual([]);
  });

  test('the sentence and the sites belong to the tab they were for', async ({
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
    await expect(outcome(page)).toContainText('Sign in with GitHub');

    // Another tab, on a page of the site that needs no sign-in: it names its own site, and shows none of this.
    await page.locator('#browser-new-tab').click();
    await expect(outcome(page)).toBeHidden();
    await expect(useChrome(page)).toHaveCount(0);
    await go(page, `${base}/second`);
    await expect(addressBar(page)).toHaveValue(`${base}/second`);
    await expect(outcome(page)).toBeHidden();
    await expect(notice(page)).toBeHidden();

    // The first tab still has its page, its notice and its sentence.
    await tabButtons(page).first().click();
    await expect(addressBar(page)).toHaveValue(`${idp}/idp-sign-in`);
    await expect(outcome(page)).toContainText('Sign in with GitHub');
    expect(keychain.asked()).toBe(1);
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
  await expect(page.locator('#browser-chrome-offer')).toHaveCount(0);
});
