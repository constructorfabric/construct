import { addDays, startOfDay } from 'date-fns';
import { useCallback, useEffect, useState } from 'react';
import { isRunning, setupDays } from '../dashboard-setup-protocol';
import type { SetupStatus } from '../dashboard-setup-protocol';
import { dayBounds } from './dashboard-period';

/** How often the page asks how far a run is. */
const pollMs = 1000;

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
  const [view, setView] = useState<SetupView>({ kind: 'loading' });
  const running = view.kind === 'ready' && isRunning(view.status.state);

  const apply = useCallback((status: SetupStatus): void => {
    setView((current) =>
      current.kind === 'ready'
        ? {
            ...current,
            status,
            pending: null,
            refused: isRunning(status.state) ? null : current.refused,
          }
        : {
            kind: 'ready',
            status,
            sessionsInPeriod: null,
            refused: null,
            unreachable: null,
            pending: null,
          },
    );
  }, []);

  const ready = view.kind === 'ready';

  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.getDashboardSetup().then((result) => {
      if (cancelled) {
        return;
      }
      if (!result.ok) {
        setView({ kind: 'unavailable', reason: result.error });
        return;
      }
      apply(result.status);
    });
    return () => {
      cancelled = true;
    };
  }, [apply]);

  // The sessions of the period change while no run goes, for example once collection is turned on.
  useEffect(() => {
    if (!ready || running) {
      return undefined;
    }
    let cancelled = false;
    const count = (): void => {
      void window.constructAgent
        .getDashboardNumbers({ days: periodDays(new Date()), sessions: 'all' })
        .then((numbers) => {
          if (!cancelled && numbers.ok) {
            setView((current) =>
              current.kind === 'ready' && current.sessionsInPeriod !== numbers.sessionCount
                ? { ...current, sessionsInPeriod: numbers.sessionCount }
                : current,
            );
          }
        });
    };
    count();
    const timer = setInterval(count, idlePollMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [ready, running]);

  useEffect(() => {
    if (!ready) {
      return undefined;
    }
    let cancelled = false;
    const timer = setInterval(
      () => {
        void window.constructAgent.getDashboardSetup().then((result) => {
          if (cancelled) {
            return;
          }
          setView((current) => {
            if (current.kind !== 'ready') {
              return current;
            }
            // The run goes on in the agent: the page keeps showing it and says it cannot be asked.
            if (!result.ok) {
              return running ? { ...current, unreachable: result.error } : current;
            }
            const goes = isRunning(result.status.state);
            return {
              ...current,
              status: result.status,
              unreachable: null,
              // A run that started, here or in the chat, answers the refusal before it.
              refused: goes ? null : current.refused,
              // A cancel is over once the run is.
              pending: goes ? current.pending : null,
            };
          });
        });
      },
      running ? pollMs : idlePollMs,
    );
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [ready, running]);

  const start = useCallback((): void => {
    setView((current) =>
      current.kind === 'ready' ? { ...current, pending: 'start', refused: null } : current,
    );
    void window.constructAgent.startDashboardSetup().then((result) => {
      if (result.ok) {
        apply(result.status);
      } else {
        setView((current) =>
          current.kind === 'ready' ? { ...current, pending: null, refused: result.error } : current,
        );
      }
    });
  }, [apply]);

  const cancel = useCallback((): void => {
    setView((current) => (current.kind === 'ready' ? { ...current, pending: 'cancel' } : current));
    void window.constructAgent.cancelDashboardSetup().then((result) => {
      setView((current) => {
        if (current.kind !== 'ready') {
          return current;
        }
        // The run ends a moment after the press: the Cancel button waits until the agent says so. A
        // run that ended before the press has nothing to cancel, and the next answer says how it ended.
        return result.ok
          ? {
              ...current,
              status: result.status,
              unreachable: null,
              pending: isRunning(result.status.state) ? 'cancel' : null,
            }
          : { ...current, pending: null, unreachable: result.error };
      });
    });
  }, []);

  return { view, start, cancel };
}
