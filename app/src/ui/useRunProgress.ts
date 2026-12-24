import { reads } from './queries/bridge';
import { queryOptions, useQueries, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import type { AgentReach } from './queries/suggestions';
import { mergeProgress } from '../suggestions-protocol';
import type { RunProgress } from '../suggestions-protocol';

/** How often the page asks what the runs on it have done, while it is open and they go on. */
export const progressPollMs = 2000;

/** What an agent that does not have the command answers with. */
const unknownCommand = 'unknown command';

function progressOptions(agent: AgentReach, id: string) {
  const queryKey = ['suggestions', agent, 'progress', id] as const;
  return queryOptions<RunProgress | null>({
    queryKey,
    gcTime: 15_000,
    refetchInterval: (query) => (query.state.data === null ? false : progressPollMs),
    queryFn: async ({ client }): Promise<RunProgress | null> => {
      const have = client.getQueryData<RunProgress | null>(queryKey);
      if (have === null) return null;
      const next = await reads().getSuggestionProgress(id, have?.last ?? 0);
      if (!next.ok) {
        if (next.error === unknownCommand) return null;
        throw new Error(next.error);
      }
      return mergeProgress(have ?? null, next);
    },
  });
}

/** What the page knows of the steps of the runs. */
export interface RunProgressFeed {
  /** The steps of each run asked about, by the suggestion's id. */
  readonly steps: Readonly<Record<string, RunProgress>>;
  /** False once the agent has said it cannot tell the steps (an older one): the page shows none. */
  readonly supported: boolean;
}

/**
 * Keeps the steps of runs. `going` are the suggestions whose run is going and is on the page (the
 * runs of the bar over the list, or the opened one): each is asked about at once and then about
 * every two seconds, only the entries after the last it has, until it leaves the list or the page
 * closes.
 * `opened` is the suggestion whose page is open: it is asked about once when its run is not going
 * (a finished run's steps, and what a run did between the last ask and its end).
 */
export function useRunProgress(
  going: readonly string[],
  opened: { readonly id: string; readonly running: boolean } | null,
  agent: AgentReach,
): RunProgressFeed {
  const client = useQueryClient();
  const finished = opened && !opened.running ? opened.id : null;
  const ids = finished === null ? going : [...going, finished];
  const queries = useQueries({
    queries: ids.map((id) => ({
      ...progressOptions(agent, id),
      enabled: typeof agent === 'number' && id !== finished,
    })),
  });
  // The same query may already be observed when a running detail finishes.
  // Make one last read with its current cursor, then leave only a passive observer.
  useEffect(() => {
    if (finished === null || typeof agent !== 'number') return;
    let active = true;
    const options = progressOptions(agent, finished);
    void client.cancelQueries({ queryKey: options.queryKey, exact: true }).then(() => {
      if (active && client.getQueryState(options.queryKey)) void client.prefetchQuery(options);
    });
    return () => {
      active = false;
    };
  }, [client, agent, finished]);
  const steps: Record<string, RunProgress> = {};
  for (const [index, id] of ids.entries()) {
    const progress = queries[index]?.data;
    if (progress === null) return { steps: {}, supported: false };
    if (progress) steps[id] = progress;
  }
  return { steps, supported: true };
}
