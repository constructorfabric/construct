import type { Page } from '@playwright/test';
import { settingsReply } from './dashboard-shared';
import { expect, openSettings, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes } from './screenshots';

type ClaudeCode = 'works' | 'not installed' | 'not signed in' | 'does not start' | 'slow';

interface Agent {
  harness: 'model' | 'claude-code';
  claudeCode: ClaudeCode;
  readonly lines: string[];
}

function newAgent(claudeCode: ClaudeCode = 'works', harness: Agent['harness'] = 'model'): Agent {
  return { harness, claudeCode, lines: [] };
}

function settings(agent: Agent): string {
  return JSON.stringify({
    ...(JSON.parse(settingsReply(true)) as object),
    chat: { harness: agent.harness },
  });
}

function claudeCodeAnswer(kind: ClaudeCode): string {
  const base = { harness: 'claude-code' };
  switch (kind) {
    case 'works':
    case 'slow':
      return JSON.stringify({
        ...base,
        result: 'works',
        text: 'Signed in with Max',
        installed: true,
        signed_in: true,
        version: '2.1.0',
        signed_in_with: 'Max',
      });
    case 'not installed':
      return JSON.stringify({
        ...base,
        result: kind,
        text: 'Claude Code is not installed',
        installed: false,
        signed_in: false,
      });
    case 'not signed in':
      return JSON.stringify({
        ...base,
        result: kind,
        text: 'Sign in by running `claude` in a terminal',
        installed: true,
        signed_in: false,
        version: '2.1.0',
      });
    case 'does not start':
      return JSON.stringify({
        ...base,
        result: kind,
        text: 'Claude Code does not start: it did not answer in time',
        installed: true,
        signed_in: false,
      });
  }
}

function reply(agent: Agent, line: string): string | Promise<string> {
  agent.lines.push(line);
  if (line === 'settings-get') {
    return settings(agent);
  }
  if (line.startsWith('settings-set ')) {
    const change = JSON.parse(line.slice('settings-set '.length)) as {
      chat?: { harness?: Agent['harness'] };
    };
    agent.harness = change.chat?.harness ?? agent.harness;
    return settings(agent);
  }
  if (line === 'settings-test') {
    return agent.claudeCode === 'slow'
      ? new Promise((resolve) => setTimeout(() => resolve(claudeCodeAnswer('works')), 1500))
      : claudeCodeAnswer(agent.claudeCode);
  }
  if (line === 'dashboard-setup-status') {
    return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
  }
  return JSON.stringify({
    status: 'running',
    version: '0.1.0',
    pid: 42,
    model: agent.harness === 'claude-code' ? 'Claude Code' : 'not set',
    chat:
      agent.harness === 'claude-code'
        ? { harness: 'claude-code', label: 'Claude Code (Max)' }
        : { harness: 'model', label: 'my model (not set)' },
  });
}

async function withAgent(
  session: Session,
  agent: Agent,
  check: (page: Page) => Promise<void>,
): Promise<void> {
  await withStandIn(
    session,
    (line) => reply(agent, line),
    async (page) => {
      await openSettings(page, 'Chat');
      await check(page);
    },
  );
}

const claudeCodeRadio = (page: Page) =>
  page.getByRole('radio', { name: 'Claude Code on this computer' });
const modelRadio = (page: Page) => page.getByRole('radio', { name: 'My model' });
const outcome = (page: Page) => page.locator('#claude-code-outcome');
const status = (page: Page) => page.locator('#claude-code-status');

test('My model is chosen by default and shows its form, and no Claude Code block', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await expect(modelRadio(page)).toBeChecked();
    await expect(page.getByLabel('Address')).toBeVisible();
    await expect(page.locator('#claude-code-test')).toHaveCount(0);
    await screenshotBothThemes(page, 'harness-model');
  });
});

test('choosing Claude Code saves it, shows what it finds, and hides the model form', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await claudeCodeRadio(page).click();
    await expect(claudeCodeRadio(page)).toBeChecked();
    await expect(status(page)).toContainText('Installed, version 2.1.0');
    await expect(status(page)).toContainText('Signed in with Max');
    await expect(outcome(page)).toContainText('Works. Signed in with Max.');
    await expect(page.getByLabel('Address')).toHaveCount(0);
    expect(agent.harness).toBe('claude-code');
    expect(agent.lines).toContain('settings-set {"chat":{"harness":"claude-code"}}');
    await screenshotBothThemes(page, 'harness-claude-code');

    await modelRadio(page).click();
    await expect(page.getByLabel('Address')).toBeVisible();
    await expect(page.locator('#claude-code-test')).toHaveCount(0);
    expect(agent.harness).toBe('model');
  });
});

test('Test shows a spinner while it runs and then the result', async ({ session }) => {
  await withAgent(session, newAgent('slow', 'claude-code'), async (page) => {
    await expect(outcome(page)).toContainText('Works', { timeout: 10_000 });
    await page.locator('#claude-code-test').click();
    await expect(page.locator('#claude-code-test')).toHaveAttribute('aria-busy', 'true');
    await expect(status(page)).toContainText('Checking Claude Code');
    await expect(outcome(page)).toContainText('Works. Signed in with Max.', { timeout: 10_000 });
    await expect(page.locator('#claude-code-test')).not.toHaveAttribute('aria-busy', 'true');
  });
});

for (const [kind, text] of [
  ['not installed', 'Claude Code is not installed on this computer.'],
  ['not signed in', 'Sign in by running `claude` in a terminal.'],
  ['does not start', 'Claude Code does not start: it did not answer in time'],
] as const) {
  test(`Test says ${kind}`, async ({ session }) => {
    await withAgent(session, newAgent(kind, 'claude-code'), async (page) => {
      await expect(outcome(page)).toContainText(text);
      await expect(outcome(page)).toHaveAttribute('role', 'alert');
      await screenshotBothThemes(page, `harness-${kind.replaceAll(' ', '-')}`);
    });
  });
}

test('Status shows the harness the chat uses', async ({ session }) => {
  await withAgent(session, newAgent(), async (page) => {
    await claudeCodeRadio(page).click();
    await expect(claudeCodeRadio(page)).toBeChecked();
    await page.getByRole('button', { name: 'Status', exact: true }).click();
    await expect(page.locator('#agent-chat')).toHaveText('chat: Claude Code (Max)', {
      timeout: 10_000,
    });
    await expect(page.locator('#agent-model')).toHaveCount(0);
  });
});
