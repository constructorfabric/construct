import { describe, expect, it } from 'vitest';
import type { SetupEstimate, SetupPayer } from '../src/dashboard-setup-protocol';
import { estimateTexts, formatSize, usedText } from '../src/ui/setup-text';

describe('a size', () => {
  it('is shown in bytes, kilobytes or megabytes', () => {
    expect(formatSize(0)).toBe('0 B');
    expect(formatSize(1023)).toBe('1023 B');
    expect(formatSize(1536)).toBe('1.5 KB');
    expect(formatSize(5 * 1024 * 1024)).toBe('5.0 MB');
  });
});

const plan: SetupPayer = { kind: 'plan', name: 'Team' };

function ready(
  payer: SetupPayer,
  changes: Partial<Extract<SetupEstimate, { state: 'ready' }>> = {},
): SetupEstimate {
  return {
    state: 'ready',
    sessions: 59,
    minutes: { low: 22, high: 53 },
    tokens: { low: 2_766_666, high: 10_200_000 },
    usd: payer.kind === 'model' ? null : { low: 25, high: 74 },
    payer,
    ...changes,
  };
}

describe('what a setup takes', () => {
  it('says how long, then who pays: the limits of a plan, dollars of a key, tokens of a model', () => {
    const time =
      'I will read 59 sessions from the last 30 days. This takes about 20 to 55 minutes.';
    expect(estimateTexts(ready(plan))).toEqual([
      time,
      'It uses about 2.8M to 10.2M tokens from the limits of your Claude Team plan, the same ones as your own work with Claude.',
    ]);
    expect(estimateTexts(ready({ kind: 'key' }))).toEqual([
      time,
      'This is real money: about $25 to $74 for about 2.8M to 10.2M tokens, paid through the API key or the provider your Claude Code uses.',
    ]);
    expect(estimateTexts(ready({ kind: 'model' }))).toEqual([
      time,
      'This is real money: your own model reads about 2.8M to 10.2M tokens, at the prices of its provider.',
    ]);
    expect(estimateTexts(ready({ kind: 'account' }))).toEqual([
      time,
      'It uses about 2.8M to 10.2M tokens of your Claude Code. With a subscription they come from the limits of your plan. With an API key you pay about $25 to $74.',
    ]);
  });

  it('rounds a long time and says a short one as it is', () => {
    const time = (low: number, high: number) =>
      estimateTexts(ready(plan, { minutes: { low, high } }))[0];
    expect(time(2, 11)).toContain('about 2 to 11 minutes');
    expect(time(50, 170)).toContain('about 50 minutes to 3 hours');
    expect(time(130, 290)).toContain('about 2 to 5 hours');
  });

  it('says when no session is new, and when nothing can be said', () => {
    expect(estimateTexts(ready(plan, { sessions: 0, minutes: { low: 2, high: 10 } }))[0]).toBe(
      'There is no new session to read, so I will only build the dashboard. This takes about 2 to 10 minutes.',
    );
    expect(estimateTexts({ state: 'empty' })).toEqual([
      'There is no session to read in the last 30 days yet.',
    ]);
    expect(estimateTexts({ state: 'failed' })).toEqual([
      'I could not work out how long this takes. With many sessions it can be an hour or more, and it uses your Claude plan or your API key all that time.',
    ]);
  });
});

describe('what a setup used', () => {
  const used = { calls: 118, tokens: 3_120_000, usd: 48.1, seconds: 2460 };

  it('is told by who pays', () => {
    expect(usedText({ ...used, payer: plan }, false)).toBe(
      'Used: 41 minutes and 3.1M tokens from the limits of your Claude Team plan.',
    );
    expect(usedText({ ...used, payer: { kind: 'key' } }, false)).toBe(
      'Used: 41 minutes and about $48.10, paid through your API key or provider.',
    );
    expect(usedText({ ...used, usd: null, payer: { kind: 'model' } }, false)).toBe(
      'Used: 41 minutes and about 3.1M tokens of your own model, at the prices of its provider.',
    );
    expect(usedText({ ...used, payer: { kind: 'account' } }, false)).toBe(
      'Used: 41 minutes and 3.1M tokens of your Claude Code, about $48.10 at API prices.',
    );
  });

  it('says so far while the run goes, and only the time before the first call', () => {
    expect(usedText({ ...used, seconds: 65, payer: plan }, true)).toBe(
      'So far: 1 minute and 3.1M tokens from the limits of your Claude Team plan.',
    );
    const before = { calls: 0, tokens: 0, usd: 0, seconds: 20, payer: plan };
    expect(usedText(before, true)).toBe('So far: less than a minute.');
    expect(usedText({ ...before, seconds: 7500 }, true)).toBe('So far: 2 hours 5 minutes.');
  });
});
