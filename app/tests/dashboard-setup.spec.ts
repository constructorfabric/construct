import type { Page } from '@playwright/test';
import { agentSources } from './dashboard-shared';
import { expect, openSettings, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { screenshotBothThemes } from './screenshots';

/** The section at the top of the window, so a screenshot shows the section and not the form above it. */
async function shoot(page: Page, name: string): Promise<void> {
  await page.locator('#setup-section-title').evaluate((heading) => {
    heading.scrollIntoView({ block: 'start' });
  });
  await screenshotBothThemes(page, name);
}

/** The choice of the model at the top of the window, with the text that says what it answers. */
async function shootChoice(page: Page, name: string): Promise<void> {
  await page.getByRole('tab', { name: 'Model', exact: true }).click();
  await page.locator('#harness-section-title').evaluate((heading) => {
    heading.scrollIntoView({ block: 'start' });
  });
  await screenshotBothThemes(page, name);
  await page.getByRole('tab', { name: 'Dashboard', exact: true }).click();
}

type Phase = 'idle' | 'writing_files' | 'reading_and_building' | 'done' | 'failed' | 'cancelled';

/** What the stand-in agent answers, and what it has been asked. */
interface Agent {
  phase: Phase;
  /** The run waits for the sessions to be collected. */
  loading: boolean;
  modelSet: boolean;
  /** The chosen answerer of the chat and the labels. */
  harness: 'model' | 'claude-code';
  sessions: number;
  textBytes: number;
  sent: number;
  received: number;
  report: string;
  /** The reason the next start fails with: the run starts and ends `failed`. */
  failNext: string | null;
  /** The agent answers every setup command with an error, as one that cannot be reached would. */
  down: boolean;
  /** The reason the next start is refused with: no run starts. */
  refuseNext: string | null;
  /** The sessions with activity the period holds. */
  periodSessions: number;
  /** What a setup takes; with none the agent does not know the question, as an older one. */
  estimate?: Readonly<Record<string, unknown>>;
  /** What the run has used. */
  used?: Readonly<Record<string, unknown>>;
  readonly lines: string[];
}

function newAgent(overrides: Partial<Agent> = {}): Agent {
  return {
    phase: 'idle',
    loading: false,
    modelSet: true,
    harness: 'model',
    sessions: 0,
    textBytes: 0,
    sent: 0,
    received: 0,
    report: '',
    failNext: null,
    down: false,
    refuseNext: null,
    periodSessions: 12,
    lines: [],
    ...overrides,
  };
}

const report = [
  '## Trackers',
  '',
  '- Tracker one: 3 projects',
  '- Tracker two: 2 projects',
  '',
  'Read [how the dashboard works](https://example.invalid/guide).',
].join('\n');

function statusReply(agent: Agent, error?: string): string {
  return JSON.stringify({
    state: agent.phase,
    sessions: agent.sessions,
    text_bytes: agent.textBytes,
    sent: agent.sent,
    received: agent.received,
    ...(agent.loading ? { loading: true } : {}),
    ...(agent.used === undefined ? {} : { used: agent.used }),
    ...(agent.phase === 'failed' ? { error } : {}),
    ...(agent.phase === 'done' ? { report: agent.report } : {}),
  });
}

function settingsReply(agent: Agent): string {
  return JSON.stringify({
    chat: { harness: agent.harness },
    model: agent.modelSet
      ? { base_url: 'https://example.invalid/v1', model: 'example-model', api_key_set: true }
      : { base_url: '', model: '', api_key_set: false },
    collection: {
      enabled: true,
      claude_code: true,
      codex: true,
      chatgpt: true,
      claude_app: true,
      screen: false,
    },
    supports: { screen: false },
    notice: null,
    answered: true,
    sources: agentSources(false),
  });
}

function reply(agent: Agent, line: string): string {
  agent.lines.push(line.split(' ')[0] ?? '');
  if (agent.down && line.startsWith('dashboard-setup-')) {
    return JSON.stringify({ error: 'the agent is not available' });
  }
  if (line === 'dashboard-setup-start {"days":30}') {
    if (agent.refuseNext !== null) {
      const reason = agent.refuseNext;
      agent.refuseNext = null;
      return JSON.stringify({ error: reason });
    }
    if (agent.failNext !== null) {
      const reason = agent.failNext;
      agent.failNext = null;
      agent.phase = 'failed';
      return statusReply(agent, reason);
    }
    agent.phase = 'writing_files';
    agent.sessions = 0;
    agent.textBytes = 0;
    agent.sent = 0;
    agent.received = 0;
    return statusReply(agent);
  }
  if (line === 'dashboard-setup-estimate {"days":30}' && agent.estimate !== undefined) {
    return JSON.stringify(agent.estimate);
  }
  if (line === 'dashboard-setup-status') {
    return statusReply(agent, 'there is no session to read in this period');
  }
  if (line === 'dashboard-setup-cancel') {
    agent.phase = 'cancelled';
    return statusReply(agent);
  }
  if (line.startsWith('dashboard-numbers ')) {
    return JSON.stringify({
      total_minutes: 600,
      session_count: agent.periodSessions,
      hidden_project_count: 0,
      groups: [],
      days: [{ label: '2026-11-18', minutes: 600 }],
    });
  }
  if (line === 'settings-get') {
    return settingsReply(agent);
  }
  return JSON.stringify({ status: 'running', version: '0.1.0', pid: 42, model: 'example' });
}

/** Answers the window's calls with `agent` and opens the Settings page. */
async function withAgent(
  session: Session,
  agent: Agent,
  check: (page: Page) => Promise<void>,
): Promise<void> {
  await withStandIn(
    session,
    (line) => reply(agent, line),
    async (page) => {
      await openSettings(page, 'Dashboard');
      await check(page);
    },
  );
}

const start = (page: Page) => page.locator('#setup-start');
const steps = (page: Page) => page.locator('#setup-steps');
const sizes = (page: Page) => page.locator('#setup-sizes');

/** A run that is at the first step with some files written. */
function writing(agent: Agent): void {
  agent.phase = 'writing_files';
  agent.sessions = 2;
  agent.textBytes = 1536;
}

function finish(agent: Agent): void {
  agent.phase = 'done';
  agent.sessions = 12;
  agent.textBytes = 48 * 1024;
  agent.sent = 3 * 1024 * 1024;
  agent.received = 20 * 1024;
  agent.report = report;
}

test('a press shows the steps and the sizes, then the report and a link to the dashboard', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(start(page)).toHaveText('Enable my dashboard');
    await expect(start(page)).toBeEnabled();
    await expect(page.locator('#setup-hint')).toHaveText(
      'The last 30 days hold 12 sessions with activity.',
    );
    await shoot(page, 'setup-button');

    await start(page).click();
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('[data-step="writing_files"]')).toHaveAttribute(
      'data-state',
      'running',
    );
    await expect(page.locator('[data-step="reading_and_building"]')).toHaveAttribute(
      'data-state',
      'waiting',
    );
    expect(agent.lines).toContain('dashboard-setup-start');

    // The page asks again each second: the sizes follow the agent.
    writing(agent);
    await expect(sizes(page)).toContainText('Read so far: 2 sessions, 1.5 KB of text.');
    await expect(page.locator('#setup-cancel')).toBeVisible();

    agent.phase = 'reading_and_building';
    agent.sessions = 12;
    agent.textBytes = 48 * 1024;
    agent.sent = 2048;
    agent.received = 512;
    await expect(page.locator('[data-step="writing_files"]')).toHaveAttribute('data-state', 'done');
    await expect(page.locator('[data-step="reading_and_building"]')).toHaveAttribute(
      'data-state',
      'running',
    );
    await expect(sizes(page)).toContainText('Model: 2.0 KB sent, 512 B received.');
    await shoot(page, 'setup-loader');

    finish(agent);
    await expect(page.locator('#setup-done')).toHaveText('The dashboard is built.');
    await expect(page.getByRole('heading', { name: 'What was found' })).toBeVisible();
    await expect(page.locator('#setup-report')).toContainText('Tracker one: 3 projects');
    await expect(page.locator('#setup-report').getByText('how the dashboard works')).toBeVisible();
    await expect(page.locator('#setup-steps')).toHaveCount(0);
    await expect(start(page)).toHaveText('Rebuild my dashboard');
    await shoot(page, 'setup-report');

    // The link goes to the Dashboard page.
    await page.locator('#setup-open-dashboard').click();
    await expect(page.getByRole('heading', { name: 'Dashboard', level: 1 })).toBeVisible();
  });
});

test('the section says what a setup takes before the press, and what it used during and after it', async ({
  session,
}) => {
  const agent = newAgent({ estimate: { state: 'counting' } });
  const estimate = (page: Page) => page.locator('#setup-estimate');
  const used = (page: Page) => page.locator('#setup-used');
  await withAgent(session, agent, async (page) => {
    await expect(estimate(page)).toContainText('Working out how long the setup takes');
    await expect(start(page)).toBeDisabled();

    agent.estimate = {
      state: 'ready',
      sessions: 59,
      minutes: { low: 22, high: 55 },
      tokens: { low: 2_766_666, high: 10_200_000 },
      usd: { low: 25, high: 74 },
      pays: 'key',
    };
    await expect(estimate(page)).toContainText('I will read 59 sessions from the last 30 days.');
    await expect(estimate(page)).toContainText('about 20 to 55 minutes');
    await expect(estimate(page)).toContainText('about $25 to $74');
    // Who pays may change while the page is open, and the page must not go on saying the old one.
    const byKey = agent.estimate;
    agent.estimate = { ...byKey, pays: 'plan', plan: 'Team' };
    await expect(estimate(page)).toContainText('the limits of your Claude Team plan', {
      timeout: 10_000,
    });
    await expect(estimate(page)).not.toContainText('$');
    agent.estimate = byKey;
    await expect(estimate(page)).toContainText('about $25 to $74', { timeout: 10_000 });
    // One count of what there is to read, not two that are counted in two ways.
    await expect(page.locator('#setup-hint')).toHaveCount(0);
    await expect(used(page)).toHaveCount(0);
    await shoot(page, 'setup-estimate');

    const paid = { calls: 40, in: 1_000_000, out: 80_000, usd: 16.2, seconds: 725, pays: 'key' };
    agent.used = paid;
    await start(page).click();
    await expect(steps(page)).toBeVisible();
    await expect(estimate(page)).toHaveCount(0);
    await expect(used(page)).toHaveText(
      'So far: 12 minutes and about $16.20, paid through your API key or provider.',
    );
    await shoot(page, 'setup-used-so-far');

    finish(agent);
    agent.used = { ...paid, calls: 118, usd: 48.1, seconds: 2460 };
    agent.estimate = {
      ...agent.estimate,
      sessions: 0,
      minutes: { low: 2, high: 10 },
      usd: { low: 1, high: 8 },
    };
    await expect(used(page)).toHaveText(
      'Used: 41 minutes and about $48.10, paid through your API key or provider.',
    );
    // The next one is of what is new since.
    await expect(estimate(page)).toContainText('There is no new session to read');
    await expect(start(page)).toHaveText('Rebuild my dashboard');
    await shoot(page, 'setup-used-in-all');
  });
});

test('the first step says that the sessions load while the run waits for them', async ({
  session,
}) => {
  const agent = newAgent({ phase: 'writing_files', loading: true });
  await withAgent(session, agent, async (page) => {
    const first = page.locator('[data-step="writing_files"]');
    await expect(first).toContainText('Loading your sessions');
    await expect(first).toHaveAttribute('data-state', 'running');
    agent.loading = false;
    await expect(first).toContainText('Writing the session files');
  });
});

/** A report with a word longer than the window, a wide table and a long line of code. */
const longReport = [
  '## Trackers',
  '',
  `A very long word: ${'unbroken'.repeat(30)}`,
  '',
  '| Tracker | Projects | Notes |',
  '| --- | --- | --- |',
  `| One | 3 | ${'a long note, '.repeat(20)} |`,
  '',
  '```text',
  `const line = '${'x'.repeat(200)}';`,
  '```',
  '',
  'The end of the report.',
].join('\n');

test('a finished run shows the result in one box with an outline and padding', async ({
  session,
}) => {
  const agent = newAgent();
  finish(agent);
  agent.report = longReport;
  await withAgent(session, agent, async (page) => {
    const done = page.locator('#setup-done');
    await expect(done).toHaveText('The dashboard is built.');

    // The line, the heading and the report share one frame.
    const box = page.locator('#setup-result');
    await expect(box.locator('#setup-done')).toBeVisible();
    await expect(box.locator('#setup-report-title')).toBeVisible();
    await expect(box.locator('#setup-report')).toBeVisible();
    const frame = await box.evaluate((element) => {
      const style = getComputedStyle(element);
      const body = element.firstElementChild;
      return {
        border: style.borderTopWidth,
        borderStyle: style.borderTopStyle,
        padding: body === null ? '0px' : getComputedStyle(body).paddingLeft,
      };
    });
    expect(frame.borderStyle).toBe('solid');
    expect(parseFloat(frame.border)).toBeGreaterThan(0);
    expect(parseFloat(frame.padding)).toBeGreaterThan(0);

    // Nothing of the report is cut or leaves the box: the long word and the code line wrap, and
    // the table scrolls inside its own area.
    await expect(box.locator('#setup-report')).toContainText('The end of the report.');
    const inside = await box.evaluate((element) => {
      const frameBox = element.getBoundingClientRect();
      const leaving = [...element.querySelectorAll('#setup-report *')].filter((node) => {
        // A table scrolls inside its own area: that area's edge has to be inside.
        if (node.closest('table') != null) {
          return false;
        }
        const rect = node.getBoundingClientRect();
        return rect.width > 0 && (rect.left < frameBox.left - 1 || rect.right > frameBox.right + 1);
      });
      return {
        leaving: leaving.map((node) => node.tagName),
        overflow: element.scrollWidth > element.clientWidth,
      };
    });
    expect(inside.overflow).toBe(false);
    expect(inside.leaving).toEqual([]);
    await expect(box.getByRole('table')).toBeVisible();
    // The wide table is held by an area that scrolls, so no column is cut.
    const scrolls = await box
      .getByRole('table')
      .evaluate(
        (table) =>
          (table.parentElement?.scrollWidth ?? 0) > (table.parentElement?.clientWidth ?? 0),
      );
    expect(scrolls).toBe(true);
    await expect(box.getByText('unbroken'.repeat(30), { exact: false })).toBeVisible();
    // The code line is whole: all of its text is there and the block does not clip or scroll it.
    const code = await box.locator('pre').evaluate((block) => ({
      text: block.textContent ?? '',
      clipped: block.scrollWidth > block.clientWidth,
    }));
    expect(code.text).toContain(`const line = '${'x'.repeat(200)}';`);
    expect(code.clipped).toBe(false);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);

    // The button that opens the dashboard sits below the box with a gap.
    const gap = await page.evaluate(() => {
      const card = document.querySelector('#setup-result');
      const link = document.querySelector('#setup-open-dashboard');
      if (!card || !link) return -1;
      return link.getBoundingClientRect().top - card.getBoundingClientRect().bottom;
    });
    expect(gap).toBeGreaterThan(0);
    await shoot(page, 'setup-report-long');
  });
});

test('Cancel ends the run and the button is there again', async ({ session }) => {
  const agent = newAgent();
  writing(agent);
  await withAgent(session, agent, async (page) => {
    // A window opened in the middle of a run shows the run.
    await expect(steps(page)).toBeVisible();
    await expect(sizes(page)).toContainText('Read so far: 2 sessions');
    await page.locator('#setup-cancel').click();
    await expect(page.locator('#setup-cancelled')).toHaveText(
      'The setup was cancelled. The dashboard is as it was before.',
    );
    expect(agent.lines).toContain('dashboard-setup-cancel');
    await expect(steps(page)).toHaveCount(0);
    await expect(start(page)).toHaveText('Enable my dashboard');
    await expect(start(page)).toBeEnabled();
  });
});

test('a failure shows its reason, and Retry starts the run again', async ({ session }) => {
  const agent = newAgent({ failNext: 'there is no session to read in this period' });
  await withAgent(session, agent, async (page) => {
    await start(page).click();
    await expect(page.locator('#setup-failed')).toHaveText(
      'The setup failed: there is no session to read in this period. Press Retry to start it again. It keeps its notes on the sessions it has read and goes on from there.',
    );
    await expect(start(page)).toHaveText('Retry');
    await shoot(page, 'setup-failed');

    await start(page).click();
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('#setup-failed')).toHaveCount(0);
    expect(agent.lines.filter((line) => line === 'dashboard-setup-start')).toHaveLength(2);
  });
});

test('a run started in the chat replaces the refusal on the page, with no Retry', async ({
  session,
}) => {
  const agent = newAgent({
    refuseNext: 'collection is off, so the setup does not run',
    periodSessions: 0,
  });
  await withAgent(session, agent, async (page) => {
    await start(page).click();
    await expect(page.locator('#setup-failed')).toContainText(
      'collection is off, so the setup does not run',
    );
    await expect(page.locator('#setup-hint')).toHaveText(
      'The last 30 days hold 0 sessions with activity.',
    );

    // Collection is turned on, and the run starts from the chat: the page is not pressed again.
    agent.periodSessions = 5;
    await expect(page.locator('#setup-hint')).toHaveText(
      'The last 30 days hold 5 sessions with activity.',
    );
    writing(agent);
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('#setup-failed')).toHaveCount(0);
    await expect(start(page)).toHaveCount(0);
    expect(agent.lines.filter((line) => line === 'dashboard-setup-start')).toHaveLength(1);
  });
});

const endedBetweenPolls: {
  readonly name: string;
  readonly end: (agent: Agent) => void;
  readonly outcome: string;
  readonly text: string;
  readonly button: string;
}[] = [
  {
    name: 'finished',
    end: finish,
    outcome: '#setup-done',
    text: 'The dashboard is built.',
    button: 'Rebuild my dashboard',
  },
  {
    name: 'failed',
    end: (agent) => {
      agent.phase = 'failed';
    },
    outcome: '#setup-failed',
    text: 'The setup failed: there is no session to read in this period.',
    button: 'Retry',
  },
  {
    name: 'was cancelled',
    end: (agent) => {
      agent.phase = 'cancelled';
    },
    outcome: '#setup-cancelled',
    text: 'The setup was cancelled.',
    button: 'Enable my dashboard',
  },
];

for (const { name, end, outcome, text, button } of endedBetweenPolls) {
  test(`a run that ${name} between two polls replaces the refusal on the page`, async ({
    session,
  }) => {
    const agent = newAgent({ refuseNext: 'collection is off, so the setup does not run' });
    await withAgent(session, agent, async (page) => {
      await start(page).click();
      await expect(page.locator('#setup-failed')).toContainText(
        'collection is off, so the setup does not run',
      );

      // A run started in the chat ends before the page asks again: the page never sees it going.
      end(agent);
      await expect(page.locator(outcome)).toContainText(text);
      await expect(page.getByText('collection is off, so the setup does not run')).toHaveCount(0);
      await expect(start(page)).toHaveText(button);
      expect(agent.lines.filter((line) => line === 'dashboard-setup-start')).toHaveLength(1);
    });
  });
}

test('Rebuild my dashboard starts a second run', async ({ session }) => {
  const agent = newAgent();
  finish(agent);
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#setup-report')).toContainText('Tracker two: 2 projects');
    await expect(start(page)).toHaveText('Rebuild my dashboard');
    // The hint holds the sessions of the period and the text the last run read.
    await expect(page.locator('#setup-hint')).toHaveText(
      'The last 30 days hold 12 sessions with activity. The last run read 48.0 KB of text.',
    );
    await start(page).click();
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('#setup-report')).toHaveCount(0);
    expect(agent.lines.filter((line) => line === 'dashboard-setup-start')).toHaveLength(1);

    finish(agent);
    await expect(page.locator('#setup-done')).toBeVisible();
    await expect(start(page)).toHaveText('Rebuild my dashboard');
  });
});

test('with no model the button explains why and the link goes to the model section', async ({
  session,
}) => {
  const agent = newAgent({ modelSet: false });
  await withAgent(session, agent, async (page) => {
    await expect(start(page)).toBeDisabled();
    await expect(page.locator('#setup-no-model')).toContainText('No model is set');
    // Claude Code builds it too, so the hint offers it.
    await expect(page.locator('#setup-no-model')).toContainText('Choose Claude Code above');
    await expect(start(page)).toHaveAttribute('aria-describedby', 'setup-no-model');
    await shoot(page, 'setup-no-model');
    await shootChoice(page, 'choice-my-model');

    await page.locator('#setup-go-to-model').click();
    await expect(page.locator('#model-base-url')).toBeFocused();
    expect(agent.lines).not.toContain('dashboard-setup-start');
  });
});

test('with Claude Code chosen and no model saved the dashboard is built on Claude Code', async ({
  session,
}) => {
  const agent = newAgent({ modelSet: false, harness: 'claude-code' });
  await withAgent(session, agent, async (page) => {
    await page.getByRole('tab', { name: 'Model', exact: true }).click();
    await expect(page.locator('#harness-section-title').locator('xpath=..')).toContainText(
      'writes the labels of your tasks and activities in the Time tracker',
    );
    // No model is asked for: the run is offered as with a model.
    await page.getByRole('tab', { name: 'Dashboard', exact: true }).click();
    await expect(page.locator('#setup-no-model')).toHaveCount(0);
    await expect(start(page)).toHaveText('Enable my dashboard');
    await expect(start(page)).toBeEnabled();
    await shoot(page, 'setup-claude-code');
    await shootChoice(page, 'choice-claude-code');

    await start(page).click();
    await expect(steps(page)).toBeVisible();
    expect(agent.lines).toContain('dashboard-setup-start');
  });
});

test('an agent that cannot be reached mid-run is said, and the run is shown again when it answers', async ({
  session,
}) => {
  const agent = newAgent();
  writing(agent);
  await withAgent(session, agent, async (page) => {
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('#setup-unreachable')).toHaveCount(0);

    agent.down = true;
    await expect(page.locator('#setup-unreachable')).toContainText('the agent is not available');
    // The run is still there, and so is Cancel; a press that fails says so too.
    await expect(steps(page)).toBeVisible();
    await expect(page.locator('#setup-cancel')).toBeEnabled();
    await page.locator('#setup-cancel').click();
    await expect(page.locator('#setup-unreachable')).toBeVisible();
    await expect(page.locator('#setup-cancel')).toBeEnabled();
    await shoot(page, 'setup-unreachable');

    agent.down = false;
    await expect(page.locator('#setup-unreachable')).toHaveCount(0);
    await expect(sizes(page)).toContainText('Read so far: 2 sessions');
  });
});
