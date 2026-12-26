import { reads } from './queries/bridge';
import { useQuery } from '@tanstack/react-query';
import { useCallback } from 'react';
import type { AgentStatus } from '../agent-status';

const refreshMs = 3000;

/** The agent's latest status, null until the first answer, and a way to ask again now. */
export function useAgentStatus(): { status: AgentStatus | null; refresh: () => void } {
  const { data, refetch } = useQuery({
    queryKey: ['agent', 'status'],
    queryFn: (): Promise<AgentStatus> =>
      reads()
        .getStatus()
        .catch(() => ({
          state: 'unknown',
          reason: 'unreachable',
          startAtLogin: 'unknown',
        })),
    refetchInterval: refreshMs,
    // Status belongs to the workspace and detects an agent restart even while hidden.
    refetchIntervalInBackground: true,
    staleTime: refreshMs,
    refetchOnWindowFocus: true,
  });
  const refresh = useCallback(() => {
    void refetch({ cancelRefetch: false });
  }, [refetch]);
  return { status: data ?? null, refresh };
}
