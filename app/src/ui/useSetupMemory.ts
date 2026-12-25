import { useQuery } from '@tanstack/react-query';
import type { SetupStatus } from '../dashboard-setup-protocol';
import { reads } from './queries/bridge';

/** How often an open Memory page asks whether a setup has left it whole. */
const pollMs = 5000;

/**
 * What a dashboard setup did to Memory (see `SetupStatus.memory`); `undefined` while Memory is whole.
 * An agent that does not answer says nothing new: what is shown stays.
 */
export function useSetupMemory(starting: boolean): SetupStatus['memory'] {
  const { data } = useQuery({
    queryKey: ['memory', 'setup'],
    enabled: !starting,
    gcTime: 0,
    refetchInterval: pollMs,
    refetchOnWindowFocus: true,
    queryFn: async () => {
      const result = await reads().getDashboardSetup();
      if (!result.ok) throw new Error(result.error);
      // A query must not answer `undefined`.
      return result.status.memory ?? null;
    },
  });
  return data ?? undefined;
}
