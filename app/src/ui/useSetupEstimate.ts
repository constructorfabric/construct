import { useQuery } from '@tanstack/react-query';
import { isRunning } from '../dashboard-setup-protocol';
import type { SetupEstimate, SetupState } from '../dashboard-setup-protocol';
import { reads } from './queries/bridge';

/** How often the page asks again while the sessions load or are counted. */
const countingMs = 1000;
/**
 * How often it asks again after that: a tool may bring its first session, and who pays may change
 * while the page is open.
 */
const freshMs = 3000;

const askAgainMs = {
  loading: countingMs,
  counting: countingMs,
  empty: freshMs,
  ready: freshMs,
  failed: freshMs,
} as const;

/**
 * What a setup started now would take, asked while none goes, and asked again once one has ended:
 * there is less left to read then. `null` before the first answer.
 */
export function useSetupEstimate(state: SetupState | null): SetupEstimate | null {
  const { data } = useQuery({
    queryKey: ['dashboard', 'setup-estimate', state],
    gcTime: 0,
    queryFn: () => reads().getSetupEstimate(),
    enabled: state !== null && !isRunning(state),
    refetchInterval: (query) =>
      query.state.data === undefined ? false : askAgainMs[query.state.data.state],
    refetchIntervalInBackground: true,
  });
  return data ?? null;
}

/** Whether the person was told what a run takes, or that it cannot be told, and so may start it. */
export function canStart(estimate: SetupEstimate | null): boolean {
  return estimate?.state === 'ready' || estimate?.state === 'failed';
}
