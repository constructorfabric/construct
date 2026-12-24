import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { failureWhileNew, newCount as countNew, withReplying } from '../suggestions-protocol';
import type { DismissFailure, Suggestion } from '../suggestions-protocol';
import { useShownError } from './queries/failure';
import {
  useListOwner,
  useSuggestionCommand,
  useSuggestionList,
  type AgentReach,
  type SuggestionAction,
} from './queries/suggestions';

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
      /** Why the last close or reply failed, for the suggestion it was about. */
      readonly settleFailed: { readonly id: string; readonly reason: string } | null;
      /** The suggestions whose run or reply is being answered: they show as running. */
      readonly replying: ReadonlySet<string>;
    };

export interface Suggestions {
  readonly state: SuggestionsState;
  /** How many suggestions are new; the sidebar shows it. */
  readonly newCount: number;
  readonly dismiss: (id: string) => void;
  readonly close: (id: string) => void;
  /** Answers true when the agent took the reply; its draft is dropped then. */
  readonly reply: (id: string, text: string) => Promise<boolean>;
  /**
   * Has the agent do what the person typed, for a suggestion with no option to run. Answers true
   * when the run ended well; its draft is dropped then.
   */
  readonly instruct: (id: string, text: string) => Promise<boolean>;
  /** Runs an option of a suggestion (or keeps it in Memory); the agent answers when it is done. */
  readonly choose: (id: string, option: string) => void;
  /**
   * The words typed in the field of each card and not yet taken, kept here so they stay when the
   * page is left and opened again. A card has one field at a time, so one text.
   */
  readonly drafts: Readonly<Record<string, string>>;
  readonly clear: () => void;
  readonly setDraft: (id: string, text: string) => void;
}

export function useSuggestions(agent: AgentReach): Suggestions {
  const owner = useListOwner(agent);
  const list = useSuggestionList(agent, owner);
  const { data } = list;
  const error = useShownError(list);
  const command = useSuggestionCommand(owner);
  const [dismissFailed, setDismissFailed] = useState<DismissFailure | null>(null);
  const [settleFailed, setSettleFailed] = useState<{ id: string; reason: string } | null>(null);
  const [replying, setReplying] = useState<ReadonlySet<string>>(new Set());
  const [drafts, setDrafts] = useState<Readonly<Record<string, string>>>({});
  const pending = useRef(new Set<string>());
  const resetActions = useCallback(() => {
    pending.current = new Set();
    setReplying((current) => (current.size === 0 ? current : new Set()));
    setDismissFailed(null);
    setSettleFailed(null);
  }, []);
  // An unknown status does not end an ongoing command. A replacement process does.
  useEffect(resetActions, [owner, resetActions]);
  const clear = useCallback(() => {
    resetActions();
    setDrafts({});
  }, [resetActions]);
  const setDraft = useCallback((id: string, text: string) => {
    setDrafts((current) => {
      const next = { ...current };
      if (text === '') delete next[id];
      else next[id] = text;
      return next;
    });
  }, []);
  const run = async (action: SuggestionAction, text?: string): Promise<boolean> => {
    const { id, kind } = action;
    const active = pending.current;
    if (active.has(id)) return false;
    active.add(id);
    const running = kind !== 'dismiss' && kind !== 'close';
    if (kind === 'dismiss') setDismissFailed(null);
    else setSettleFailed(null);
    if (running) setReplying((current) => new Set(current).add(id));
    const result = await command(action, text);
    active.delete(id);
    if (active !== pending.current) return false;
    if (running)
      setReplying((current) => {
        const next = new Set(current);
        next.delete(id);
        return next;
      });
    if (!result.ok) {
      const failure = { id, reason: result.error };
      if (kind === 'dismiss') setDismissFailed(failure);
      else setSettleFailed(failure);
      return false;
    }
    if ('failed' in result && result.failed) return false;
    if (text !== undefined) setDraft(id, '');
    return true;
  };
  const shown = useMemo((): SuggestionsState => {
    if (owner === 'absent') return { kind: 'absent' };
    if (error) return { kind: 'failed', reason: error.message };
    if (!data) return { kind: 'reading' };
    return {
      kind: 'ready',
      suggestions: replying.size ? withReplying(data, replying) : data,
      dismissFailed: failureWhileNew(data, dismissFailed),
      settleFailed,
      replying,
    };
  }, [owner, data, error, replying, dismissFailed, settleFailed]);
  const newCount = useMemo(
    () => (shown.kind === 'ready' ? countNew(shown.suggestions) : 0),
    [shown],
  );
  return {
    state: shown,
    newCount,
    dismiss: (id) => void run({ kind: 'dismiss', id }),
    close: (id) => void run({ kind: 'close', id }),
    reply: (id, text) => run({ kind: 'reply', id }, text),
    instruct: (id, text) => run({ kind: 'instruct', id }, text),
    choose: (id, option) => void run({ kind: 'choose', id, option }),
    drafts,
    clear,
    setDraft,
  };
}
