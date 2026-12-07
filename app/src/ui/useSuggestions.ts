import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { failureWhileNew, newCount as countNew, withReplying } from '../suggestions-protocol';
import type { DismissFailure, Suggestion } from '../suggestions-protocol';
import { createReadOrder } from './read-order';

/** How often the app asks for the suggestions while the agent runs, so the count stays current. */
const pollMs = 5000;

/** What the agent answers to words of the person: a reply, or an instruction that ran. */
type WordsResult =
  | { readonly ok: true; readonly failed?: boolean }
  | { readonly ok: false; readonly error: string };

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
  readonly setDraft: (id: string, text: string) => void;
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
              settleFailed: current.kind === 'ready' ? current.settleFailed : null,
              replying: current.kind === 'ready' ? current.replying : new Set<string>(),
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
  const closing = useRef(new Set<string>());
  const close = useCallback(
    (id: string): void => {
      // A second click while the first is answered would send the command twice.
      if (closing.current.has(id)) {
        return;
      }
      closing.current.add(id);
      void window.constructAgent
        .closeSuggestion(id)
        .catch(() => ({ ok: false as const, error: 'the app could not ask the agent' }))
        .then(async (result) => {
          await read();
          closing.current.delete(id);
          setState((current) =>
            current.kind === 'ready'
              ? { ...current, settleFailed: result.ok ? null : { id, reason: result.error } }
              : current,
          );
        });
    },
    [read],
  );
  /** Sends words to the agent for a suggestion, and shows it running until the run has ended. */
  const send = useCallback(
    async (id: string, ask: () => Promise<WordsResult>): Promise<WordsResult> => {
      setState((current) =>
        current.kind === 'ready'
          ? { ...current, settleFailed: null, replying: new Set(current.replying).add(id) }
          : current,
      );
      // The answer comes when the run has ended; the polling shows it running meanwhile.
      const result = await ask().catch(() => ({
        ok: false as const,
        error: 'the app could not ask the agent',
      }));
      setState((current) =>
        current.kind === 'ready'
          ? { ...current, settleFailed: result.ok ? null : { id, reason: result.error } }
          : current,
      );
      // The id stays replying until the read has the new state, so Send cannot start a second run.
      await read();
      setState((current) => {
        if (current.kind !== 'ready') {
          return current;
        }
        const replying = new Set(current.replying);
        replying.delete(id);
        return { ...current, replying };
      });
      return result;
    },
    [read],
  );
  const [drafts, setDrafts] = useState<Readonly<Record<string, string>>>({});
  const setDraft = useCallback((id: string, text: string): void => {
    setDrafts((current) => ({ ...current, [id]: text }));
  }, []);
  // The text stays until the agent has taken the words, and a run of them has ended well, so a
  // refused or failed try can be sent again without retyping.
  const keeping = useCallback(
    async (id: string, taken: Promise<boolean>): Promise<boolean> => {
      const done = await taken;
      if (done) {
        setDraft(id, '');
      }
      return done;
    },
    [setDraft],
  );
  const reply = useCallback(
    (id: string, text: string): Promise<boolean> =>
      keeping(
        id,
        send(id, () => window.constructAgent.replyToSuggestion(id, text)).then((r) => r.ok),
      ),
    [send, keeping],
  );
  const instruct = useCallback(
    (id: string, text: string): Promise<boolean> =>
      keeping(
        id,
        // A run that failed says so on the card; the words stay, so the next try needs no retyping.
        send(id, () => window.constructAgent.instructSuggestion(id, text)).then(
          (r) => r.ok && r.failed !== true,
        ),
      ),
    [send, keeping],
  );
  const choosing = useRef(new Set<string>());
  const choose = useCallback(
    (id: string, option: string): void => {
      // A second click while the first is answered would start a second run.
      if (choosing.current.has(id)) {
        return;
      }
      choosing.current.add(id);
      // Any option works until it is done: a run until it has ended, Add as my item until the host
      // has kept the commitment, which takes seconds. The row shows it working meanwhile.
      setState((current) =>
        current.kind === 'ready'
          ? { ...current, settleFailed: null, replying: new Set(current.replying).add(id) }
          : current,
      );
      void window.constructAgent
        .chooseSuggestion(id, option)
        .catch(() => ({ ok: false as const, error: 'the app could not ask the agent' }))
        .then(async (result) => {
          choosing.current.delete(id);
          setState((current) => {
            if (current.kind !== 'ready') {
              return current;
            }
            const replying = new Set(current.replying);
            replying.delete(id);
            return {
              ...current,
              replying,
              settleFailed: result.ok ? null : { id, reason: result.error },
            };
          });
          await read();
        });
    },
    [read],
  );
  const shown = useMemo(
    () =>
      state.kind === 'ready'
        ? { ...state, suggestions: withReplying(state.suggestions, state.replying) }
        : state,
    [state],
  );
  const newCount = shown.kind === 'ready' ? countNew(shown.suggestions) : 0;
  return { state: shown, newCount, dismiss, close, reply, instruct, choose, drafts, setDraft };
}
