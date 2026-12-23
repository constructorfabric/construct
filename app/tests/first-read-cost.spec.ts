import { agentSources, settingsReply } from './dashboard-shared';
import { expect, runningReply, test, withStandIn } from './fixtures';
import { screenshotBothThemes } from './screenshots';

const waitMs = 30_000;

const used = { calls: 252, in: 3_024_000, out: 56_700, usd: 15.12, unpriced_calls: 0 };

/** What the stand-in agent says of the read: the status of its backfill and the dry run. */
interface Read {
  readonly backfill?: Record<string, unknown>;
  readonly wouldSend: number;
}

/** An idle manager: the estimate for the prompts that wait, none when none waits. */
function idle(prompts: number): Record<string, unknown> {
  const base = {
    state: 'idle',
    left: 0,
    used: { calls: 0, in: 0, out: 0, usd: 0, unpriced_calls: 0 },
  };
  if (prompts === 0) {
    return base;
  }
  return {
    ...base,
    estimate: {
      estimate: true,
      basis: 'default',
      prompts,
      in: prompts * 24_000,
      out: prompts * 450,
      usd: Math.round(prompts * 0.06 * 100) / 100,
    },
  };
}

function reply(read: Read, started: { value: boolean }, line: string): string {
  if (line === 'settings-get') {
    return settingsReply(false, { supported: true, on: false }, false, {
      answered: false,
      sources: agentSources(true),
    });
  }
  if (line.startsWith('settings-set ')) {
    return settingsReply(true, { supported: true, on: true });
  }
  if (line.startsWith('dashboard-setup-start')) {
    started.value = true;
  }
  if (line.startsWith('dashboard-setup')) {
    const state = started.value ? 'reading_and_building' : 'idle';
    return JSON.stringify({ state, sessions: 0, text_bytes: 0, sent: 0, received: 0 });
  }
  return runningReply({
    facts: { backfill: read.backfill ?? idle(read.wouldSend) },
  });
}

const states: readonly { name: string; read: Read; text: RegExp }[] = [
  {
    name: 'estimate-before-start',
    read: { wouldSend: 126 },
    text: /^Estimate: about 3\.1M tokens, about \$7\.56 at API prices, from 126 prompts\.$/,
  },
  {
    name: 'running-with-totals',
    read: { wouldSend: 0, backfill: { state: 'running', left: 40, used } },
    text: /^Used so far: 3,024,000 tokens in, 56,700 out, \$15\.12 at API prices\.$/,
  },
  {
    name: 'finished',
    read: { wouldSend: 0, backfill: { state: 'done', left: 0, used } },
    text: /^Used: 3,024,000 tokens in, 56,700 out, \$15\.12 at API prices\.$/,
  },
  {
    name: 'stopped-after-failed-prompts',
    read: {
      wouldSend: 0,
      backfill: { state: 'stopped', left: 90, error: 'a reason', used: { ...used, calls: 72 } },
    },
    text: /^Stopped after failed prompts\. Used: 3,024,000 tokens in, 56,700 out, \$15\.12 at API prices\.$/,
  },
  {
    name: 'nothing-to-read',
    read: { wouldSend: 0 },
    text: /^Nothing to read from before you started, so the first read costs nothing\.$/,
  },
];

for (const { name, read, text } of states) {
  test(`the first read shows its cost: ${name}`, async ({ session }) => {
    const started = { value: false };
    await withStandIn(
      session,
      (line) => reply(read, started, line),
      async (page) => {
        await expect(page.locator('#onboarding-start')).toBeVisible({ timeout: waitMs });
        await page.locator('label#onboarding-start-yes').click();
        await page.locator('#onboarding-start-continue').click();
        await page.locator('label#consent-claude-code').click();
        await page.locator('#consent-allow').click();
        const line = page.locator('#onboarding-read-cost');
        await expect(line).toHaveText(text);
        // Never the text of a prompt or of the memory: only counts.
        await expect(page.locator('#onboarding-read-card')).toBeVisible();
        await page.locator('#onboarding-read').scrollIntoViewIfNeeded();
        await screenshotBothThemes(page, `first-read-cost-${name}`);
      },
    );
  });
}
