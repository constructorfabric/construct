import { useEffect, useState } from 'react';
import { recommendationDays } from '../recommendations-protocol';
import type { Recommendation, RecommendationsResult } from '../recommendations-protocol';
import { lastDays } from './dashboard-period';

/** How long the page waits before it asks again while the agent asks the model or reads the history. */
const retryMs = 2000;

/**
 * How long the page waits before it asks again when the agent could not answer: it is not running
 * yet or restarts, the call ran out of time, or it is an older agent without the command. The
 * answer of an older agent costs nothing, and the others pass, so the card is back soon.
 */
export const unavailableMs = 30_000;

/**
 * How often the page asks again once it has the recommendations. The agent keeps its answer for
 * the work it is for, so a new question to the model is asked only when that work changed.
 */
const refreshMs = 5 * 60_000;

/** What the page knows of the recommendations. */
export type RecommendationsState =
  /** The agent has no answer yet: it is asking the person's model. */
  | { readonly kind: 'working' }
  /** At most three recommendations; none when too little recurs. */
  | { readonly kind: 'ready'; readonly recommendations: readonly Recommendation[] }
  /** The agent cannot give recommendations, for instance because it is an older one. */
  | { readonly kind: 'unavailable' };

/**
 * What the page shows after a look, and when it looks again. `null` is a call that threw.
 */
export function afterLook(reply: RecommendationsResult | null): {
  readonly next: RecommendationsState;
  readonly wait: number;
} {
  if (reply === null) {
    return { next: { kind: 'unavailable' }, wait: unavailableMs };
  }
  if (reply.ok && reply.state === 'done') {
    return { next: { kind: 'ready', recommendations: reply.recommendations }, wait: refreshMs };
  }
  // While the model words the cards the agent gives its own at once: they show, and the page asks
  // again soon for the model's words.
  if (reply.ok && reply.recommendations.length > 0) {
    return { next: { kind: 'ready', recommendations: reply.recommendations }, wait: retryMs };
  }
  if (reply.ok || reply.reading === true) {
    return { next: { kind: 'working' }, wait: retryMs };
  }
  return { next: { kind: 'unavailable' }, wait: unavailableMs };
}

/**
 * The recommendations of the last 30 days. The agent answers at once, with `working` and its own
 * cards while the model is asked, so the page shows them and asks again every few seconds until it
 * has the model's words. Recommendations
 * the page already shows stay on show while it asks again or the agent does not answer.
 */
export function useRecommendations(): RecommendationsState {
  const [state, setState] = useState<RecommendationsState>({ kind: 'working' });
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = async (): Promise<void> => {
      let reply: RecommendationsResult | null = null;
      try {
        reply = await window.constructAgent.getRecommendations({
          days: lastDays(recommendationDays, new Date()),
        });
      } catch {
        reply = null;
      }
      if (cancelled) {
        return;
      }
      const { next: shown, wait } = afterLook(reply);
      // Cards that are on show give way to cards, not to a wait or a failure.
      setState((current) => (current.kind === 'ready' && shown.kind !== 'ready' ? current : shown));
      timer = setTimeout(() => {
        void look();
      }, wait);
    };
    void look();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, []);
  return state;
}
