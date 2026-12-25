import { reads } from './queries/bridge';
import { useInfiniteQuery } from '@tanstack/react-query';
import { useId, useMemo } from 'react';
import type { Rows, SessionsInput } from '../dashboard-protocol';
import { lostAgent } from './lost-agent';

/** Sessions on a page of the drill-down. */
export const pageSize = 20;

/** What the drill-down asks the agent, but for the page: the same for every page. */
type Without<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;
export type SessionsSource = Without<SessionsInput, 'offset' | 'limit'>;

export interface SessionsList {
  /**
   * The rows loaded so far, the earliest first: sessions, or the blocks of the time on screen,
   * as the agent answered; `null` until the first page is in.
   */
  readonly list: Rows | null;
  /** All the sessions of the group, every page together; `null` until the first page is in. */
  readonly total: number | null;
  readonly loading: boolean;
  readonly error: string | null;
  /** Whether a page is left to load. */
  readonly hasMore: boolean;
  readonly more: () => void;
}

/** The sessions of one group, a page at a time, as the agent counted them. */
export function useSessions(source: SessionsSource): SessionsList {
  // Each dialog owns one immutable source, which can contain private project names.
  const owner = useId();
  const { data, isFetching, error, hasNextPage, fetchNextPage, refetch } = useInfiniteQuery({
    queryKey: ['dashboard', 'sessions', owner],
    gcTime: 0,
    initialPageParam: 0,
    queryFn: async ({ pageParam }) => {
      const result = await reads().getDashboardSessions({
        ...source,
        offset: pageParam,
        limit: pageSize,
      });
      if (!result.ok) throw new Error(result.error);
      return result;
    },
    getNextPageParam: (page) => page.nextOffset,
  });
  const list = useMemo<Rows | null>(() => {
    if (!data) return null;
    const { pages } = data;
    return pages[0]?.kind === 'blocks'
      ? { kind: 'blocks', rows: pages.flatMap((page) => (page.kind === 'blocks' ? page.rows : [])) }
      : {
          kind: 'sessions',
          rows: pages.flatMap((page) => (page.kind === 'sessions' ? page.rows : [])),
        };
  }, [data]);
  return {
    list,
    total: data?.pages.at(-1)?.total ?? null,
    loading: isFetching,
    error: error && !isFetching ? lostAgent(error) : null,
    hasMore: hasNextPage,
    more: () => {
      if (!data) void refetch({ cancelRefetch: false });
      else if (hasNextPage) void fetchNextPage({ cancelRefetch: false });
    },
  };
}
