import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron, expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { stringEnv, writeStandInTool } from './fixtures';
import { screenshotBothThemes } from './screenshots';

const appDir = path.resolve(__dirname, '..');
const appVersion = (
  JSON.parse(readFileSync(path.join(appDir, 'package.json'), 'utf8')) as {
    version: string;
  }
).version;

/** A stand-in for the update server: it answers each request with `status` and the manifest of `version`. */
async function fakeUpdates(): Promise<{
  readonly address: string;
  readonly asked: string[];
  readonly answer: (status: number, version: string) => void;
  readonly close: () => Promise<void>;
}> {
  const asked: string[] = [];
  let status = 200;
  let version = '';
  const server = http.createServer((request, response) => {
    asked.push(request.url ?? '');
    response.writeHead(status, { 'content-type': 'application/json' });
    response.end(
      JSON.stringify({
        currentRelease: version,
        releases: [
          {
            version,
            updateTo: {
              version,
              name: `Construct v${version}`,
              pub_date: '2026-12-22T10:00:00.000Z',
              url: `${address}/darwin/arm64/Construct-darwin-arm64-${version}.zip`,
              notes: '',
            },
          },
        ],
      }),
    );
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  const address = `http://127.0.0.1:${port}/updates`;
  return {
    address,
    asked,
    answer: (nextStatus, nextVersion) => {
      status = nextStatus;
      version = nextVersion;
    },
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

/**
 * The app, with a private home and `CONSTRUCT_UPDATE_URL` set to `address`, the sidebar open. No
 * agent runs.
 */
async function launch(
  address: string,
  cleanup: string[],
): Promise<{ readonly app: ElectronApplication; readonly page: Page }> {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-update-'));
  cleanup.push(dir);
  const bin = writeStandInTool('id', 'echo "Ada Lovelace"');
  cleanup.push(bin);
  const app = await electron.launch({
    args: [appDir, '--no-sandbox', `--user-data-dir=${path.join(dir, 'data')}`],
    env: stringEnv({
      HOME: path.join(dir, 'home'),
      TMPDIR: dir,
      XDG_RUNTIME_DIR: dir,
      PATH: `${bin}${path.delimiter}${process.env.PATH ?? ''}`,
      CONSTRUCT_UPDATE_URL: address,
      CONSTRUCT_BROWSER_URL: '',
      CONSTRUCT_GLASSHOUSE_URL: '',
    }),
  });
  const page = await app.firstWindow();
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
  await page.locator('#sidebar-toggle').click();
  return { app, page };
}

const menuHasCheck = (app: ElectronApplication): Promise<boolean> =>
  app.evaluate(
    ({ Menu }) => Menu.getApplicationMenu()?.getMenuItemById('check-for-updates') != null,
  );

test.describe('app update', () => {
  const cleanup: string[] = [];
  test.afterAll(() => {
    for (const dir of cleanup) {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('a build without an update address shows no update item and no menu item', async () => {
    const { app, page } = await launch('', cleanup);
    try {
      await expect(page.locator('#sidebar-feedback')).toBeVisible();
      await expect(page.locator('#sidebar-update')).toHaveCount(0);
      expect(await menuHasCheck(app)).toBe(false);
    } finally {
      await app.close();
    }
  });

  test('the app checks its manifest at start, finds a newer version on a click, and says when the check fails', async () => {
    const updates = await fakeUpdates();
    try {
      updates.answer(200, appVersion);
      const { app, page } = await launch(updates.address, cleanup);
      try {
        const item = page.locator('#sidebar-update');
        await expect(item).toContainText('Up to date');
        expect(updates.asked).toContain(
          `/updates/${process.platform}/${process.arch}/RELEASES.json`,
        );
        expect(await menuHasCheck(app)).toBe(true);
        await screenshotBothThemes(page, 'update-current');

        updates.answer(200, '99.0.0');
        await item.click();
        await expect(item).toContainText('Version 99.0.0 is out');
        await screenshotBothThemes(page, 'update-available');

        updates.answer(500, '99.0.0');
        await app.evaluate(({ Menu }) =>
          Menu.getApplicationMenu()?.getMenuItemById('check-for-updates')?.click(),
        );
        await expect(item).toContainText('Update check failed');
        await screenshotBothThemes(page, 'update-failed');
      } finally {
        await app.close();
      }
    } finally {
      await updates.close();
    }
  });
});
