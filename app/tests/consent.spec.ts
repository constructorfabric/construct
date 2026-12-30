import { readFileSync, writeFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { agentSources, settingsReply } from './dashboard-shared';
import {
  checkInApp,
  closeChat,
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
      // The permissions belong to apps and websites, which is not ticked here.
      await expect(page.locator('#onboarding-grants')).toHaveCount(0);
      await expect(page.locator('#onboarding-connect [data-source="codex"]')).toHaveCount(0);
      await expect(page.locator('#onboarding-connect [data-source="claude-code"]')).toBeVisible();
      // The person agreed to the collecting. The first read, which a model does, waits for a press.
      await expect(page.locator('#onboarding-read')).toBeVisible();
      await expect(page.locator('#onboarding-start-read')).toBeEnabled();
      await expect(page.locator('#onboarding-read-card')).toHaveCount(0);
      expect(agent.starts).toHaveLength(0);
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

type GrantState = 'granted' | 'denied' | 'not_asked' | 'browser_not_running';

interface StandInGrant {
  readonly name: string;
  readonly state: GrantState;
  readonly browsers?: readonly { readonly name: string; readonly state: GrantState }[];
}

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
  /** What it answers when it is asked what a setup takes. */
  estimate: Readonly<Record<string, unknown>>;
  /** The `connectors` of its status, when it tells them. */
  connectors: Readonly<Record<string, unknown>> | undefined;
  /** The `facts` of its status, when it tells them. */
  readonly facts: Readonly<Record<string, unknown>> | undefined;
  /** The settings it holds once a change was saved; before that it was not answered. */
  settings: string | undefined;
  /** The model its status names, when it is not the usual one. */
  model: string | undefined;
  /** How many times the window asked for its status. */
  looks: number;
  /** The permissions of its `screen` row, and the state of that row. */
  grants: readonly StandInGrant[];
  screen: 'off' | 'collecting' | 'needs_permission';
}

/** What the agent of a Mac tells: the window in front, then the browsers, which macOS asks for itself. */
function macGrants(accessibility: GrantState, automation: GrantState): StandInGrant[] {
  return [
    { name: 'accessibility', state: accessibility },
    {
      name: 'automation',
      state: automation,
      browsers: [
        { name: 'Chrome', state: automation },
        { name: 'Safari', state: automation },
      ],
    },
  ];
}

/** The estimate of a setup of 59 sessions on a Claude Team plan. */
const estimated = {
  state: 'ready',
  sessions: 59,
  text_bytes: 6_000_000,
  calls: 120,
  minutes: { low: 22, high: 55 },
  tokens: { low: 2_766_666, high: 10_200_000 },
  usd: { low: 25, high: 74 },
  pays: 'plan',
  plan: 'Team',
};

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
    estimate: estimated,
    connectors: undefined,
    facts: undefined,
    settings: undefined,
    model: undefined,
    looks: 0,
    grants: [
      { name: 'accessibility', state: 'granted' },
      { name: 'screen_recording', state: 'denied' },
      { name: 'automation', state: 'browser_not_running' },
      { name: 'input_monitoring', state: 'granted' },
    ],
    screen: 'off',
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
  if (line === 'settings-get' && agent.settings !== undefined) {
    return agent.settings;
  }
  if (line === 'settings-get') {
    return settingsReply(agent.switchOn, { supported: true, on: false }, false, {
      answered: false,
      sources: agent.sources,
    });
  }
  if (line.startsWith('settings-set ')) {
    agent.sets.push(JSON.parse(line.slice('settings-set '.length)) as Record<string, unknown>);
    if (agent.refuse) {
      return JSON.stringify({ error: 'the settings file cannot be written' });
    }
    const change = agent.sets.at(-1)?.collection as { enabled?: boolean } | undefined;
    agent.settings = settingsReply(change?.enabled !== false, { supported: true, on: true });
    return agent.settings;
  }
  if (line.startsWith('dashboard-setup-start')) {
    agent.starts.push(line);
    return JSON.stringify({ sessions: 0, text_bytes: 0, sent: 0, received: 0, ...agent.run });
  }
  if (line === 'dashboard-setup-estimate {"days":30}') {
    return JSON.stringify(agent.estimate);
  }
  if (line === 'dashboard-setup-status') {
    const run = agent.starts.length === 0 ? { state: 'idle' } : agent.run;
    return JSON.stringify({ sessions: 0, text_bytes: 0, sent: 0, received: 0, ...run });
  }
  if (line === 'status') {
    agent.looks += 1;
  }
  return runningReply({
    pid: agent.pid,
    ...(agent.facts === undefined ? {} : { facts: agent.facts }),
    ...(agent.model === undefined ? {} : { model: agent.model }),
    ...(agent.host === undefined ? {} : { construct: { state: agent.host } }),
    ...(agent.connectors === undefined ? {} : { connectors: agent.connectors }),
    screen: { state: agent.screen, samples_today: 0, grants: agent.grants },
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

/** Starts the first read, once the window has said what it takes. */
async function startRead(page: Page): Promise<void> {
  await page.locator('#onboarding-start-read').click();
}

const estimate = (page: Page) => page.locator('#onboarding-estimate');

test('the first read says how long it takes and who pays, and starts only when Start is pressed', async ({
  session,
}) => {
  const used = { calls: 40, in: 1_000_000, out: 80_000, usd: 16.2, pays: 'plan', plan: 'Team' };
  const agent = standIn({
    run: {
      state: 'reading_and_building',
      sessions: 59,
      progress: { read: 20, total: 59 },
      used: { ...used, seconds: 725 },
    },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await expect(estimate(page)).toContainText(
      'I will read 59 sessions from the last 30 days. This takes about 20 to 55 minutes.',
    );
    await expect(estimate(page)).toContainText(
      'It uses about 2.8M to 10.2M tokens from the limits of your Claude Team plan',
    );
    await expect(page.locator('#onboarding-read')).not.toContainText('a few minutes');
    await expect(page.locator('#onboarding-skip-read')).toBeVisible();
    await screenshotBothThemes(page, 'onboarding-estimate');
    // It waits for the person, however long they look at it.
    const before = agent.looks;
    await expect.poll(() => agent.looks, { timeout: waitMs }).toBeGreaterThan(before + 1);
    expect(agent.starts).toHaveLength(0);

    await startRead(page);
    const now = page.locator('#onboarding-used');
    await expect(now).toHaveText(
      'So far: 12 minutes and 1.1M tokens from the limits of your Claude Team plan.',
    );
    expect(agent.starts).toHaveLength(1);
    await expect(estimate(page)).toHaveCount(0);
    await expect(page.locator('#onboarding-start-read')).toHaveCount(0);
    await screenshotBothThemes(page, 'onboarding-used-so-far');

    agent.run = {
      state: 'done',
      sessions: 59,
      used: { ...used, calls: 118, in: 3_000_000, out: 120_000, seconds: 2460 },
    };
    await expect(now).toHaveText(
      'Used: 41 minutes and 3.1M tokens from the limits of your Claude Team plan.',
      { timeout: waitMs },
    );
    await screenshotBothThemes(page, 'onboarding-used-in-all');
  });
});

test('with an API key the first read says the dollars before it starts', async ({ session }) => {
  const agent = standIn({ estimate: { ...estimated, pays: 'key', plan: undefined } });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await expect(estimate(page)).toContainText(
      'This is real money: about $25 to $74 for about 2.8M to 10.2M tokens',
    );
    await expect(estimate(page)).not.toContainText('limits');
    await screenshotBothThemes(page, 'onboarding-estimate-key');
  });
});

test('a read that cannot be estimated says so and can be started', async ({ session }) => {
  // As an agent of before the estimate answers.
  const agent = standIn({ estimate: { error: 'unknown command' } });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await expect(estimate(page)).toContainText('I could not work out how long this takes.');
    await startRead(page);
    await expect(page.locator('#onboarding-read-card')).toBeVisible();
    expect(agent.starts).toHaveLength(1);
  });
});

test('while the sessions load the first read says so, and can be started when they are loaded', async ({
  session,
}) => {
  const agent = standIn({
    estimate: { state: 'loading' },
    connectors: { 'claude-code': { turns: 0, skipped: 0, scanning: true } },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    const running = page.locator('#onboarding-read-running');
    await expect(estimate(page)).toContainText('Loading your sessions');
    await expect(page.locator('#onboarding-start-read')).toBeDisabled();
    const tool = page.locator('#onboarding-tool-claude-code');
    await expect(tool).toContainText('Loading sessions…');
    await expect(tool).not.toContainText('Connected');
    await expect(page.locator('#onboarding-read-failed')).toHaveCount(0);
    await screenshotBothThemes(page, 'onboarding-loading-sessions');

    agent.connectors = { 'claude-code': { turns: 40, skipped: 0, scanning: false } };
    agent.estimate = { state: 'counting' };
    await expect(estimate(page)).toContainText('Working out how long', { timeout: waitMs });
    await expect(page.locator('#onboarding-start-read')).toBeDisabled();
    agent.estimate = estimated;
    await expect(estimate(page)).toContainText('59 sessions', { timeout: waitMs });
    await startRead(page);
    await expect(running).toHaveText('Reading and building your projects…', { timeout: waitMs });
    await expect(tool).toContainText('Connected', { timeout: waitMs });
    expect(agent.starts).toHaveLength(1);
  });
});

test('that there is no session is said only once the loading is over', async ({ session }) => {
  const none = 'There is no session to read';
  const agent = standIn({
    estimate: { state: 'loading' },
    connectors: { 'claude-code': { turns: 0, skipped: 0, scanning: true } },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await expect(estimate(page)).toContainText('Loading your sessions');
    const before = agent.looks;
    await expect.poll(() => agent.looks, { timeout: waitMs }).toBeGreaterThan(before + 1);
    await expect(page.locator('#onboarding-read')).not.toContainText(none);

    agent.connectors = { 'claude-code': { turns: 0, skipped: 0, scanning: false } };
    agent.estimate = { state: 'empty' };
    await expect(estimate(page)).toHaveText(`${none} in the last 30 days yet.`, {
      timeout: waitMs,
    });
    await screenshotBothThemes(page, 'onboarding-no-session');
  });
});

test('a tool that was just chosen is connecting until the agent has looked, and Off only once it is switched off', async ({
  session,
}) => {
  // The agent tells how a tool stood at its last look, which was before the answer.
  const off = { 'claude-code': { turns: 0, skipped: 0, scanning: false, off: true } };
  const agent = standIn({
    run: { state: 'writing_files', loading: true },
    connectors: off,
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    // Every word the badge shows from the answer on, so that one shown for a moment is seen too.
    await page.evaluate(() => {
      const words: string[] = [];
      Object.assign(window, { badgeWords: words });
      new MutationObserver(() => {
        const row = document.querySelector('#onboarding-tool-claude-code')?.textContent ?? '';
        const word = /Connecting…|Loading sessions…|Connected|Off/.exec(row)?.[0];
        if (word !== undefined && words.at(-1) !== word) words.push(word);
      }).observe(document.body, { subtree: true, childList: true, characterData: true });
    });
    const words = () =>
      page.evaluate(() => (window as unknown as { badgeWords: string[] }).badgeWords);
    await page.locator('#consent-allow').click();
    const tool = page.locator('#onboarding-tool-claude-code');
    await expect(tool).toContainText('Connecting…');
    const before = agent.looks;
    await expect.poll(() => agent.looks, { timeout: waitMs }).toBeGreaterThan(before + 1);
    await expect(tool).toContainText('Connecting…');

    agent.connectors = { 'claude-code': { turns: 40, skipped: 0, scanning: false } };
    await expect(tool).toContainText('Connected', { timeout: waitMs });
    expect(await words()).toEqual(['Connecting…', 'Connected']);

    await openSettings(page, 'Connection');
    await page.getByRole('switch', { name: 'Collect from my coding tools' }).click();
    agent.connectors = off;
    await expect.poll(words, { timeout: waitMs }).toEqual(['Connecting…', 'Connected', 'Off']);
  });
});

test('the first read says nothing of what another read would cost', async ({ session }) => {
  const agent = standIn({
    run: { state: 'writing_files', loading: true },
    facts: {
      backfill: {
        state: 'idle',
        left: 0,
        used: { calls: 0, in: 0, out: 0, usd: 0, unpriced_calls: 0 },
      },
    },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await startRead(page);
    await expect(page.locator('#onboarding-read-card')).toBeVisible();
    const before = agent.looks;
    await expect.poll(() => agent.looks, { timeout: waitMs }).toBeGreaterThan(before + 2);
    await expect(page.locator('#onboarding-read')).not.toContainText(/costs nothing|Estimate/);
  });
});

/**
 * Answers the questions with no model set, and chooses the model in Settings, which puts the chat
 * beside the page: the thread is then narrow and low while the first read starts and goes on.
 */
async function readInSideChat(
  session: Session,
  agent: StandIn,
  check: (page: Page) => Promise<void>,
): Promise<void> {
  agent.model = 'not set';
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page, app) => {
      await expect(start(page)).toBeVisible({ timeout: waitMs });
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(1000, 560);
      });
      await page.waitForFunction(() => window.innerHeight <= 560);
      await sayYes(page);
      await tick(page, 'claude_code');
      await tick(page, 'codex');
      await page.locator('#consent-allow').click();
      await expect(page.locator('#onboarding-model')).toBeVisible();
      await openSettings(page, 'Model');
      await check(page);
    },
  );
}

/** How far the thread is scrolled, and how much of it is below what is shown. */
const scrolled = (page: Page) =>
  page.locator('#chat-thread').evaluate((element) => ({
    top: element.scrollTop,
    below: element.scrollHeight - element.scrollTop - element.clientHeight,
  }));

test('a question that does not fit in the window is shown from its start', async ({ session }) => {
  const agent = standIn();
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page, app) => {
      await expect(start(page)).toBeVisible({ timeout: waitMs });
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(1000, 560);
      });
      await page.waitForFunction(() => window.innerHeight <= 560);
      await sayYes(page);
      const title = page.getByText('What should I read?');
      await expect(title).toBeInViewport({ ratio: 1 });
      await expect(page.locator('#onboarding-answer-start')).not.toBeInViewport();
      await screenshotBothThemes(page, 'onboarding-question-low-window');
    },
  );
});

test('beside a page the chat shows what each step of the first read adds', async ({ session }) => {
  const agent = standIn({ run: { state: 'writing_files', loading: true } });
  await readInSideChat(session, agent, async (page) => {
    await expect(page.locator('#onboarding-model')).toBeInViewport({ ratio: 1 });

    agent.model = 'example-model';
    // What it takes and the button that starts it are both in view, with nothing to scroll to.
    await expect(estimate(page)).toBeInViewport({ ratio: 1, timeout: waitMs });
    await expect(page.locator('#onboarding-start-read')).toBeInViewport({ ratio: 1 });
    await screenshotBothThemes(page, 'onboarding-side-chat-estimate');
    await startRead(page);
    const card = page.locator('#onboarding-read-card');
    await expect(card).toBeInViewport({ ratio: 1, timeout: waitMs });
    await expect(page.locator('#onboarding-skip-read')).toBeInViewport({ ratio: 1 });
    await screenshotBothThemes(page, 'onboarding-side-chat-loading');

    agent.run = { state: 'failed', error: 'the model refused to read the sessions' };
    const failed = page.locator('#onboarding-read-failed');
    await expect(failed).toBeInViewport({ ratio: 1, timeout: waitMs });
    // What is left to read is told before it is started again.
    await expect(estimate(page)).toContainText('This takes about');
    await screenshotBothThemes(page, 'onboarding-side-chat-failed');

    agent.run = { state: 'done', sessions: 40 };
    await page.locator('#onboarding-start-read').click();
    await expect(page.locator('#onboarding-ready')).toBeInViewport({ ratio: 1, timeout: waitMs });
    await screenshotBothThemes(page, 'onboarding-side-chat-ready');
  });
});

test('the chat says the first read was cancelled and offers it again', async ({ session }) => {
  const agent = standIn({ run: { state: 'writing_files', loading: true } });
  await readInSideChat(session, agent, async (page) => {
    agent.model = 'example-model';
    await startRead(page);
    await expect(page.locator('#onboarding-read-card')).toBeVisible({ timeout: waitMs });

    agent.run = { state: 'cancelled' };
    const cancelled = page.locator('#onboarding-read-cancelled');
    await expect(cancelled).toHaveText(
      'The setup was cancelled. The dashboard is as it was before.',
      { timeout: waitMs },
    );
    await expect(page.locator('#onboarding-read-card')).toHaveCount(0);
    await expect(page.locator('#onboarding-start-read')).toHaveText('Retry');
    await screenshotBothThemes(page, 'onboarding-side-chat-cancelled');

    agent.run = { state: 'writing_files', loading: true };
    await page.locator('#onboarding-start-read').click();
    await expect(page.locator('#onboarding-read-card')).toBeVisible({ timeout: waitMs });
    await expect(cancelled).toHaveCount(0);
  });
});

test('a person who scrolled up in the onboarding is left there when it goes on', async ({
  session,
}) => {
  const agent = standIn({ run: { state: 'writing_files', loading: true } });
  await readInSideChat(session, agent, async (page) => {
    agent.model = 'example-model';
    await startRead(page);
    await expect(page.locator('#onboarding-read-card')).toBeVisible({ timeout: waitMs });
    await page.locator('#chat-thread').hover();
    await page.mouse.wheel(0, -5000);
    await expect.poll(async () => (await scrolled(page)).top).toBe(0);

    agent.run = { state: 'done', sessions: 40 };
    await expect(page.locator('#onboarding-ready')).toBeVisible({ timeout: waitMs });
    // Two frames: a scroll to the end would have come by then.
    await page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    const { top, below } = await scrolled(page);
    expect(top).toBe(0);
    expect(below).toBeGreaterThan(100);

    // A closed chat has no size, which is no sign that the person is at its end.
    await page.mouse.wheel(0, 120);
    await expect.poll(async () => (await scrolled(page)).top).toBe(120);
    await closeChat(page);
    await page.locator('#ask-bar textarea').click();
    await expect(page.locator('#chat-dock')).toHaveAttribute('data-mode', 'side');
    await expect.poll(async () => (await scrolled(page)).top).toBe(120);
  });
});

test('a chosen tool that is not installed says so at once', async ({ session }) => {
  const agent = standIn({
    connectors: {
      codex: { turns: 0, skipped: 0, scanning: false, off: true, not_installed: true },
    },
  });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'codex');
    await page.locator('#consent-allow').click();
    await expect(page.locator('#onboarding-tool-codex')).toContainText('Not installed');
  });
});

test('the buttons of the pages the first read filled sit under the message on the left, with the icons as large as the ones of other buttons and on the line of the text', async ({
  session,
}) => {
  const agent = standIn({ run: { state: 'done', sessions: 40 } });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'claude_code');
    await page.locator('#consent-allow').click();
    await startRead(page);
    await expect(page.locator('#onboarding-ready')).toBeVisible();
    const messageLeft = await page
      .locator('#onboarding-ready')
      .evaluate((row) => row.previousElementSibling?.getBoundingClientRect().left ?? Number.NaN);
    const first = await page.locator('#onboarding-open-tracker').boundingBox();
    expect(Math.abs((first?.x ?? Number.NaN) - messageLeft)).toBeLessThanOrEqual(1);
    for (const id of ['onboarding-open-tracker', 'onboarding-open-memory']) {
      const icon = await page.locator(`#${id} svg`).boundingBox();
      expect([icon?.width, icon?.height]).toEqual([16, 16]);
      const button = await page.locator(`#${id}`).boundingBox();
      const iconMiddle = (icon?.y ?? 0) + (icon?.height ?? 0) / 2;
      const buttonMiddle = (button?.y ?? 0) + (button?.height ?? 0) / 2;
      expect(Math.abs(iconMiddle - buttonMiddle)).toBeLessThanOrEqual(1);
    }
    await screenshotBothThemes(page, 'onboarding-ready');
  });
});

/** The permissions step of the walk-through, and every button a person can press in it. */
const grantsStep = (page: Page) => page.locator('#onboarding-grants');
const grantsButtons = (page: Page) => grantsStep(page).getByRole('button');

test('apps and websites asks for its permissions after the question, one at a time', async ({
  session,
}) => {
  const agent = standIn({ grants: macGrants('denied', 'not_asked') });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'screen');
    await expect(sourceBox(page, 'screen')).toBeChecked();
    // The question keeps its one button: the permissions are the next step, not rows under it.
    await expect(pick(page).locator('#screen-grants')).toHaveCount(0);
    await expect(pick(page).getByRole('button')).toHaveText(['Continue']);
    await expect(pick(page)).toContainText('the next step shows any that are missing');
    await screenshotBothThemes(page, 'consent-screen');
    for (const source of [...coding, 'new_tool']) {
      await tick(page, source);
    }

    await page.locator('#consent-allow').click();
    await expect(grantsStep(page)).toBeVisible();
    // Nothing else is shown until the person leaves the step.
    await expect(page.locator('#onboarding-connect')).toHaveCount(0);
    await expect(page.locator('#onboarding-read')).toHaveCount(0);

    // The window in front comes first, and has the only button to System Settings.
    await expect(grantsStep(page).locator('#screen-grants > li')).toHaveCount(2);
    await expect(grantsButtons(page)).toHaveText([
      'Open System Settings',
      'Continue without permissions',
    ]);
    await expect(
      grantsStep(page).getByRole('button', { name: 'Open System Settings: Accessibility' }),
    ).toBeVisible();
    await expect(grantsStep(page).locator('#screen-grant-accessibility')).toContainText(
      'turn on "construct-agent"',
    );
    // The browsers were not asked for yet: the row says so and when macOS asks.
    await expect(grantsStep(page).locator('#screen-grant-automation-state')).toHaveText(
      'Not asked yet',
    );
    await expect(grantsStep(page).locator('#screen-grant-automation')).toContainText(
      'macOS asks when Chrome or Safari is next in front',
    );
    await expect(grantsStep(page).locator('#onboarding-grants-without-text')).toContainText(
      'Without Accessibility, Construct sees no app and no website.',
    );
    await grantsStep(page).scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'onboarding-grants');

    // With the window allowed System Settings has nothing left to turn on: the one button is Continue.
    agent.grants = macGrants('granted', 'not_asked');
    await expect(grantsButtons(page)).toHaveText(['Continue'], { timeout: waitMs });
    await screenshotBothThemes(page, 'onboarding-grants-continue');

    // A browser the person refused has a switch in System Settings, so it is the next thing to do.
    agent.grants = macGrants('granted', 'denied');
    await expect(grantsButtons(page)).toHaveText(
      ['Open System Settings', 'Continue without permissions'],
      { timeout: waitMs },
    );
    await expect(
      grantsStep(page).getByRole('button', { name: 'Open System Settings: Automation' }),
    ).toBeVisible();
    await expect(grantsStep(page).locator('#onboarding-grants-without-text')).toContainText(
      'Without Automation, Construct sees the app in front but not the website.',
    );

    agent.grants = macGrants('granted', 'granted');
    await expect(grantsButtons(page)).toHaveText(['Continue'], { timeout: waitMs });
    await page.locator('#onboarding-grants-continue').click();
    await expect(grantsStep(page)).toHaveCount(0);
    await expect(page.locator('#onboarding-answer-grants')).toHaveText('Continue');
    // Apps and websites is no connector: the connect step shows the state of the agent's screen row,
    // which was off when the agent last looked, before the answer switched it on.
    await expect(page.locator('#onboarding-tool-screen')).toContainText('Connecting…');
    // The first read comes after the step, and waits for Start as it does without the step.
    await expect(page.locator('#onboarding-start-read')).toBeVisible();
    expect(agent.starts).toHaveLength(0);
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

test('the person can go on without the permissions, and is told what that leaves out', async ({
  session,
}) => {
  const agent = standIn({ grants: macGrants('denied', 'not_asked'), screen: 'needs_permission' });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'screen');
    await page.locator('#consent-allow').click();
    await expect(grantsStep(page).locator('#onboarding-grants-without-text')).toHaveText(
      'Without Accessibility, Construct sees no app and no website. The other tools you chose are read all the same, and you can allow this later in Settings.',
    );
    await page.locator('#onboarding-grants-without').click();
    await expect(grantsStep(page)).toHaveCount(0);
    await expect(page.locator('#onboarding-answer-grants')).toHaveText(
      'Continue without permissions',
    );
    await expect(page.locator('#onboarding-tool-screen')).toContainText('Needs permission');
    // The permissions were the step before: the tools show the state, with nothing to press for it.
    await expect(page.locator('#onboarding-connect').getByRole('button')).toHaveCount(0);
    await expect(page.locator('#onboarding #screen-grants')).toHaveCount(0);
    await expect(page.locator('#onboarding-start-read')).toBeVisible();
  });
});

test('permissions that were not known in their step are shown with the tools when one is missing', async ({
  session,
}) => {
  const agent = standIn({ grants: [] });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'screen');
    await page.locator('#consent-allow').click();
    await expect(grantsStep(page).locator('#screen-grants-unknown')).toBeVisible();
    await page.locator('#onboarding-grants-continue').click();
    agent.grants = macGrants('denied', 'not_asked');
    agent.screen = 'needs_permission';
    await expect(page.locator('#onboarding-connect #screen-grant-accessibility-open')).toBeVisible({
      timeout: waitMs,
    });
  });
});

test('with every permission given already, apps and websites goes straight to the tools', async ({
  session,
}) => {
  // Before the answer the agent has read no browser, so it cannot tell that they are allowed.
  const agent = standIn({ grants: macGrants('granted', 'not_asked'), screen: 'collecting' });
  await withQuestion(session, agent, async (page) => {
    await tick(page, 'screen');
    await page.locator('#consent-allow').click();
    await expect(page.locator('#onboarding-connect')).toBeVisible();
    await expect(grantsStep(page)).toHaveCount(0);
    await expect(page.locator('#onboarding-answer-grants')).toHaveCount(0);
    await expect(page.locator('#onboarding-tool-screen')).toContainText('Connected');
  });
});

test('a permissions step that does not fit in the window is shown from its start', async ({
  session,
}) => {
  // Four permissions, as the agent of another system tells them, in the smallest window the app has:
  // more rows than it holds.
  const agent = standIn();
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page, app) => {
      await expect(start(page)).toBeVisible({ timeout: waitMs });
      await app.evaluate(({ BrowserWindow }) => {
        BrowserWindow.getAllWindows()[0]?.setContentSize(720, 480);
      });
      await page.waitForFunction(() => window.innerHeight <= 480);
      await sayYes(page);
      await tick(page, 'screen');
      await page.locator('#consent-allow').click();
      await expect(grantsStep(page)).toBeVisible();
      // Two frames: a scroll to the end would have come by then.
      await page.evaluate(
        () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      );
      // The rows are given from the first one down, so the first one is what must not be scrolled past.
      await expect(grantsStep(page).locator('#screen-grants > li').first()).toBeInViewport({
        ratio: 1,
      });
      await expect(page.locator('#onboarding-answer-pick')).not.toBeInViewport();
      await screenshotBothThemes(page, 'onboarding-grants-low-window');
    },
  );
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
  // An agent from before the question outlives every read the window makes of it.
  const agent = standIn({ oldReads: 11 });
  await withStandIn(
    session,
    (line) => standInReply(agent, line),
    async (page) => {
      // Eleven failed reads: the first and ten more, 3 seconds apart on the page's clock.
      await page.clock.install();
      await expect(async () => {
        await page.clock.fastForward(3_000);
        expect(agent.oldReads).toBe(0);
      }).toPass({ timeout: waitMs, intervals: [200] });
      // The reads of this process are used up: the next one would come within 3 seconds and ask.
      await page.clock.fastForward(5_000);
      await page.waitForTimeout(1_000);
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
