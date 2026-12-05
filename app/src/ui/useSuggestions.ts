import { useCallback, useEffect, useState } from 'react';
import { newCount as countNew } from '../suggestions-protocol';
import type { Suggestion } from '../suggestions-protocol';

/** How often the app asks for the suggestions while the agent runs, so the count stays current. */
const pollMs = 5000;

/** What the app knows of the suggestions. */
export type SuggestionsState =
  | { readonly kind: 'reading' }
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

export function useSuggestions(running: boolean): Suggestions {
  const [state, setState] = useState<SuggestionsState>({ kind: 'reading' });
  const read = useCallback(async (): Promise<void> => {
    try {
      const result = await window.constructAgent.getSuggestions();
      setState((current) =>
        result.ok
          ? {
              kind: 'ready',
              suggestions: result.suggestions,
              dismissFailed: current.kind === 'ready' ? current.dismissFailed : null,
            }
          : { kind: 'failed', reason: result.error },
      );
    } catch {
      setState({ kind: 'failed', reason: 'the app could not ask the agent' });
    }
  }, []);
  useEffect(() => {
    if (!running) {
      return;
    }
    void read();
    const timer = setInterval(() => void read(), pollMs);
    return () => {
      clearInterval(timer);
    };
  }, [running, read]);
  const dismiss = useCallback(
    (id: string): void => {
      void window.constructAgent.dismissSuggestion(id).then(async (result) => {
        await read();
        if (!result.ok) {
          setState((current) =>
            current.kind === 'ready'
              ? { ...current, dismissFailed: { id, reason: result.error } }
              : current,
          );
        }
      });
    },
    [read],
  );
  const newCount = state.kind === 'ready' ? countNew(state.suggestions) : 0;
  return { state, newCount, dismiss };
}
