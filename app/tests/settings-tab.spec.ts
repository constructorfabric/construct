import type { Page } from '@playwright/test';
import { agentSources, settingsReply } from './dashboard-shared';
import { expect, openApp, openSettings, runningReply, test, withStandIn } from './fixtures';

const tab = (page: Page, name: string) => page.getByRole('tab', { name, exact: true });

/** An agent that was not answered yet and has no model; its first read is running once it started. */
function agentWithNoModel(): (line: string) => string {
  let started = false;
  return (line) => {
    if (line === 'settings-get') {
      return settingsReply(false, { supported: true, on: false }, false, {
        answered: false,
        sources: agentSources(true),
      });
    }
    if (line.startsWith('settings-set ')) {
      return settingsReply(true, { supported: true, on: true });
    }
    if (line.startsWith('dashboard-setup-')) {
      started ||= line.startsWith('dashboard-setup-start');
      const state = started ? 'reading_and_building' : 'idle';
      return JSON.stringify({ sessions: 0, text_bytes: 0, sent: 0, received: 0, state });
    }
    return runningReply({ model: 'not set' });
  };
}

test('Open Settings in the onboarding opens the Model tab, also when Settings is open on another one', async ({
  session,
}) => {
  await withStandIn(session, agentWithNoModel(), async (page) => {
    await page.locator('label#onboarding-start-yes').click();
    await page.locator('#onboarding-start-continue').click();
    await page.locator('#onboarding-pick label#consent-claude-code').click();
    await page.locator('#consent-allow').click();
    const toModel = page
      .locator('#onboarding-model')
      .getByRole('button', { name: 'Open Settings', exact: true });

    await toModel.click();
    await expect(tab(page, 'Model')).toHaveAttribute('aria-selected', 'true');

    // The chat is beside Settings now, with its button.
    await tab(page, 'Dashboard').click();
    await expect(tab(page, 'Dashboard')).toHaveAttribute('aria-selected', 'true');
    await toModel.click();
    await expect(tab(page, 'Model')).toHaveAttribute('aria-selected', 'true');
  });
});

for (const [target, name, other] of [
  ['settings', 'Connection', 'Model'],
  ['model', 'Model', 'Connection'],
] as const) {
  test(`tray:show ${target} opens the ${name} tab of Settings, whichever was open last`, async ({
    session,
  }) => {
    const { app, page } = await openApp(session);
    try {
      await openSettings(page, other);
      await page.getByRole('button', { name: 'My tracker', exact: true }).click();
      await expect(tab(page, other)).toHaveCount(0);
      await app.evaluate(({ BrowserWindow }, sent) => {
        BrowserWindow.getAllWindows()[0]?.webContents.send('tray:show', sent);
      }, target);
      await expect(tab(page, name)).toHaveAttribute('aria-selected', 'true');
    } finally {
      await app.close();
    }
  });
}

test('Settings of the sidebar opens on the tab that was open last', async ({ session }) => {
  const { app, page } = await openApp(session);
  try {
    await openSettings(page, 'Model');
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await expect(tab(page, 'Model')).toHaveAttribute('aria-selected', 'true');
  } finally {
    await app.close();
  }
});
