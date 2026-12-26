import { useQuery } from '@tanstack/react-query';
import type { FirstReadCost } from '../first-read-cost-protocol';
import { reads } from './queries/bridge';

/** How often the card asks what the first read has used. */
const pollMs = 2000;

/** The cost of the first read as the agent counts it; `null` until it answers, and when it cannot. */
export function useFirstReadCost(): FirstReadCost | null {
  const { data } = useQuery({
    queryKey: ['first-read', 'cost'],
    gcTime: 0,
    queryFn: async () => {
      const result = await reads().getFirstReadCost();
      if (!result.ok) throw new Error(result.error);
      return result.cost;
    },
    refetchInterval: pollMs,
    refetchIntervalInBackground: true,
  });
  return data ?? null;
}
