import { settingsReply } from './dashboard-shared';
import { expect, openSettings, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

type State = 'connected' | 'not_connected' | 'not_installed';

const claudes = [
  {
    command: 'claude-memory',
    card: 'Your memory in Claude Code',
    connect: 'Connect to Claude Code',
    connected:
      'Connected. A new Claude Code session can read your memory, your Time tracker, your suggestions and your chats.',
    notInstalled: 'Claude Code is not installed on this computer.',
    failed: 'Claude Code could not be changed: ',
    refusal: 'Claude Code did not add Construct',
  },
  {
    command: 'claude-app-memory',
    card: 'Your memory in the Claude app',
    connect: 'Connect to the Claude app',
    connected:
      'Connected. Once the Claude app is quit and opened again, its chats can read your memory, your Time tracker, your suggestions and your chats.',
    notInstalled: 'The Claude app is not installed on this computer.',
    failed: 'The Claude app could not be changed: ',
    refusal: "the Claude app's settings are not a JSON object",
  },
] as const;

/**
 * A stand-in agent whose Claude Code and Claude app each have Construct or not, as the commands of
 * their cards leave them; `start` is the state of the one under test, the other is not connected.
 */
function claudeAgent(command: string, start: State, asked: string[]) {
  const states = new Map<string, State>([
    ['claude-memory', 'not_connected'],
    ['claude-app-memory', 'not_connected'],
    [command, start],
  ]);
  return (line: string): string => {
    const [, of, action] = /^(claude-(?:app-)?memory)-(get|connect|disconnect)$/.exec(line) ?? [];
    if (of !== undefined && action !== undefined) {
      if (of === command) asked.push(line);
      const state = states.get(of);
      if (action === 'connect' && state !== 'not_installed') states.set(of, 'connected');
      if (action === 'disconnect' && state !== 'not_installed') states.set(of, 'not_connected');
      return JSON.stringify({ state: states.get(of) });
    }
    if (line === 'settings-get') return settingsReply(true);
    if (line === 'dashboard-setup-status') {
      return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
    }
    return JSON.stringify({ status: 'running', version: '0.1.0', pid: 42, model: 'example' });
  };
}

for (const claude of claudes) {
  test(`one button connects Construct (${claude.card}) and the same card disconnects it`, async ({
    session,
  }) => {
    const asked: string[] = [];
    await withStandIn(session, claudeAgent(claude.command, 'not_connected', asked), async (page) => {
      await openSettings(page, 'Your data');
      const card = page.getByRole('region', { name: claude.card });
      await expect(card.locator(`#${claude.command}-state`)).toHaveCount(0);
      await card.getByRole('button', { name: claude.connect }).click();
      await expect(card.locator(`#${claude.command}-state`)).toHaveText(claude.connected);
      await screenshotBothThemes(page, `${claude.command}-connected`);

      await card.getByRole('button', { name: 'Disconnect' }).click();
      await expect(card.getByRole('button', { name: claude.connect })).toBeEnabled();
      await expect(card.locator(`#${claude.command}-state`)).toHaveCount(0);
      expect(asked).toEqual([
        `${claude.command}-get`,
        `${claude.command}-connect`,
        `${claude.command}-disconnect`,
      ]);
    });
  });

  test(`without it the card says so and nothing can be connected (${claude.card})`, async ({
    session,
  }) => {
    await withStandIn(session, claudeAgent(claude.command, 'not_installed', []), async (page) => {
      await openSettings(page, 'Your data');
      const card = page.getByRole('region', { name: claude.card });
      await expect(card.locator(`#${claude.command}-state`)).toHaveText(claude.notInstalled);
      await expect(card.getByRole('button', { name: claude.connect })).toBeDisabled();
      await screenshotBothThemes(page, `${claude.command}-not-installed`);
    });
  });

  test(`a refused connect shows the reason and can be tried again (${claude.card})`, async ({
    session,
  }) => {
    const agent = claudeAgent(claude.command, 'not_connected', []);
    await withStandIn(
      session,
      (line) =>
        line === `${claude.command}-connect`
          ? JSON.stringify({ error: claude.refusal })
          : agent(line),
      async (page) => {
        await openSettings(page, 'Your data');
        const card = page.getByRole('region', { name: claude.card });
        await card.getByRole('button', { name: claude.connect }).click();
        await expect(card.locator(`#${claude.command}-error`)).toHaveText(
          `${claude.failed}${claude.refusal}`,
        );
        await expect(card.getByRole('button', { name: claude.connect })).toBeEnabled();
        await screenshotBothThemes(page, `${claude.command}-refused`);
      },
    );
  });
}
