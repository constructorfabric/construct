import { reads, unavailable } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { refreshSettings } from './queries/settings';
import { useCommands } from './queries/commands';
import { useCallback, useEffect, useRef, useState } from 'react';
import { t } from '../translation';

/** How long the page waits between two looks at the gear while it erases. */
const erasureCheckMs = 1000;

const erasureStatus = {
  queryFn: () =>
    reads()
      .getErasing()
      .catch(() => unavailable),
  gcTime: 0,
};
/** The longest wait for the end of an erasure, counted from the agent's answer. */
const erasureWaitMs = 180_000;

/** What "Delete everything" is doing: nothing yet, asking the agent, waiting for the gear, or at its end. */
export type Erasure =
  | { readonly kind: 'idle' }
  | { readonly kind: 'asking' }
  /** `refused` is what the agent said when it answered with an error but the gear is erasing. */
  | { readonly kind: 'waiting'; readonly refused: string | null }
  | { readonly kind: 'done' }
  /** `refused` is the agent's own reason, which a later look at the gear must not turn into a success. */
  | { readonly kind: 'failed'; readonly reason: string; readonly refused: string | null };

export interface Erasing {
  readonly state: Erasure;
  readonly start: () => Promise<void>;
  /** Looks at the gear: an erasure that runs, or that ran on after a failure, is waited for again. */
  readonly look: () => void;
}

/**
 * The erasure of everything about the person, kept above the pages so that leaving Settings
 * neither loses the wait nor its end. It asks the agent, then looks at the gear once a second
 * while it says `erasure_in_progress`. Only an erasure the agent started cleanly ends in `done`.
 */
export function useErasing(reload: () => void, clearErased: () => void): Erasing {
  const commands = useCommands();
  const [state, setState] = useState<Erasure>({ kind: 'idle' });
  const client = useQueryClient();
  const [attempt, setAttempt] = useState(0);
  const wait = (refused: string | null) => {
    setAttempt((value) => value + 1);
    setState({ kind: 'waiting', refused });
  };
  const waiting = state.kind === 'waiting';
  const { data } = useQuery({
    queryKey: ['erasure', 'wait', attempt],
    ...erasureStatus,
    enabled: waiting,
    refetchInterval: erasureCheckMs,
    refetchIntervalInBackground: true,
  });
  useEffect(() => {
    if (state.kind !== 'waiting') return;
    const { refused } = state;
    const timer = setTimeout(
      () => setState({ kind: 'failed', reason: t('YourData.TooLong'), refused }),
      erasureWaitMs,
    );
    return () => clearTimeout(timer);
  }, [state]);
  useEffect(() => {
    if (state.kind !== 'waiting' || !data) return;
    const { refused } = state;
    if (!data.ok) setState({ kind: 'failed', reason: data.error, refused });
    else if (!data.erasing) {
      if (refused !== null) {
        setState({ kind: 'failed', reason: refused, refused });
        return;
      }
      // A failed follow-up read must never leave erased content on screen. Reset also
      // cancels pre-erasure reads and refetches only resources still being observed.
      clearErased();
      void client.resetQueries({
        predicate: ({ queryKey: [domain] }) =>
          domain === 'memory' ||
          domain === 'dashboard' ||
          domain === 'phones' ||
          domain === 'chat' ||
          domain === 'suggestions',
      });
      setState({ kind: 'done' });
    }
  }, [data, state, clearErased, client]);
  // What `start` reads when it runs, so that a press that gets past a closed button is refused.
  const latest = useRef(state);
  latest.current = state;

  // An erasure that runs is waited for, whenever the app looks: at launch, and at each visit to
  // Settings, since the host may not have been announced before.
  const look = useCallback(() => {
    void client
      .fetchQuery({ queryKey: ['erasure', 'look'], ...erasureStatus })
      .then((result) => {
        const now = latest.current;
        if (result.ok && result.erasing && (now.kind === 'idle' || now.kind === 'failed'))
          wait(now.kind === 'failed' ? now.refused : null);
      })
      .catch(() => undefined);
  }, [client]);
  useEffect(look, [look]);

  const start = useCallback(async () => {
    if (latest.current.kind === 'asking' || latest.current.kind === 'waiting') {
      return;
    }
    // A press after a failure that left the gear erasing: the agent then says `running`, and
    // that is the same erasure, so its own reason is still the end of it.
    const carried = latest.current.kind === 'failed' ? latest.current.refused : null;
    latest.current = { kind: 'asking' };
    setState(latest.current);
    const result = await commands.eraseEverything();
    // The agent may have wiped the chats and switched collection off before it answered, an error
    // included, so the list and the switches are read again whatever the answer is.
    if (!currentClient(client)) return;
    reload();
    refreshSettings(client);
    void client.invalidateQueries({ queryKey: ['phones'] });
    if (result.ok) {
      wait(result.running ? carried : null);
      return;
    }
    const failed: Erasure = { kind: 'failed', reason: result.error, refused: result.error };
    latest.current = failed;
    setState(failed);
    // An answer that came late or failed may leave the gear erasing: the wait goes on, and the agent's reason stays the end.
    const erasing = await client
      .fetchQuery({ queryKey: ['erasure', 'after'], ...erasureStatus })
      .catch(() => null);
    // The person may have confirmed again meanwhile: a late answer is not about that erasure.
    if (latest.current === failed && erasing?.ok && erasing.erasing) wait(result.error);
  }, [client, commands, reload]);

  return { state, start, look };
}
