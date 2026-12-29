import { reads } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { useCommands } from './queries/commands';
import { addDays, startOfDay } from 'date-fns';
import { useCallback, useRef, useState } from 'react';
import { isRunning, setupDays } from '../dashboard-setup-protocol';
import type { SetupStatus } from '../dashboard-setup-protocol';
import { dayBounds } from './dashboard-period';

/** How often the page asks how far a run is. */
const pollMs = 1000;
const setupKey = ['dashboard', 'setup'];

/** How often the page asks again while no run goes: a run started in the chat shows here too. */
const idlePollMs = 3000;

/** What the Settings page knows of the dashboard setup. */
export type SetupView =
  | { readonly kind: 'loading' }
  | { readonly kind: 'unavailable'; readonly reason: string }
  | {
      readonly kind: 'ready';
      readonly status: SetupStatus;
      /** How many sessions the period holds, when the agent could count them. */
      readonly sessionsInPeriod: number | null;
      /** Why the agent did not start the run the person asked for. */
      readonly refused: string | null;
      /** Why the agent could not be asked how the run goes; a run that goes is still shown. */
      readonly unreachable: string | null;
      /** A press is on its way to the agent. */
      readonly pending: 'start' | 'cancel' | null;
    };

export interface DashboardSetup {
  readonly view: SetupView;
  readonly start: () => void;
  readonly cancel: () => void;
}

/** Whether two reads of the status hold the same run outcome: the status has no run id of its own. */
function sameOutcome(a: SetupStatus, b: SetupStatus): boolean {
  return (
    a.state === b.state &&
    a.sessions === b.sessions &&
    a.textBytes === b.textBytes &&
    a.sent === b.sent &&
    a.received === b.received &&
    a.error === b.error &&
    a.report === b.report
  );
}

/** The days of the period the setup reads, ending today. */
function periodDays(today: Date): ReturnType<typeof dayBounds>[] {
  return Array.from({ length: setupDays }, (_, index) =>
    dayBounds(addDays(startOfDay(today), index - setupDays + 1)),
  );
}

/**
 * The setup of the dashboard: the state of the run as the agent keeps it, asked again each second
 * while a run goes and every few seconds otherwise, so a run started elsewhere, in the chat or in
 * another window, shows here. Before a run the page also counts the sessions of the period.
 */
export function useDashboardSetup(): DashboardSetup {
  const commands = useCommands();
  const client = useQueryClient();
  const [pending, setPending] = useState<'start' | 'cancel' | null>(null);
  const busy = useRef(false);
  /** The refusal, with the status the page had when it was refused. */
  const [refusal, setRefusal] = useState<{ reason: string; seen?: SetupStatus } | null>(null);

  type SetupSnapshot = { status: SetupStatus; unreachable: string | null };
  const { data, error } = useQuery<SetupSnapshot>({
    queryKey: setupKey,
    gcTime: 0,
    queryFn: async () => {
      const result = await reads().getDashboardSetup();
      if (!result.ok) throw new Error(result.error);
      return { status: result.status, unreachable: null };
    },
    refetchInterval: (q) => {
      if (!q.state.data) return false;
      return isRunning(q.state.data.status.state) ? pollMs : idlePollMs;
    },
    refetchIntervalInBackground: true,
  });
  const status = data?.status;
  const running = !!status && isRunning(status.state);
  // A run that started, here or in the chat, answers the refusal before it, and so does one that ended
  // between two reads.
  if (
    refusal !== null &&
    status &&
    (running || (refusal.seen !== undefined && !sameOutcome(refusal.seen, status)))
  )
    setRefusal(null);
  const { data: sessionCount } = useQuery({
    queryKey: ['dashboard', 'setup-count'],
    gcTime: 0,
    queryFn: async () => {
      // The days are taken at each count, so a page left open past midnight moves on with them.
      const result = await reads().getDashboardNumbers({
        days: periodDays(new Date()),
        sessions: 'all',
      });
      // A count that fails keeps the last one on the page.
      if (!result.ok) throw new Error(result.error);
      return result.sessionCount;
    },
    enabled: !!status,
    // The sessions of the period change while no run goes, for example once collection is turned on.
    refetchInterval: running ? false : idlePollMs,
    refetchIntervalInBackground: true,
  });
  if (pending === 'cancel' && !busy.current && status && !isRunning(status.state)) setPending(null);
  const act = useCallback(
    async (kind: 'start' | 'cancel') => {
      if (busy.current) return;
      busy.current = true;
      setPending(kind);
      setRefusal(null);
      const result = await (kind === 'start'
        ? commands.startDashboardSetup()
        : commands.cancelDashboardSetup());
      busy.current = false;
      if (!currentClient(client)) return;
      if (result.ok) {
        void client.cancelQueries({ queryKey: setupKey });
        client.setQueryData<SetupSnapshot>(setupKey, { status: result.status, unreachable: null });
        if (kind === 'cancel' && isRunning(result.status.state)) return;
      } else if (kind === 'start')
        setRefusal({
          reason: result.error,
          seen: client.getQueryData<SetupSnapshot>(setupKey)?.status,
        });
      else
        client.setQueryData<SetupSnapshot>(setupKey, (current) =>
          current ? { ...current, unreachable: result.error } : current,
        );
      setPending(null);
    },
    [client, commands],
  );
  const start = useCallback(() => void act('start'), [act]);
  const cancel = useCallback(() => void act('cancel'), [act]);
  const view: SetupView = status
    ? {
        kind: 'ready',
        status,
        sessionsInPeriod: sessionCount ?? null,
        refused: refusal?.reason ?? null,
        // Only a run that goes says it cannot be asked: between runs a missed poll is silent.
        unreachable: (running ? error?.message : undefined) ?? data?.unreachable ?? null,
        pending,
      }
    : error
      ? { kind: 'unavailable', reason: error.message }
      : { kind: 'loading' };
  return { view, start, cancel };
}
