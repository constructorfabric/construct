import { describe, expect, it } from 'vitest';
import { readingHistoryError } from '../src/dashboard-protocol';
import type { Recommendation } from '../src/recommendations-protocol';
import { afterLook, unavailableMs } from '../src/ui/useRecommendations';

const card: Recommendation = {
  category: 'Focus',
  activity: 'PM review',
  title: 'A fixed slot for PM review',
  low: 12,
  high: 24,
  why: 'Tracked: PM review on 8 of the last 30 days.',
};

describe('what the page does after a look at the recommendations', () => {
  it('shows the cards and looks again in a few minutes', () => {
    expect(afterLook({ ok: true, state: 'done', recommendations: [card] })).toEqual({
      next: { kind: 'ready', recommendations: [card] },
      wait: 5 * 60_000,
    });
  });

  it("shows the agent's own cards at once and asks again soon for the model's words", () => {
    expect(afterLook({ ok: true, state: 'working', recommendations: [card] })).toEqual({
      next: { kind: 'ready', recommendations: [card] },
      wait: 2000,
    });
  });

  it('waits and asks again at once while the model or the history is being read', () => {
    expect(afterLook({ ok: true, state: 'working', recommendations: [] })).toEqual({
      next: { kind: 'working' },
      wait: 2000,
    });
    expect(afterLook({ ok: false, error: readingHistoryError, reading: true })).toEqual({
      next: { kind: 'working' },
      wait: 2000,
    });
  });

  it('asks again soon, not in five minutes, when the agent could not answer', () => {
    // The agent is not up yet, restarts, or the call ran out of time: the card must come back
    // without the person leaving the page.
    for (const reply of [
      { ok: false, error: 'the agent is not running' } as const,
      { ok: false, error: 'the agent did not answer in time' } as const,
      { ok: false, error: 'unknown command' } as const,
      null,
    ]) {
      const look = afterLook(reply);
      expect(look.next).toEqual({ kind: 'unavailable' });
      expect(look.wait).toBe(unavailableMs);
    }
    expect(unavailableMs).toBeLessThanOrEqual(60_000);
  });
});
