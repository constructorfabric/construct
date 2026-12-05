import { readFileSync, writeFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { agentSources, settingsReply } from './dashboard-shared';
import { checkInApp, expect, offInAgent, runningReply, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes } from './screenshots';

// The agent looks at its sources every few seconds; a wait ends at once when it has done so.
const waitMs = 30_000;

/** A fresh install: the agent starts with a settings file that holds no answer. */
async function unanswered(session: Session): Promise<void> {
  await session.stopAgent();
  writeFileSync(session.settingsFile, JSON.stringify({ version: 1 }), { mode: 0o600 });
  await session.startAgent();
}

/** What the agent has saved. */
function saved(session: Session): Record<string, unknown> {
  return JSON.parse(readFileSync(session.settingsFile, 'utf8')) as Record<string, unknown>;
}

/** The first step of the in-chat onboarding, where the question is asked. */
const pick = (page: Page) => page.locator('#onboarding-pick');
const sourceSwitch = (page: Page, name: string) =>
  pick(page).getByRole('switch', { name, exact: true });
const memory = (page: Page) => page.getByRole('heading', { name: 'Memory', level: 1 });
/** Where the first-start question stands: `pending`, `asking` or `none`. */
const question = (page: Page) => page.locator('html');

/** The window is ready once it has decided whether to ask: the question is up, or it never will be. */
async function decided(page: Page): Promise<void> {
  await expect(question(page)).toHaveAttribute('data-consent-question', /^(asking|none)$/, {
    timeout: waitMs,
  });
}

/** Opens the app once the window has decided whether to ask, and runs `check` on it. */
function inApp(session: Session, check: (page: Page) => Promise<void>): Promise<void> {
  return checkInApp(session, check, { ready: decided });
}

/** The coding sources the agent of this repository names, as the question labels them, in its order. */
const coding = ['Claude Code', 'Codex', 'ChatGPT', 'Claude'] as const;
/** The agent records apps and websites only on macOS, and asks about them only there. */
const screenHere = process.platform === 'darwin';
const realSources = screenHere ? [...coding, 'Apps and websites'] : coding;
/** The same sources by the names of the agent's own status. */
const codingInAgent = ['claude-code', 'codex', 'chatgpt', 'claude-app'] as const;

test('on first start the question lists every source, each switched on, and nothing is saved', async ({
  session,
}) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await expect(pick(page)).toBeVisible();
    await expect(question(page)).toHaveAttribute('data-consent-question', 'asking');
    await expect(pick(page).getByRole('switch')).toHaveCount(realSources.length);
    for (const source of realSources) {
      await expect(sourceSwitch(page, source)).toBeChecked();
    }
    // Where the agent cannot record apps and websites, it does not ask about them.
    await expect(sourceSwitch(page, 'Apps and websites')).toHaveCount(screenHere ? 1 : 0);
    await screenshotBothThemes(page, 'consent-question');

    // A switch flipped in the question is not saved, as one in Settings is: only the answer saves.
    await sourceSwitch(page, 'Codex').click();
    await expect(sourceSwitch(page, 'Codex')).not.toBeChecked();
    await screenshotBothThemes(page, 'consent-one-off');
    expect(saved(session)).not.toHaveProperty('answered');
    expect(saved(session)).not.toHaveProperty('collection');
    // Until the answer, the agent collects from none of them.
    for (const source of codingInAgent) {
      await expect.poll(() => offInAgent(session, source), { timeout: waitMs }).toBe(true);
    }
  });
});

test('Allow saves exactly the sources kept on, connects them and opens Memory', async ({
  session,
}) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await sourceSwitch(page, 'Codex').click();
    await expect(sourceSwitch(page, 'Codex')).not.toBeChecked();
    // On a new install the saved switch is on, so the agent takes the answer at once, host or not.
    await expect(page.locator('#consent-starting')).toHaveCount(0);
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
    await expect(page.locator('#onboarding-connect')).toBeVisible();
    await expect(page.locator('#onboarding-connect [data-source="codex"]')).toHaveCount(0);
    await expect(page.locator('#onboarding-connect [data-source="claude-code"]')).toBeVisible();
    await page.locator('#onboarding-to-read').click();
    await expect(page.locator('#onboarding-read')).toBeVisible();
    // The first read starts only when the person presses its button.
    await expect(page.locator('#onboarding-read-running')).toHaveCount(0);
    await page.locator('#onboarding-skip-read').click();
    await expect(memory(page)).toBeVisible();
    expect(saved(session)).toMatchObject({
      answered: true,
      collection: {
        enabled: true,
        claude_code: true,
        codex: false,
        chatgpt: true,
        claude_app: true,
      },
    });
  });
});

test('after the onboarding ran, a second start skips it', async ({ session }) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await page.locator('#consent-allow').click();
    await page.locator('#onboarding-to-read').click();
    await page.locator('#onboarding-skip-read').click();
    await expect(memory(page)).toBeVisible();
    await expect(page.locator('#onboarding')).toHaveCount(0);
  });
  await inApp(session, async (page) => {
    await expect(question(page)).toHaveAttribute('data-consent-question', 'none');
    await expect(page.locator('#onboarding')).toHaveCount(0);
    await expect(memory(page)).toBeHidden();
  });
});

/** The way to decline: the Not now button. */
const declines = [['Not now', (page: Page) => page.locator('#consent-not-now').click()]] as const;

for (const [name, decline] of declines) {
  test(`${name} leaves everything off, and the question does not come back`, async ({
    session,
  }) => {
    await unanswered(session);
    await inApp(session, async (page) => {
      await expect(pick(page)).toBeVisible();
      await decline(page);
      await expect(pick(page)).toBeHidden();
      await expect(page.locator('#onboarding-declined')).toBeVisible();
      // The window stays on the page it was on: nothing to show in Memory.
      await expect(memory(page)).toBeHidden();
    });
    expect(saved(session)).toMatchObject({ answered: true, collection: { enabled: false } });

    await inApp(session, async (page) => {
      await expect(question(page)).toHaveAttribute('data-consent-question', 'none');
      await expect(page.locator('#onboarding')).toHaveCount(0);
    });
  });
}

test('a person who already answered is not asked', async ({ session }) => {
  await inApp(session, async (page) => {
    await expect(question(page)).toHaveAttribute('data-consent-question', 'none');
    await expect(pick(page)).toHaveCount(0);
  });
});

/**
 * A stand-in agent that has not been answered, asks about `sources`, and may refuse to save. Its
 * first `oldReads` answers to `settings-get` are those of an agent from before the question, which
 * the window cannot read; `host` is the state of its Construct host, when it tells one;
 * `switchOn` is its saved collection switch; `pid` is the process id its status gives.
 */
interface StandIn {
  readonly sources: readonly string[];
  readonly refuse: boolean;
  readonly switchOn: boolean;
  oldReads: number;
  host: 'starting' | 'ready' | undefined;
  pid: number;
  /** The `settings-set` lines the window sent, parsed. */
  readonly sets: Record<string, unknown>[];
}

function standIn(overrides: Partial<StandIn> = {}): StandIn {
  return {
    sources: [...agentSources(true), 'new_tool'],
    refuse: false,
    switchOn: false,
    oldReads: 0,
    host: undefined,
    pid: 42,
    sets: [],
    ...overrides,
  };
}

function standInReply(agent: StandIn, line: string): string {
  if (line === 'settings-get' && agent.oldReads > 0) {
    agent.oldReads -= 1;
    const old = JSON.parse(settingsReply(true, { supported: true, on: false })) as Record<
      string,
      unknown
    >;
    delete old.answered;
    delete old.sources;
    return JSON.stringify(old);
  }
  if (line === 'settings-get') {
    return settingsReply(agent.switchOn, { supported: true, on: false }, false, {
      answered: false,
      sources: agent.sources,
    });
  }
  if (line.startsWith('settings-set ')) {
    agent.sets.push(JSON.parse(line.slice('settings-set '.length)) as Record<string, unknown>);
    return agent.refuse
      ? JSON.stringify({ error: 'the settings file cannot be written' })
      : settingsReply(true, { supported: true, on: true });
  }
  if (line === 'dashboard-setup-status') {
    return JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 });
  }
  return runningReply({
    pid: agent.pid,
    ...(agent.host === undefined ? {} : { construct: { state: agent.host } }),
    screen: {
      state: 'off',
      samples_today: 0,
      grants: [
        { name: 'accessibility', state: 'granted' },
        { name: 'screen_recording', state: 'denied' },
        { name: 'automation', state: 'browser_not_running' },
        { name: 'input_monitoring', state: 'granted' },
      ],
    },
  });
}

/** Runs `check` on a window whose agent is `agent`, once the question is up. */
async function withQuestion(
  session: Session,
  agent: StandIn,
  check: (page: Page) => Promise<void>,
): Promise<void> {
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      await expect(pick(page)).toBeVisible({ timeout: waitMs });
      await check(page);
    },
  );
}

test('apps and websites shows its permissions while it is on, and Allow saves it', async ({
  session,
}) => {
  const agent = standIn();
  await withQuestion(session, agent, async (page) => {
    await expect(sourceSwitch(page, 'Apps and websites')).toBeChecked();
    await expect(pick(page).locator('#screen-grants')).toBeVisible();
    await expect(pick(page).locator('#screen-grant-screen_recording-state')).toHaveAttribute(
      'data-state',
      'denied',
    );
    await pick(page).locator('#screen-grants').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'consent-screen');

    await sourceSwitch(page, 'Apps and websites').click();
    await expect(pick(page).locator('#screen-grants')).toHaveCount(0);
    await sourceSwitch(page, 'Apps and websites').click();
    await expect(pick(page).locator('#screen-grants')).toBeVisible();

    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
    // Apps and websites is no connector: the connect step shows the state of the agent's screen row.
    await expect(page.locator('#onboarding-screen')).toHaveAttribute('data-state', 'off');
    await expect(page.locator('#onboarding-screen-word')).toHaveText('off');
  });
  expect(agent.sets).toEqual([
    {
      answered: true,
      collection: {
        enabled: true,
        claude_code: true,
        codex: true,
        chatgpt: true,
        claude_app: true,
        screen: true,
        new_tool: true,
      },
    },
  ]);
});

test('a source the app does not know yet shows under the name the agent gives it', async ({
  session,
}) => {
  await withQuestion(session, standIn(), async (page) => {
    await expect(sourceSwitch(page, 'new_tool')).toBeChecked();
    await expect(pick(page).getByRole('switch')).toHaveCount(6);
  });
});

test('Allow with every source off keeps collection off and stays on the page', async ({
  session,
}) => {
  const agent = standIn({ sources: ['claude_code', 'codex'] });
  await withQuestion(session, agent, async (page) => {
    await sourceSwitch(page, 'Claude Code').click();
    await sourceSwitch(page, 'Codex').click();
    await expect(sourceSwitch(page, 'Codex')).not.toBeChecked();
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
    await expect(memory(page)).toBeHidden();
  });
  // The sources said no to are saved off, so Settings turning collection on later keeps them off.
  expect(agent.sets).toEqual([
    { answered: true, collection: { enabled: false, claude_code: false, codex: false } },
  ]);
});

test('an answer the agent refuses keeps Allow open with the error, and Not now still closes', async ({
  session,
}) => {
  const agent = standIn({ refuse: true });
  await withQuestion(session, agent, async (page) => {
    await page.locator('#consent-allow').click();
    await expect(page.locator('#consent-error')).toContainText('cannot be written');
    await expect(pick(page)).toBeVisible();
    await page.locator('#consent-error').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'consent-error');

    // Declining needs no save to hold: until one lands the agent collects nothing.
    await page.locator('#consent-not-now').click();
    await expect(pick(page)).toBeHidden();
    await expect(memory(page)).toBeHidden();
  });
  expect(agent.sets).toHaveLength(2);
});

test('with the saved switch off and the host starting, Allow waits and says why; Not now does not', async ({
  session,
}) => {
  // The agent needs its host to turn a saved switch that is off on again (after "Delete
  // everything", say), and refuses such an Allow until the host is up.
  const agent = standIn({ host: 'starting' });
  await withQuestion(session, agent, async (page) => {
    await expect(page.locator('#consent-starting')).toBeVisible();
    await expect(page.locator('#consent-allow')).toBeDisabled();
    await expect(page.locator('#consent-not-now')).toBeEnabled();
    await page.locator('#consent-starting').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'consent-starting');

    agent.host = 'ready';
    // The window asks for the status every 3 seconds.
    await expect(page.locator('#consent-allow')).toBeEnabled({ timeout: waitMs });
    await expect(page.locator('#consent-starting')).toHaveCount(0);
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
  });
  expect(agent.sets).toHaveLength(1);
});

test('settings the window cannot read are read again while the agent runs, and then it asks', async ({
  session,
}) => {
  // An agent from before the question answers first, as one does until an upgrade restarts it.
  const agent = standIn({ oldReads: 2 });
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      await expect(question(page)).toHaveAttribute('data-consent-question', 'asking', {
        timeout: waitMs,
      });
      await expect(pick(page)).toBeVisible();
    },
  );
  expect(agent.oldReads).toBe(0);
});

test('with the saved switch on, as on a new install, Allow does not wait for the host', async ({
  session,
}) => {
  const agent = standIn({ host: 'starting', switchOn: true });
  await withQuestion(session, agent, async (page) => {
    await expect(page.locator('#consent-starting')).toHaveCount(0);
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
  });
  expect(agent.sets).toHaveLength(1);
});

test('the reads that failed are counted again from zero when another agent process runs', async ({
  session,
}) => {
  // Eleven failed reads (the first and ten more, 3 seconds apart) and the wait after them.
  test.setTimeout(120_000);
  // An agent from before the question outlives every read the window makes of it.
  const agent = standIn({ oldReads: 11 });
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      await expect.poll(() => agent.oldReads, { timeout: 60_000 }).toBe(0);
      // The reads of this process are used up: the next one would come within 3 seconds and ask.
      await page.waitForTimeout(5_000);
      await expect(question(page)).toHaveAttribute('data-consent-question', 'pending');

      // The upgrade restarts the agent: the new process is read, and it asks.
      agent.pid = 43;
      await expect(question(page)).toHaveAttribute('data-consent-question', 'asking', {
        timeout: waitMs,
      });
      await expect(pick(page)).toBeVisible();
    },
  );
});
