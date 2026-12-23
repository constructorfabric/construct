import { describe, expect, it } from 'vitest';
import { parseCost } from '../src/first-read-cost-protocol';
import { firstReadCostText } from '../src/first-read-cost-text';

const status = (backfill: object): string =>
  JSON.stringify({ status: 'running', facts: { backfill } });
const used = { calls: 4, in: 96000, out: 1800, usd: 0.24, unpriced_calls: 0 };
const idle = (estimate: object): string => status({ state: 'idle', left: 0, used, estimate });
const textOf = (line: string): string | null => {
  const cost = parseCost(line);
  return cost && firstReadCostText(cost);
};

describe('the cost of the first read', () => {
  it('reads the estimate of an idle status, and says it is an estimate', () => {
    expect(
      textOf(
        idle({
          estimate: true,
          basis: 'default',
          prompts: 126,
          in: 3024000,
          out: 56700,
          usd: 7.56,
        }),
      ),
    ).toBe('Estimate: about 3.1M tokens, about $7.56 at API prices, from 126 prompts.');
  });

  it('has no price to show when the model gives none', () => {
    expect(textOf(idle({ estimate: true, prompts: 3, in: 72000, out: 1350, usd: null }))).toBe(
      'Estimate: about 73k tokens, from 3 prompts. This model has no API price.',
    );
  });

  it('refuses an estimate that is not marked', () => {
    expect(() => parseCost(idle({ prompts: 3, in: 1, out: 1 }))).toThrow();
  });

  it('says there is nothing to read when no prompt would be sent', () => {
    expect(textOf(idle({ estimate: true, prompts: 0, in: 0, out: 0, usd: 0 }))).toMatch(
      /^Nothing to read/,
    );
  });

  it.each([
    ['running', 'Used so far: 96,000 tokens in, 1,800 out, $0.24 at API prices.'],
    ['done', 'Used: 96,000 tokens in, 1,800 out, $0.24 at API prices.'],
    [
      'stopped',
      'Stopped after failed prompts. Used: 96,000 tokens in, 1,800 out, $0.24 at API prices.',
    ],
  ])('shows what a run that is %s has used', (state, text) => {
    expect(textOf(status({ state, used }))).toBe(text);
  });

  it('leaves the price out when a call had none', () => {
    expect(textOf(status({ state: 'done', used: { ...used, usd: 0, unpriced_calls: 2 } }))).toBe(
      'Used: 96,000 tokens in, 1,800 out.',
    );
  });

  it('says there is nothing to read when an idle manager has no estimate', () => {
    expect(textOf(status({ state: 'idle', used }))).toMatch(/^Nothing to read/);
  });

  it('has no cost without a manager', () => {
    expect(parseCost(JSON.stringify({ status: 'running' }))).toBeNull();
  });
});
