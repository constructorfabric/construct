import { writeFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { expect, openApp, test } from './fixtures';

// The menu bar icon is left out of test runs: the tests send the message its items send.
const show = (app: Awaited<ReturnType<typeof openApp>>['app'], target: string) =>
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
    const { app, page } = await openApp(session);
    try {
      await expect(heading(page, name)).toBeHidden();
      await show(app, target);
      await expect(heading(page, name)).toBeVisible();
    } finally {
      await app.close();
    }
  });
}

test('tray:show with an unknown target changes nothing', async ({ session }) => {
  const { app, page } = await openApp(session);
  try {
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await expect(heading(page, 'My tracker')).toBeVisible();
    await show(app, 'nowhere');
    await show(app, 'status');
    await expect(heading(page, 'Construct agent')).toBeVisible();
  } finally {
    await app.close();
  }
});

test('tray:show question shows the question from another page', async ({ session }) => {
  await session.stopAgent();
  writeFileSync(session.settingsFile, JSON.stringify({ version: 1 }), { mode: 0o600 });
  await session.startAgent();
  const { app, page } = await openApp(session);
  try {
    await expect(page.locator('html')).toHaveAttribute('data-consent-question', 'asking', {
      timeout: 30_000,
    });
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await page.getByRole('button', { name: 'Close the chat' }).click();
    await expect(page.locator('#onboarding-start')).toBeHidden();
    await show(app, 'question');
    await expect(page.locator('#onboarding-start')).toBeVisible();
  } finally {
    await app.close();
  }
});
