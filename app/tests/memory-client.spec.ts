import { settingsReply } from './dashboard-shared';
import { expect, openSettings, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

type State = 'connected' | 'not_connected' | 'not_installed';

const clients = [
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
  {
    command: 'codex-memory',
    card: 'Your memory in Codex',
    connect: 'Connect to Codex',
    connected:
      'Connected. A new Codex session, in the terminal or in the ChatGPT app, can read your memory, your Time tracker, your suggestions and your chats.',
    notInstalled: 'Codex is not installed on this computer.',
    failed: 'Codex could not be changed: ',
    refusal: 'Codex did not add Construct',
  },
] as const;

/**
 * A stand-in agent whose Claude Code, Claude app and Codex each have Construct or not, as the
 * commands of their cards leave them; `start` is the state of the one under test, the others are
 * not connected.
 */
function clientAgent(command: string, start: State, asked: string[]) {
  const states = new Map<string, State>([
    ...clients.map(({ command: other }) => [other, 'not_connected'] as const),
    [command, start],
  ]);
  return (line: string): string => {
    const [, of, action] =
      /^(claude-(?:app-)?memory|codex-memory)-(get|connect|disconnect)$/.exec(line) ?? [];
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

for (const client of clients) {
  test(`one button connects Construct (${client.card}) and the same card disconnects it`, async ({
    session,
  }) => {
    const asked: string[] = [];
    await withStandIn(
      session,
      clientAgent(client.command, 'not_connected', asked),
      async (page) => {
        await openSettings(page, 'Your data');
        const card = page.getByRole('region', { name: client.card });
        await expect(card.locator(`#${client.command}-state`)).toHaveCount(0);
        await card.getByRole('button', { name: client.connect }).click();
        await expect(card.locator(`#${client.command}-state`)).toHaveText(client.connected);
        await screenshotBothThemes(page, `${client.command}-connected`);

        await card.getByRole('button', { name: 'Disconnect' }).click();
        await expect(card.getByRole('button', { name: client.connect })).toBeEnabled();
        await expect(card.locator(`#${client.command}-state`)).toHaveCount(0);
        expect(asked).toEqual([
          `${client.command}-get`,
          `${client.command}-connect`,
          `${client.command}-disconnect`,
        ]);
      },
    );
  });

  test(`without it the card says so and nothing can be connected (${client.card})`, async ({
    session,
  }) => {
    await withStandIn(session, clientAgent(client.command, 'not_installed', []), async (page) => {
      await openSettings(page, 'Your data');
      const card = page.getByRole('region', { name: client.card });
      await expect(card.locator(`#${client.command}-state`)).toHaveText(client.notInstalled);
      await expect(card.getByRole('button', { name: client.connect })).toBeDisabled();
      await screenshotBothThemes(page, `${client.command}-not-installed`);
    });
  });

  test(`a refused connect shows the reason and can be tried again (${client.card})`, async ({
    session,
  }) => {
    const agent = clientAgent(client.command, 'not_connected', []);
    await withStandIn(
      session,
      (line) =>
        line === `${client.command}-connect`
          ? JSON.stringify({ error: client.refusal })
          : agent(line),
      async (page) => {
        await openSettings(page, 'Your data');
        const card = page.getByRole('region', { name: client.card });
        await card.getByRole('button', { name: client.connect }).click();
        await expect(card.locator(`#${client.command}-error`)).toHaveText(
          `${client.failed}${client.refusal}`,
        );
        await expect(card.getByRole('button', { name: client.connect })).toBeEnabled();
        await screenshotBothThemes(page, `${client.command}-refused`);
      },
    );
  });
}
