import { writeFileSync } from 'node:fs';
import type { ElectronApplication, Page } from '@playwright/test';
import { gridPlaces, settingsReply, widget } from './dashboard-shared';
import { expect, openApp, runningReply, test, withStandIn, type Session } from './fixtures';

// macOS starts with the private worker locked. Give these navigation tests an open
// worker's replies without requiring a real profile or Touch ID.
async function withTrayApp(
  session: Session,
  answered: boolean,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
): Promise<void> {
  if (process.platform === 'darwin') {
    return withStandIn(
      session,
      (line) => {
        if (line === 'settings-get') return settingsReply(true, undefined, false, { answered });
        if (line === 'dashboard-get')
          return JSON.stringify({
            document: gridPlaces([widget('tasks', 'task_list', [0, 0, 12, 11])]),
          });
        if (line === 'status') return runningReply({});
        return JSON.stringify({ error: 'unknown command' });
      },
      check,
    );
  }
  if (!answered) {
    await session.stopAgent();
    writeFileSync(session.settingsFile, JSON.stringify({ version: 1 }), { mode: 0o600 });
    await session.startAgent();
  }
  const { app, page } = await openApp(session);
  try {
    await check(page, app);
  } finally {
    await app.close();
  }
}

// The menu bar icon is left out of test runs: the tests send the message its items send.
const show = (app: ElectronApplication, target: string) =>
  app.evaluate(({ BrowserWindow }, name) => {
    BrowserWindow.getAllWindows()[0]?.webContents.send('tray:show', name);
  }, target);

// The Status page's own heading is the agent's name.
const heading = (page: Page, name: string) => page.getByRole('heading', { name, level: 1 });

for (const [target, name] of [
  ['status', 'Construct agent'],
  ['settings', 'Settings'],
  ['tracker', 'My tracker'],
] as const) {
  test(`tray:show ${target} opens the page ${name} from another page`, async ({ session }) => {
    await withTrayApp(session, true, async (page, app) => {
      await expect(heading(page, name)).toBeHidden();
      await show(app, target);
      await expect(heading(page, name)).toBeVisible();
    });
  });
}

test('tray:show with an unknown target changes nothing', async ({ session }) => {
  await withTrayApp(session, true, async (page, app) => {
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await expect(heading(page, 'My tracker')).toBeVisible();
    await show(app, 'nowhere');
    await show(app, 'status');
    await expect(heading(page, 'Construct agent')).toBeVisible();
  });
});

test('tray:show question shows the question from another page', async ({ session }) => {
  await withTrayApp(session, false, async (page, app) => {
    await expect(page.locator('html')).toHaveAttribute('data-consent-question', 'asking', {
      timeout: 30_000,
    });
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await page.getByRole('button', { name: 'Close the chat' }).click();
    await expect(page.locator('#onboarding-start')).toBeHidden();
    await show(app, 'question');
    await expect(page.locator('#onboarding-start')).toBeVisible();
  });
});
