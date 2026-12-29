import type { Locator, Page } from '@playwright/test';
import type { ClaudeCodeResultName } from '../src/claude-code-protocol';
import type { ClaudeModelName, Harness } from '../src/agent-settings';
import { settingsReply } from './dashboard-shared';
import {
  checkInApp,
  expect,
  gate,
  openSettings,
  restartAgent,
  runningReply,
  test,
  withStandIn,
} from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes, screenshotInTheme } from './screenshots';

// The stand-in plays the agent's wire format, with the window's own names for what it carries.
type ClaudeCode = ClaudeCodeResultName;

interface Agent {
  harness: Harness;
  /** The Claude Code model chosen for each flow; a flow left out is on its default. */
  models: Record<string, ClaudeModelName>;
  claudeCode: ClaudeCode;
  /** While set, the answer of a Claude Code check waits for it. */
  hold: ReturnType<typeof gate> | null;
  /** When set, the next `settings-set` or `settings-test` is refused with this text. */
  refuse: string | null;
  readonly lines: string[];
}

function newAgent(claudeCode: ClaudeCode = 'works', harness: Harness = 'model'): Agent {
  return { harness, claudeCode, hold: null, refuse: null, lines: [], models: {} };
}

/** The flows the real agent sends, in its order, with the default of each. */
const defaults: readonly (readonly [string, ClaudeModelName])[] = [
  ['planner', 'sonnet'],
  ['suggestions', 'sonnet'],
  ['labeller', 'haiku'],
  ['recommendations', 'opus'],
  ['session_notes', 'sonnet'],
  ['profile', 'opus'],
  ['memory_match', 'opus'],
];

function settings(agent: Agent): string {
  return JSON.stringify({
    ...(JSON.parse(settingsReply(true)) as object),
    chat: {
      harness: agent.harness,
      models: defaults.map(([flow, model]) => ({
        flow,
        model: agent.models[flow] ?? model,
        default: model,
      })),
    },
  });
}

function claudeCodeAnswer(kind: ClaudeCode): string {
  const base = { harness: 'claude-code' };
  switch (kind) {
    case 'works':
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

async function reply(agent: Agent, line: string): Promise<string> {
  agent.lines.push(line);
  if (line === 'settings-get') {
    return settings(agent);
  }
  if (line.startsWith('settings-set ')) {
    if (agent.refuse !== null) {
      return JSON.stringify({ error: agent.refuse });
    }
    const change = JSON.parse(line.slice('settings-set '.length)) as {
      chat?: { harness?: Harness; models?: Record<string, ClaudeModelName> };
    };
    agent.harness = change.chat?.harness ?? agent.harness;
    Object.assign(agent.models, change.chat?.models);
    return settings(agent);
  }
  if (line === 'settings-test') {
    if (agent.refuse !== null) {
      return JSON.stringify({ error: agent.refuse });
    }
    await agent.hold?.promise;
    return claudeCodeAnswer(agent.claudeCode);
  }
  if (line === 'dashboard-setup-status') {
    return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
  }
  return runningReply({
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
const testButton = (page: Page) => page.locator('#claude-code-test');

test('My model is chosen by default and shows its form, and no Claude Code block', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await expect(modelRadio(page)).toBeChecked();
    await expect(page.getByLabel('Address')).toBeVisible();
    await expect(testButton(page)).toHaveCount(0);
    await screenshotBothThemes(page, 'harness-model');
  });
});

test('choosing Claude Code saves it and shows what it finds, and My model brings its form back, in each theme', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    const cdp = await page.context().newCDPSession(page);
    for (const scheme of ['light', 'dark'] as const) {
      // Each save below is made under the theme, not only photographed in it.
      await cdp.send('Emulation.setEmulatedMedia', {
        features: [{ name: 'prefers-color-scheme', value: scheme }],
      });
      await claudeCodeRadio(page).click();
      await expect(claudeCodeRadio(page)).toBeChecked();
      await expect(status(page).locator('> *')).toHaveText([
        'Installed, version 2.1.0',
        'Signed in with Max',
      ]);
      await expect(outcome(page)).toContainText('Works. Signed in with Max.');
      await expect(page.getByLabel('Address')).toBeHidden();
      expect(agent.harness).toBe('claude-code');
      await screenshotInTheme(page, cdp, scheme, 'harness-claude-code');

      await modelRadio(page).click();
      await expect(modelRadio(page)).toBeChecked();
      await expect(page.getByLabel('Address')).toBeVisible();
      await expect(testButton(page)).toHaveCount(0);
      expect(agent.harness).toBe('model');
      await screenshotInTheme(page, cdp, scheme, 'harness-model-saved');
    }
    expect(agent.lines.filter((line) => line.startsWith('settings-set '))).toEqual([
      'settings-set {"chat":{"harness":"claude-code"}}',
      'settings-set {"chat":{"harness":"model"}}',
      'settings-set {"chat":{"harness":"claude-code"}}',
      'settings-set {"chat":{"harness":"model"}}',
    ]);
  });
});

test('what was typed in the My model form survives a switch to Claude Code and back', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await page.getByLabel('Address').fill('https://typed.example/v1');
    await page.getByLabel('API key', { exact: true }).fill('typed-but-unsaved');
    await claudeCodeRadio(page).click();
    await expect(outcome(page)).toContainText('Works');
    await modelRadio(page).click();
    await expect(page.getByLabel('Address')).toHaveValue('https://typed.example/v1');
    await expect(page.getByLabel('API key', { exact: true })).toHaveValue('typed-but-unsaved');
  });
});

test('the check and the Test show a spinner while they wait, and then the result', async ({
  session,
}) => {
  const agent = newAgent('works', 'claude-code');
  const opening = gate();
  agent.hold = opening;
  await withAgent(session, agent, async (page) => {
    // The block checks Claude Code as it opens, and the answer is held back.
    await expect(testButton(page)).toHaveAttribute('aria-busy', 'true');
    await expect(status(page)).toContainText('Checking Claude Code');
    await expect(outcome(page)).toHaveCount(0);
    opening.release();
    await expect(outcome(page)).toContainText('Works. Signed in with Max.');
    await expect(testButton(page)).not.toHaveAttribute('aria-busy', 'true');

    const testing = gate();
    agent.hold = testing;
    await testButton(page).click();
    await expect(testButton(page)).toHaveAttribute('aria-busy', 'true');
    await expect(status(page)).toContainText('Checking Claude Code');
    testing.release();
    await expect(outcome(page)).toContainText('Works. Signed in with Max.');
    await expect(testButton(page)).not.toHaveAttribute('aria-busy', 'true');
  });
});

for (const [kind, text, lines] of [
  ['not installed', 'Claude Code is not installed on this computer.', ['Not installed']],
  [
    'not signed in',
    'Sign in by running `claude` in a terminal.',
    ['Installed, version 2.1.0', 'Not signed in'],
  ],
  [
    'does not start',
    'Claude Code does not start: it did not answer in time',
    // The real agent sends no version here, and its sign-in is unknown.
    ['Installed'],
  ],
] as const) {
  test(`Test says ${kind}`, async ({ session }) => {
    await withAgent(session, newAgent(kind, 'claude-code'), async (page) => {
      await expect(outcome(page)).toContainText(text);
      await expect(outcome(page)).toHaveAttribute('role', 'alert');
      // The whole block, line by line: nothing else is in it.
      await expect(status(page).locator('> *')).toHaveText([...lines]);
      await screenshotBothThemes(page, `harness-${kind.replaceAll(' ', '-')}`);
    });
  });
}

test('a refused choice is shown, and the choice stays where it was', async ({ session }) => {
  const agent = newAgent();
  agent.refuse = 'settings are locked';
  await withAgent(session, agent, async (page) => {
    await claudeCodeRadio(page).click();
    await expect(page.locator('#harness-error')).toContainText('settings are locked');
    await expect(modelRadio(page)).toBeChecked();
    await expect(page.getByLabel('Address')).toBeVisible();
  });
});

const advanced = (page: Page) =>
  page.getByRole('button', { name: 'Advanced: the model of each task' });
const labellerModel = (page: Page) =>
  page.getByLabel('Time tracker: labels of tasks and activities');

test('with Claude Code the model of each task is under Advanced, with its default, and a choice is saved', async ({
  session,
}) => {
  const agent = newAgent('works', 'claude-code');
  await withAgent(session, agent, async (page) => {
    await expect(page.getByRole('heading', { name: 'Models' })).toBeVisible();
    // Closed at first: the person opens it.
    await expect(labellerModel(page)).toBeHidden();
    await advanced(page).click();
    await expect(labellerModel(page)).toHaveValue('haiku');
    const planner = page.getByLabel('Memory: what is learned from your chats');
    await expect(planner).toHaveValue('sonnet');
    await expect(planner.locator('option')).toHaveText(['Opus', 'Sonnet (default)', 'Haiku']);
    await expect(labellerModel(page).locator('option')).toHaveText([
      'Opus',
      'Sonnet',
      'Haiku (default)',
    ]);
    await expect(page.locator('#flow-models-advanced select')).toHaveCount(7);
    const top = async (locator: Locator): Promise<number> =>
      (await locator.boundingBox())?.y ?? Number.NaN;
    const bottom = async (locator: Locator): Promise<number> => {
      const box = await locator.boundingBox();
      return box === null ? Number.NaN : box.y + box.height;
    };
    const fieldIds = await page
      .locator('#flow-models-advanced label')
      .evaluateAll((labels) => labels.map((label) => label.getAttribute('for') ?? ''));
    expect(fieldIds).toHaveLength(8);
    for (const [index, id] of fieldIds.entries()) {
      if (index === 0) {
        continue;
      }
      const label = page.locator(`label[for="${id}"]`);
      const fromFieldAbove =
        (await top(label)) - (await bottom(page.locator(`#${fieldIds[index - 1]}`)));
      const toOwnField = (await top(page.locator(`#${id}`))) - (await bottom(label));
      expect(fromFieldAbove, id).toBeGreaterThan(toOwnField);
    }

    await labellerModel(page).selectOption('opus');
    await expect(labellerModel(page)).toHaveValue('opus');
    expect(agent.models).toEqual({ labeller: 'opus' });
    expect(agent.lines.filter((line) => line.startsWith('settings-set '))).toEqual([
      'settings-set {"chat":{"models":{"labeller":"opus"}}}',
    ]);
    await screenshotBothThemes(page, 'harness-flow-models');
    await page.locator('#flow-spend-cap').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'harness-flow-models-spend-cap');

    // My model has no Claude Code models.
    await modelRadio(page).click();
    await expect(modelRadio(page)).toBeChecked();
    await expect(page.getByRole('heading', { name: 'Models' })).toHaveCount(0);
  });
});

test('a refused model choice is shown, and the model stays where it was', async ({ session }) => {
  const agent = newAgent('works', 'claude-code');
  await withAgent(session, agent, async (page) => {
    await advanced(page).click();
    agent.refuse = 'settings are locked';
    await labellerModel(page).selectOption('opus');
    await expect(page.locator('#flow-models-error')).toContainText('settings are locked');
    await expect(labellerModel(page)).toHaveValue('haiku');
    expect(agent.models).toEqual({});
  });
});

test('a refused check is shown as the reason, with no status lines', async ({ session }) => {
  const agent = newAgent('works', 'claude-code');
  agent.refuse = 'the agent is busy';
  await withAgent(session, agent, async (page) => {
    await expect(outcome(page)).toContainText('the agent is busy');
    await expect(outcome(page)).toHaveAttribute('role', 'alert');
    await expect(status(page)).toHaveCount(0);
  });
});

test('Status shows the harness the chat uses', async ({ session }) => {
  await withAgent(session, newAgent(), async (page) => {
    await claudeCodeRadio(page).click();
    await expect(claudeCodeRadio(page)).toBeChecked();
    await page.getByRole('button', { name: 'Status', exact: true }).click();
    // The chat's harness is what answers, so it is the Model fact; there is no line of its own.
    await expect(page.locator('#agent-model')).toHaveText('Claude Code (Max)', {
      timeout: 10_000,
    });
  });
});

test('the real agent keeps the choice of Claude Code and of a task model across a restart', async ({
  session,
}) => {
  await checkInApp(session, async (page) => {
    await openSettings(page, 'Chat');
    await expect(modelRadio(page)).toBeChecked();
    await claudeCodeRadio(page).click();
    await expect(claudeCodeRadio(page)).toBeChecked();
    // Whatever this computer has of Claude Code, the block answers; the result is the agent's.
    await expect(outcome(page)).toBeVisible({ timeout: 20_000 });
    await advanced(page).click();
    await expect(labellerModel(page)).toHaveValue('haiku');
    await labellerModel(page).selectOption('sonnet');
    await expect(labellerModel(page)).toHaveValue('sonnet');
  });
  await restartAgent(session);

  await checkInApp(session, async (page) => {
    await openSettings(page, 'Chat');
    await expect(claudeCodeRadio(page)).toBeChecked();
    await advanced(page).click();
    await expect(labellerModel(page)).toHaveValue('sonnet');
    await expect(page.getByLabel('Memory: what is learned from your chats')).toHaveValue('sonnet');
    await expect(testButton(page)).toBeVisible();
    await expect(page.getByLabel('Address')).toBeHidden();
    await page.getByRole('button', { name: 'Status', exact: true }).click();
    await expect(page.locator('#agent-model')).toContainText('Claude Code', {
      timeout: 20_000,
    });
  });
});
