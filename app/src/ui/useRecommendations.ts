import { useEffect, useState } from 'react';
import { recommendationDays } from '../recommendations-protocol';
import type { Recommendation } from '../recommendations-protocol';
import { lastDays } from './dashboard-period';

/** How long the page waits before it asks again while the agent asks the model or reads the history. */
const retryMs = 2000;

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
 * The recommendations of the last 30 days. The agent answers at once, with `working` while the
 * model is asked, so the page asks again every few seconds until it has the cards. Recommendations
 * the page already shows stay on show while it asks again or the agent does not answer.
 */
export function useRecommendations(): RecommendationsState {
  const [state, setState] = useState<RecommendationsState>({ kind: 'working' });
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = async (): Promise<void> => {
      let wait = refreshMs;
      let next: RecommendationsState | null = null;
      try {
        const reply = await window.constructAgent.getRecommendations({
          days: lastDays(recommendationDays, new Date()),
        });
        if (reply.ok && reply.state === 'done') {
          next = { kind: 'ready', recommendations: reply.recommendations };
        } else if (reply.ok || reply.reading === true) {
          wait = retryMs;
          next = { kind: 'working' };
        } else {
          next = { kind: 'unavailable' };
        }
      } catch {
        next = { kind: 'unavailable' };
      }
      if (cancelled) {
        return;
      }
      const shown = next;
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
