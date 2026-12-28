import { readFileSync, writeFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { agentSources, settingsReply } from './dashboard-shared';
import {
  checkInApp,
  expect,
  offInAgent,
  openApp,
  openSettings,
  runningReply,
  test,
  withStandIn,
} from './fixtures';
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

/** The first step of the in-chat onboarding: the greeting and whether to set Construct up. */
const start = (page: Page) => page.locator('#onboarding-start');
/** The second step, where the question of what to read is asked. */
const pick = (page: Page) => page.locator('#onboarding-pick');
/** The box of a source in the question, by the agent's name for it (`claude_code`). */
const sourceBox = (page: Page, source: string) => pick(page).locator(`input[value="${source}"]`);
/** Ticks or unticks a source: the label is what a person clicks. */
const tick = (page: Page, source: string) =>
  pick(page)
    .locator(`label#consent-${source.replaceAll('_', '-')}`)
    .click();
/** Answers the first question with `choice` (Yes, Later or Never) and continues. */
async function answerStart(page: Page, choice: 'yes' | 'later' | 'never'): Promise<void> {
  await page.locator(`label#onboarding-start-${choice}`).click();
  await page.locator('#onboarding-start-continue').click();
}
/** Says Yes to the first question, which opens the question of what to read. */
async function sayYes(page: Page): Promise<void> {
  await expect(start(page)).toBeVisible();
  await answerStart(page, 'yes');
  await expect(pick(page)).toBeVisible();
}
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

/** The sources the agent of this repository names, by its own names, in its order. */
const coding = ['claude_code', 'codex', 'chatgpt', 'claude_app'] as const;
/** The agent records apps and websites only on macOS, and asks about them only there. */
const screenHere = process.platform === 'darwin';
const realSources = screenHere ? [...coding, 'screen'] : coding;
/** The same sources by the names of the agent's own status. */
const codingInAgent = ['claude-code', 'codex', 'chatgpt', 'claude-app'] as const;

test('on first start the greeting asks whether to set up, then the question lists every source, none ticked, and nothing is saved', async ({
  session,
}) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await expect(start(page)).toBeVisible();
    await expect(question(page)).toHaveAttribute('data-consent-question', 'asking');
    await expect(pick(page)).toHaveCount(0);
    await screenshotBothThemes(page, 'onboarding-start');

    await answerStart(page, 'yes');
    await expect(pick(page)).toBeVisible();
    await expect(pick(page).locator('input[type="checkbox"]')).toHaveCount(realSources.length);
    for (const source of realSources) {
      await expect(sourceBox(page, source)).not.toBeChecked();
    }
    // Where the agent cannot record apps and websites, it does not ask about them.
    await expect(sourceBox(page, 'screen')).toHaveCount(screenHere ? 1 : 0);
    await screenshotBothThemes(page, 'consent-question');

    // Continuing with nothing ticked asks for an answer and saves nothing.
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toContainText('Choose an answer');
    await tick(page, 'codex');
    await expect(sourceBox(page, 'codex')).toBeChecked();
    await screenshotBothThemes(page, 'consent-one-on');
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
  const agent = standIn();
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      await expect(start(page)).toBeVisible();
      await answerStart(page, 'yes');
      await expect(pick(page)).toBeVisible();
      for (const source of ['claude_code', 'chatgpt', 'claude_app']) {
        await tick(page, source);
      }
      await expect(sourceBox(page, 'codex')).not.toBeChecked();
      // On a new install the saved switch is on, so the agent takes the answer at once, host or not.
      await expect(page.locator('#consent-starting')).toHaveCount(0);
      await page.locator('#consent-allow').click();
      await expect(pick(page)).toBeHidden();
      await expect(page.locator('#onboarding-connect')).toBeVisible();
      await expect(page.locator('#onboarding-connect [data-source="codex"]')).toHaveCount(0);
      await expect(page.locator('#onboarding-connect [data-source="claude-code"]')).toBeVisible();
      // The person has agreed: the first read follows with no button to press.
      await expect(page.locator('#onboarding-read')).toBeVisible();
      await expect(page.locator('#onboarding-to-read')).toHaveCount(0);
      await expect(page.locator('#onboarding-start-read')).toHaveCount(0);
      await expect(page.locator('#onboarding-read-card')).toBeVisible();
      expect(agent.starts).toHaveLength(1);
      await page.locator('#onboarding-skip-read').click();
      await expect(memory(page)).toBeVisible();
      expect(agent.sets.at(-1)).toMatchObject({
        answered: true,
        collection: {
          enabled: true,
          claude_code: true,
          codex: false,
          chatgpt: true,
          claude_app: true,
        },
      });
    },
  );
});

test('after the onboarding ran, a second start skips it', async ({ session }) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await sayYes(page);
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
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

test('Choose what to collect in the menu bar icon shows the question from another page', async ({
  session,
}) => {
  await unanswered(session);
  const { app, page } = await openApp(session);
  try {
    await decided(page);
    await expect(start(page)).toBeVisible();
    // The person went to another page and closed the chat beside it.
    await page.getByRole('button', { name: 'My tracker', exact: true }).click();
    await page.getByRole('button', { name: 'Close the chat' }).click();
    await expect(start(page)).toBeHidden();

    // The tray is left out of test runs: send what its Choose item sends.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows()[0]?.webContents.send('tray:show', 'question');
    });
    await expect(start(page)).toBeVisible();
    await expect(page.getByRole('heading', { name: 'My tracker', level: 1 })).toBeHidden();
  } finally {
    await app.close();
  }
});

/** The way to decline: Never to the first question. */
const declines = [['Never', (page: Page) => answerStart(page, 'never')]] as const;

for (const [name, decline] of declines) {
  test(`${name} leaves everything off, and the question does not come back`, async ({
    session,
  }) => {
    await unanswered(session);
    await inApp(session, async (page) => {
      await expect(start(page)).toBeVisible();
      await decline(page);
      await expect(start(page)).toBeHidden();
      await expect(page.locator('#onboarding-declined')).toBeVisible();
      await screenshotBothThemes(page, 'onboarding-never');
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

test('Later saves nothing, and the question comes back at the next start', async ({ session }) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await answerStart(page, 'later');
    await expect(page.locator('#onboarding-later')).toBeVisible();
    await screenshotBothThemes(page, 'onboarding-later');
    await page.locator('#onboarding-close').click();
    await expect(page.locator('#onboarding')).toHaveCount(0);
  });
  expect(saved(session)).not.toHaveProperty('answered');
  expect(saved(session)).not.toHaveProperty('collection');

  await inApp(session, async (page) => {
    await expect(question(page)).toHaveAttribute('data-consent-question', 'asking');
    await expect(start(page)).toBeVisible();
  });
});

test('before the answer Settings shows every source off, and its switch asks the question again', async ({
  session,
}) => {
  await unanswered(session);
  await inApp(session, async (page) => {
    await answerStart(page, 'later');
    await page.locator('#onboarding-close').click();
    await expect(page.locator('#onboarding')).toHaveCount(0);

    await openSettings(page, 'Connection');
    const master = page.getByRole('switch', { name: 'Collect from my coding tools' });
    await expect(master).not.toBeChecked();
    await expect(page.locator('#collection-unanswered')).toBeVisible();
    const looks = (selector: string): Promise<string[]> =>
      page.locator(selector).evaluate((element) => {
        const style = getComputedStyle(element);
        return [style.fontSize, style.lineHeight, style.fontWeight, style.color];
      });
    expect(await looks('#collection-unanswered')).toEqual(await looks('#collection-enabled-hint'));
    await page
      .locator('#collection-unanswered')
      .evaluate((line) => line.scrollIntoView({ block: 'center' }));
    await screenshotBothThemes(page, 'collection-unanswered');
    for (const name of ['Claude Code', 'Codex', 'ChatGPT']) {
      await expect(page.getByRole('switch', { name })).not.toBeChecked();
    }
    await expect(page.getByRole('switch', { name: 'Claude', exact: true })).not.toBeChecked();

    await master.click();
    await expect(pick(page)).toBeVisible();
    for (const source of realSources) {
      await expect(sourceBox(page, source)).not.toBeChecked();
    }
  });
  expect(saved(session)).not.toHaveProperty('answered');
});

test('a Never the agent refuses shows the error, keeps the question, and Yes then shows none', async ({
  session,
}) => {
  const agent = standIn({ refuse: true });
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      await expect(start(page)).toBeVisible();
      await answerStart(page, 'never');
      await expect(page.locator('#consent-error')).toContainText('cannot be written');
      await expect(page.locator('#onboarding-declined')).toHaveCount(0);
      await expect(start(page)).toBeVisible();
      agent.refuse = false;
      await answerStart(page, 'yes');
      await expect(pick(page)).toBeVisible();
      await expect(page.locator('#consent-error')).toHaveCount(0);
    },
  );
});

test('a person who already answered is not asked', async ({ session }) => {
  await inApp(session, async (page) => {
    await expect(question(page)).toHaveAttribute('data-consent-question', 'none');
    await expect(start(page)).toHaveCount(0);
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
  refuse: boolean;
  readonly switchOn: boolean;
  oldReads: number;
  host: 'starting' | 'ready' | undefined;
  pid: number;
  /** The `settings-set` lines the window sent, parsed. */
  readonly sets: Record<string, unknown>[];
  /** The `dashboard-setup-start` lines the window sent; the first read answers as running after one. */
  readonly starts: string[];
  /** The status of the setup run after a start, beside the counts. */
  run: Readonly<Record<string, unknown>>;
  /** The `connectors` of its status, when it tells them. */
  connectors: Readonly<Record<string, unknown>> | undefined;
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
    starts: [],
    run: { state: 'reading_and_building' },
    connectors: undefined,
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
  if (line.startsWith('dashboard-setup-start')) {
    agent.starts.push(line);
    return JSON.stringify({ sessions: 0, text_bytes: 0, sent: 0, received: 0, ...agent.run });
  }
  if (line === 'dashboard-setup-status') {
    const run = agent.starts.length === 0 ? { state: 'idle' } : agent.run;
    return JSON.stringify({ sessions: 0, text_bytes: 0, sent: 0, received: 0, ...run });
  }
  return runningReply({
    pid: agent.pid,
    ...(agent.host === undefined ? {} : { construct: { state: agent.host } }),
    ...(agent.connectors === undefined ? {} : { connectors: agent.connectors }),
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
      await expect(start(page)).toBeVisible({ timeout: waitMs });
      await sayYes(page);
      await check(page);
    },
  );
}

test('while the sessions load the first read says so, and goes on when they are loaded', async ({
  session,
}) => {
  const agent = standIn({
    run: { state: 'writing_files', loading: true },
    connectors: { 'claude-code': { turns: 0, skipped: 0, scanning: true } },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    const running = page.locator('#onboarding-read-running');
    await expect(running).toHaveText('Loading your sessions…');
    const tool = page.locator('#onboarding-tool-claude-code');
    await expect(tool).toContainText('Loading sessions…');
    await expect(tool).not.toContainText('Connected');
    await expect(page.locator('#onboarding-read-failed')).toHaveCount(0);
    await screenshotBothThemes(page, 'onboarding-loading-sessions');

    agent.connectors = { 'claude-code': { turns: 40, skipped: 0, scanning: false } };
    agent.run = { state: 'reading_and_building', sessions: 40 };
    await expect(running).toHaveText('Reading and building your projects…', { timeout: waitMs });
    await expect(tool).toContainText('Connected', { timeout: waitMs });
    expect(agent.starts).toHaveLength(1);
  });
});

test('apps and websites shows its permissions while it is on, and Allow saves it', async ({
  session,
}) => {
  const agent = standIn();
  await withQuestion(session, agent, async (page) => {
    await expect(sourceBox(page, 'screen')).not.toBeChecked();
    await expect(pick(page).locator('#screen-grants')).toHaveCount(0);
    await tick(page, 'screen');
    await expect(pick(page).locator('#screen-grants')).toBeVisible();
    await expect(pick(page).locator('#screen-grant-screen_recording-state')).toHaveAttribute(
      'data-state',
      'denied',
    );
    await pick(page).locator('#screen-grants').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'consent-screen');

    await tick(page, 'screen');
    await expect(pick(page).locator('#screen-grants')).toHaveCount(0);
    await tick(page, 'screen');
    await expect(pick(page).locator('#screen-grants')).toBeVisible();
    for (const source of [...coding, 'new_tool']) {
      await tick(page, source);
    }

    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeHidden();
    // Apps and websites is no connector: the connect step shows the state of the agent's screen row.
    await expect(page.locator('#onboarding-tool-screen')).toContainText('Off');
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

test('a message sent after the first read is shown below the onboarding, with its answer', async ({
  session,
}) => {
  const agent = standIn();
  const done = JSON.stringify({ state: 'done', sessions: 3, text_bytes: 0, sent: 0, received: 0 });
  await withStandIn(
    session,
    (line) => {
      if (line.startsWith('dashboard-setup-start') || line === 'dashboard-setup-status') {
        return done;
      }
      if (line === 'chat-list') {
        return JSON.stringify({ conversations: [] });
      }
      if (line.startsWith('chat-send ')) {
        return [
          { event: 'start', conversation: 'c-1' },
          { event: 'delta', text: 'Here is what I found.' },
          { event: 'done' },
        ]
          .map((event) => JSON.stringify(event))
          .join('\n');
      }
      return standInReply(agent, line);
    },
    async (page) => {
      await expect(start(page)).toBeVisible({ timeout: waitMs });
      await sayYes(page);
      await tick(page, 'claude_code');
      await page.locator('#consent-allow').click();
      await expect(page.locator('#onboarding-ready')).toBeVisible();

      await page.locator('#chat-input').fill('what did you find?');
      await page.locator('#chat-input').press('Enter');
      const sent = page.getByText('what did you find?', { exact: true });
      const answer = page.getByText('Here is what I found.', { exact: true });
      await expect(answer).toBeVisible();
      const order = await page
        .locator('#chat-thread [data-role]')
        .evaluateAll((turns) =>
          turns
            .map((turn) => (turn.closest('#onboarding') === null ? turn.textContent : 'onboarding'))
            .filter((turn, index, all) => turn !== 'onboarding' || all[index - 1] !== 'onboarding'),
        );
      expect(order).toEqual(['onboarding', 'what did you find?', 'Here is what I found.']);
      await expect(sent).toBeInViewport();
      await expect(answer).toBeInViewport();
      await screenshotBothThemes(page, 'onboarding-then-chat');
    },
  );
});

test('a source the app does not know yet shows under the name the agent gives it', async ({
  session,
}) => {
  await withQuestion(session, standIn(), async (page) => {
    await expect(pick(page).locator('input[type="checkbox"]')).toHaveCount(6);
    await expect(pick(page).locator('label#consent-new-tool')).toContainText(/new.tool/);
    await tick(page, 'new_tool');
    await expect(sourceBox(page, 'new_tool')).toBeChecked();
  });
});

test('Continue with every source unticked asks for an answer and saves nothing', async ({
  session,
}) => {
  const agent = standIn({ sources: ['claude_code', 'codex'] });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await tick(page, 'codex');
    await tick(page, 'claude_code');
    await tick(page, 'codex');
    await expect(sourceBox(page, 'codex')).not.toBeChecked();
    await page.locator('#consent-allow').click();
    await expect(pick(page)).toBeVisible();
    await expect(pick(page)).toContainText('Choose an answer');
    await expect(memory(page)).toBeHidden();
  });
  expect(agent.sets).toEqual([]);
});

test('an answer the agent refuses keeps the question open with the error', async ({ session }) => {
  const agent = standIn({ refuse: true });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await expect(page.locator('#consent-error')).toContainText('cannot be written');
    await expect(pick(page)).toBeVisible();
    await page.locator('#consent-error').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'consent-error');
    await expect(memory(page)).toBeHidden();
  });
  expect(agent.sets).toHaveLength(1);
});

test('with the saved switch off and the host starting, Continue waits and says why', async ({
  session,
}) => {
  // The agent needs its host to turn a saved switch that is off on again (after "Delete
  // everything", say), and refuses such an Allow until the host is up.
  const agent = standIn({ host: 'starting' });
  await withQuestion(session, agent, async (page) => {
    await expect(page.locator('#consent-starting')).toBeVisible();
    await expect(page.locator('#consent-allow')).toBeDisabled();
    await tick(page, 'claude_code');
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
      await expect(start(page)).toBeVisible();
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
    await tick(page, 'claude_code');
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
      await expect(start(page)).toBeVisible();
    },
  );
});
