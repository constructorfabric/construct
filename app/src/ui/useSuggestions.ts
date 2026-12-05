import { useCallback, useEffect, useState } from 'react';
import { groupOf, newCount as countNew } from '../suggestions-protocol';
import type { Suggestion } from '../suggestions-protocol';

/** How often the app asks for the suggestions while the agent runs, so the count stays current. */
const pollMs = 5000;

/** Whether the agent can be asked: not known yet (the app has not heard from it), yes, or no. */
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
      readonly dismissFailed: { readonly id: string; readonly reason: string } | null;
    };

export interface Suggestions {
  readonly state: SuggestionsState;
  /** How many suggestions are new; the sidebar shows it. */
  readonly newCount: number;
  readonly dismiss: (id: string) => void;
}

export function useSuggestions(agent: AgentReach): Suggestions {
  const [state, setState] = useState<SuggestionsState>({ kind: 'reading' });
  const read = useCallback(async (): Promise<void> => {
    try {
      const result = await window.constructAgent.getSuggestions();
      setState((current) => {
        if (!result.ok) {
          return { kind: 'failed', reason: result.error };
        }
        // A failed dismiss is told only while its suggestion is still new.
        const failed = current.kind === 'ready' ? current.dismissFailed : null;
        const stillNew =
          failed !== null &&
          result.suggestions.some((s) => s.id === failed.id && groupOf(s) === 'new');
        return {
          kind: 'ready',
          suggestions: result.suggestions,
          dismissFailed: stillNew ? failed : null,
        };
      });
    } catch {
      setState({ kind: 'failed', reason: 'the app could not ask the agent' });
    }
  }, []);
  useEffect(() => {
    if (agent === 'absent') {
      setState({ kind: 'absent' });
    }
    if (agent !== 'running') {
      return;
    }
    void read();
    const timer = setInterval(() => void read(), pollMs);
    return () => {
      clearInterval(timer);
    };
  }, [agent, read]);
  const dismiss = useCallback(
    (id: string): void => {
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
        if (reason !== null) {
          setState((current) =>
            current.kind === 'ready' ? { ...current, dismissFailed: { id, reason } } : current,
          );
        }
      })();
    },
    [read],
  );
  const newCount = state.kind === 'ready' ? countNew(state.suggestions) : 0;
  return { state, newCount, dismiss };
}
