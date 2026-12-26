import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useRef } from 'react';
import type { NodeResult } from '../../memory-protocol';
import { lostAgent } from '../lost-agent';
import { reads } from './bridge';
import { currentClient } from './client';

const maxCardReads = 4;
const changed = { ok: false, error: 'profile changed' } as const;

/** Card reads share four slots. Opening the detail supersedes a queued card and reads immediately.
 * A sent IPC still occupies its slot until main finishes, even after Query cancels its result. */
export function useMemoryNodes(
  owner: string,
  version: number | null | undefined,
  starting: boolean,
) {
  const client = useQueryClient();
  const nodeKey = useMemo(() => ['memory', owner, 'nodes'], [owner]);
  const waiting = useRef(new Set<() => void>());
  const reading = useRef(0);
  const invalidateNodes = useCallback(() => {
    // Removing a query aborts its signal and settles any queued caller.
    client.removeQueries({ queryKey: nodeKey });
  }, [client, nodeKey]);
  useEffect(() => invalidateNodes, [invalidateNodes, version, starting]);

  const readNode = useCallback(
    (factId: string, fresh = false): Promise<NodeResult> => {
      if (!currentClient(client)) return Promise.resolve(changed);
      const queryKey = [...nodeKey, factId];
      if (fresh) client.removeQueries({ queryKey, exact: true });
      return client
        .fetchQuery<NodeResult>({
          queryKey,
          gcTime: 15_000,
          staleTime: (query) => (query.state.data?.ok ? 15_000 : 0),
          queryFn: async ({ signal }) => {
            if (fresh) return reads().getMemoryNode(factId);
            const queue = waiting.current;
            while (reading.current >= maxCardReads) {
              await new Promise<void>((resolve) => {
                const wake = () => {
                  queue.delete(wake);
                  signal.removeEventListener('abort', wake);
                  resolve();
                };
                queue.add(wake);
                signal.addEventListener('abort', wake, { once: true });
              });
              signal.throwIfAborted();
            }
            reading.current++;
            try {
              return await reads().getMemoryNode(factId);
            } finally {
              reading.current--;
              queue.values().next().value?.();
            }
          },
        })
        .catch((error: unknown) => ({ ok: false as const, error: lostAgent(error) }));
    },
    [client, nodeKey],
  );
  return { readNode, invalidateNodes };
}
