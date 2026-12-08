import { _electron as electron } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { test as chatTest } from './chat-helpers';
import { expect } from './fixtures';
import { paths, siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';

// A link that the system hands to the app, as macOS does for an app that is a web browser, with a
// local site whose certificate the app accepts.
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
      await app.close().catch(() => undefined);
    }
  },
});

const addressBar = (page: Page) => page.locator('#browser-address');
const sidebar = (page: Page) => page.getByRole('navigation', { name: 'Pages' });

/** What macOS does: the app is told that the system opened a link with it. */
async function handOver(app: ElectronApplication, url: string): Promise<void> {
  await app.evaluate(({ app: electronApp }, address) => {
    electronApp.emit('open-url', { preventDefault: () => undefined }, address);
  }, url);
}

test('a link that the system opens with the app opens in the Browser page, whatever page the app is on', async ({
  app,
  page,
  site,
}) => {
  await handOver(app, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  await expect.poll(() => paths(site)).toContain('/second');

  // From another page the app comes back to the Browser page, and the link opens in a tab of its own.
  await sidebar(page).getByRole('button', { name: 'Memory', exact: true }).click();
  await expect(page.locator('#browser')).toHaveCount(0);
  await handOver(app, `${site.url}/third`);
  await expect(sidebar(page).getByRole('button', { name: 'Browser', exact: true })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await expect(addressBar(page)).toHaveValue(`${site.url}/third`);
  await expect(page.locator('#chat-dock')).toHaveAttribute('data-mode', 'side');
  await expect(page.locator('#browser-tabs > li:not(:last-child)')).toHaveCount(2);
});

test('only a web address that the system hands over opens anything', async ({
  app,
  page,
  site,
}) => {
  for (const url of [
    'file:///etc/hosts',
    'javascript:window.scriptRan=true',
    'mailto:a@b.example',
  ]) {
    await handOver(app, url);
  }
  await handOver(app, `${site.url}/second`);
  await expect(addressBar(page)).toHaveValue(`${site.url}/second`);
  // Only that one page was made, and nothing but the app's own page and it is open.
  await expect(page.locator('#browser-tabs > li:not(:last-child)')).toHaveCount(1);
  expect(
    await app.evaluate(({ webContents }) =>
      webContents
        .getAllWebContents()
        .map((contents) => contents.getURL())
        .filter((url) => /^(mailto|javascript):|^file:\/\/\/etc/.test(url)),
    ),
  ).toEqual([]);
});
