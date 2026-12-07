import { settingsReply } from './dashboard-shared';
import { expect, openSettings, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

/** A stand-in agent whose Claude Code has Construct or not, as the commands of the card leave it. */
function claudeAgent(start: 'connected' | 'not_connected' | 'no_claude_code', asked: string[]) {
  let state = start;
  return (line: string): string => {
    if (line.startsWith('claude-memory-')) {
      asked.push(line);
    }
    if (line === 'claude-memory-connect' && state !== 'no_claude_code') state = 'connected';
    if (line === 'claude-memory-disconnect' && state !== 'no_claude_code') state = 'not_connected';
    if (line.startsWith('claude-memory-')) return JSON.stringify({ state });
    if (line === 'settings-get') return settingsReply(true);
    if (line === 'dashboard-setup-status') {
      return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
    }
    return JSON.stringify({ status: 'running', version: '0.1.0', pid: 42, model: 'example' });
  };
}

test('one button connects Construct to Claude Code and the same card disconnects it', async ({
  session,
}) => {
  const asked: string[] = [];
  await withStandIn(session, claudeAgent('not_connected', asked), async (page) => {
    await openSettings(page, 'Your data');
    const card = page.getByRole('region', { name: 'Your memory in Claude Code' });
    await expect(card.locator('#claude-memory-state')).toHaveCount(0);
    await card.getByRole('button', { name: 'Connect to Claude Code' }).click();
    await expect(card.locator('#claude-memory-state')).toHaveText(
      'Connected. A new Claude Code session can read your memory.',
    );
    await screenshotBothThemes(page, 'claude-memory-connected');

    await card.getByRole('button', { name: 'Disconnect' }).click();
    await expect(card.getByRole('button', { name: 'Connect to Claude Code' })).toBeEnabled();
    await expect(card.locator('#claude-memory-state')).toHaveCount(0);
    expect(asked).toEqual([
      'claude-memory-get',
      'claude-memory-connect',
      'claude-memory-disconnect',
    ]);
  });
});

test('without Claude Code the card says so and nothing can be connected', async ({ session }) => {
  const asked: string[] = [];
  await withStandIn(session, claudeAgent('no_claude_code', asked), async (page) => {
    await openSettings(page, 'Your data');
    const card = page.getByRole('region', { name: 'Your memory in Claude Code' });
    await expect(card.locator('#claude-memory-state')).toHaveText(
      'Claude Code is not installed on this computer.',
    );
    await expect(card.getByRole('button', { name: 'Connect to Claude Code' })).toBeDisabled();
    await screenshotBothThemes(page, 'claude-memory-no-claude-code');
  });
});

test('a connect that Claude Code refuses shows the reason and can be tried again', async ({
  session,
}) => {
  const agent = claudeAgent('not_connected', []);
  await withStandIn(
    session,
    (line) =>
      line === 'claude-memory-connect'
        ? JSON.stringify({ error: 'Claude Code did not add Construct' })
        : agent(line),
    async (page) => {
      await openSettings(page, 'Your data');
      const card = page.getByRole('region', { name: 'Your memory in Claude Code' });
      await card.getByRole('button', { name: 'Connect to Claude Code' }).click();
      await expect(card.locator('#claude-memory-error')).toHaveText(
        'Claude Code could not be changed: Claude Code did not add Construct',
      );
      await expect(card.getByRole('button', { name: 'Connect to Claude Code' })).toBeEnabled();
      await screenshotBothThemes(page, 'claude-memory-refused');
    },
  );
});
