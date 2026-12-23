import { describe, expect, it } from 'vitest';
import { parseEstimate, parseUsed } from '../src/first-read-cost-protocol';
import { firstReadCostText } from '../src/first-read-cost-text';

const status = (backfill: object): string =>
  JSON.stringify({ status: 'running', facts: { backfill } });
const used = { calls: 4, in: 96000, out: 1800, usd: 0.24, unpriced_calls: 0 };

describe('the cost of the first read', () => {
  it('reads an estimate marked as one, and says it is an estimate', () => {
    const cost = parseEstimate(
      JSON.stringify({
        dry_run: true,
        would_send: 126,
        estimate: {
          estimate: true,
          basis: 'default',
          prompts: 126,
          in: 3024000,
          out: 56700,
          usd: 7.56,
        },
      }),
    );
    expect(firstReadCostText(cost)).toBe(
      'Estimate: about 3.1M tokens, about $7.56 at API prices, from 126 prompts.',
    );
  });

  it('has no price to show when the model gives none', () => {
    const cost = parseEstimate(
      JSON.stringify({
        would_send: 3,
        estimate: { estimate: true, in: 72000, out: 1350, usd: null },
      }),
    );
    expect(firstReadCostText(cost)).toBe(
      'Estimate: about 73k tokens, from 3 prompts. This model has no API price.',
    );
  });

  it('refuses an estimate that is not marked', () => {
    expect(() =>
      parseEstimate(JSON.stringify({ would_send: 3, estimate: { in: 1, out: 1 } })),
    ).toThrow();
  });

  it('says there is nothing to read when no prompt would be sent', () => {
    expect(
      firstReadCostText(parseEstimate(JSON.stringify({ would_send: 0, estimate: {} }))),
    ).toMatch(/^Nothing to read/);
  });

  it.each([
    ['running', 'Used so far: 96,000 tokens in, 1,800 out, $0.24 at API prices.'],
    ['done', 'Used: 96,000 tokens in, 1,800 out, $0.24 at API prices.'],
    [
      'stopped',
      'Stopped after failed prompts. Used: 96,000 tokens in, 1,800 out, $0.24 at API prices.',
    ],
  ])('shows what a run that is %s has used', (state, text) => {
    const cost = parseUsed(status({ state, used }));
    expect(cost && firstReadCostText(cost)).toBe(text);
  });

  it('leaves the price out when a call had none', () => {
    const cost = parseUsed(status({ state: 'done', used: { ...used, usd: 0, unpriced_calls: 2 } }));
    expect(cost && firstReadCostText(cost)).toBe('Used: 96,000 tokens in, 1,800 out.');
  });

  it('has no usage before a run begins, or without a manager', () => {
    expect(parseUsed(status({ state: 'idle', used }))).toBeNull();
    expect(parseUsed(JSON.stringify({ status: 'running' }))).toBeNull();
  });
});
