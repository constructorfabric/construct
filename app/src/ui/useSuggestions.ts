import { useCallback, useEffect, useState } from 'react';
import { failureWhileNew, newCount as countNew } from '../suggestions-protocol';
import type { DismissFailure, Suggestion } from '../suggestions-protocol';
import { createReadOrder } from './read-order';

/** How often the app asks for the suggestions while the agent runs, so the count stays current. */
const pollMs = 5000;

/**
 * Whether the agent can be asked: not known yet (the app has not heard from it, or could not tell),
 * yes, or no (it is stopped).
 */
export type AgentReach = 'waiting' | 'running' | 'absent';

/** What the app knows of the suggestions. */
export type SuggestionsState =
  | { readonly kind: 'reading' }
  /** The agent is not running, so nothing is read until it is. */
  | { readonly kind: 'absent' }
  | { readonly kind: 'failed'; readonly reason: string }
  | {
      readonly kind: 'ready';
      readonly suggestions: readonly Suggestion[];
      /** Why the last dismiss failed, for the suggestion it was about. */
      readonly dismissFailed: DismissFailure | null;
    };

export interface Suggestions {
  readonly state: SuggestionsState;
  /** How many suggestions are new; the sidebar shows it. */
  readonly newCount: number;
  readonly dismiss: (id: string) => void;
}

export function useSuggestions(agent: AgentReach): Suggestions {
  const [state, setState] = useState<SuggestionsState>({ kind: 'reading' });
  // Keeps the answers in order. A read or a Dismiss that began before the agent's reach changed
  // says nothing when its answer comes: an agent that has since stopped must not bring its list
  // back or turn "not running" into a failure. And an answer is dropped when a read that began
  // after it has already been shown, so a poll that was slow cannot bring back a card that the
  // read after a Dismiss no longer has.
  const [order] = useState(createReadOrder);
  const read = useCallback(async (): Promise<void> => {
    const began = order.begin();
    let next: (current: SuggestionsState) => SuggestionsState;
    try {
      const result = await window.constructAgent.getSuggestions();
      next = (current) =>
        result.ok
          ? {
              kind: 'ready',
              suggestions: result.suggestions,
              dismissFailed: failureWhileNew(
                result.suggestions,
                current.kind === 'ready' ? current.dismissFailed : null,
              ),
            }
          : { kind: 'failed', reason: result.error };
    } catch {
      next = () => ({ kind: 'failed', reason: 'the app could not ask the agent' });
    }
    if (began.shows()) {
      setState(next);
    }
  }, [order]);
  useEffect(() => {
    order.reachChanged();
    if (agent === 'absent') {
      setState({ kind: 'absent' });
    }
    if (agent !== 'running') {
      return;
    }
    // The agent is back: the page reads again rather than keep saying it is not running.
    setState((current) => (current.kind === 'absent' ? { kind: 'reading' } : current));
    void read();
    const timer = setInterval(() => void read(), pollMs);
    return () => {
      clearInterval(timer);
    };
  }, [agent, read, order]);
  const dismiss = useCallback(
    (id: string): void => {
      // Only its reach is asked of this one: a Dismiss shows nothing of its own but a failure.
      const began = order.begin();
      // A new try starts clean: the failure of the last one is not told beside the next.
      setState((current) =>
        current.kind === 'ready' ? { ...current, dismissFailed: null } : current,
      );
      void (async () => {
        let reason: string | null;
        try {
          const result = await window.constructAgent.dismissSuggestion(id);
          reason = result.ok ? null : result.error;
        } catch {
          reason = 'the app could not ask the agent';
        }
        await read();
        if (reason !== null && began.sameReach()) {
          setState((current) =>
            current.kind === 'ready'
              ? {
                  ...current,
                  dismissFailed: failureWhileNew(current.suggestions, { id, reason }),
                }
              : current,
          );
        }
      })();
    },
    [read, order],
  );
  const newCount = state.kind === 'ready' ? countNew(state.suggestions) : 0;
  return { state, newCount, dismiss };
}
