import { useMemoryNodes } from './queries/memory';
import { reads } from './queries/bridge';
import { currentClient } from './queries/client';
import { readSettings } from './queries/settings';
import { useShownError } from './queries/failure';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCommands } from './queries/commands';
import { useCallback, useId, useMemo, useRef, useState } from 'react';
import type { MatchState, NameMatch, NodeResult, ProfileCategory } from '../memory-protocol';
import { lostAgent as message } from './lost-agent';
import { buildBook, matchRequestOf, withOwned } from './memory-model';
import { NOT_CLASSIFIED, readTracked, sameName } from './memory-tracker';
import type { Tracked } from './memory-tracker';

/** How often the open page asks for the profile's version. */
const versionPollMs = 3000;

/**
 * How often the open page asks what the Time tracker counted. Each answer counts the history of
 * the week in the agent, so it is as seldom as the Time tracker's own recount; after a failed read
 * the next look asks again.
 */
const trackerPollMs = 15_000;

/**
 * What the Time tracker counted, without the activities forgotten. With `settle`, a forgotten
 * activity the tracker no longer counts is not held back any more: a later session that brings it
 * back shows again.
 */
function withoutForgotten(
  tracked: Tracked | null,
  forgotten: Set<string>,
  settle = false,
): Tracked | null {
  if (tracked === null || forgotten.size === 0) {
    return tracked;
  }
  const counted = new Set(tracked.activities.map(sameName));
  if (settle) {
    for (const name of [...forgotten]) {
      if (!counted.has(name)) {
        forgotten.delete(name);
      }
    }
  }
  return {
    ...tracked,
    activities: tracked.activities.filter((name) => !forgotten.has(sameName(name))),
    tasks: tracked.tasks.map((task) =>
      forgotten.has(sameName(task.activity)) ? { ...task, activity: NOT_CLASSIFIED } : task,
    ),
  };
}

/** What the page knows of the person's profile. */
export type MemoryState =
  | { readonly kind: 'reading' }
  | { readonly kind: 'failed'; readonly reason: string }
  | {
      readonly kind: 'ready';
      readonly categories: readonly ProfileCategory[];
      /** Whether the agent collects the user's work; `null` when the settings could not say. */
      readonly collecting: boolean | null;
      /**
       * What the Time tracker counted in the current week; `null` while it has no block of tasks
       * or has not answered yet, and the profile then stands as it is.
       */
      readonly tracked: Tracked | null;
      /**
       * The agent's matches of the Time tracker's names to profile entries whose names differ;
       * none while it has not answered.
       */
      readonly matches: readonly NameMatch[];
      /**
       * How the agent's matching stands: `unavailable` while its model failed and it waits to try
       * again, which the page tells.
       */
      readonly matching: MatchState;
    };

/** What the last forget came to; it stays until the next one. */
export type DeleteNotice =
  | { readonly kind: 'deleted'; readonly name: string }
  | {
      readonly kind: 'failed';
      /** The id of the node whose forget failed, so only its page tells of it. */
      readonly id: string;
      readonly name: string;
      readonly reason: string;
    };

export interface Memory {
  readonly state: MemoryState;
  readonly notice: DeleteNotice | null;
  /** Whether a forget is waiting for the gear; one at a time, so the notice is always its own. */
  readonly deleting: boolean;
  /**
   * Forgets a node with what it owns; it leaves the page only once the gear has said it is gone.
   * `name` is what the notice calls it. Answers whether it is gone. An `activity` is taken off the
   * Time tracker too, first: its tasks count as not classified, with their time, and the recount
   * of Memory does not bring it back.
   */
  readonly remove: (factId: string, name: string, activity?: boolean) => Promise<boolean>;
  /**
   * Reads one node. A recent read is reused within the same profile for cards that show the same
   * node again; `fresh` asks the gear again, as a page that opens does.
   */
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
}

interface Matched {
  readonly matches: readonly NameMatch[];
  readonly matching: MatchState;
}

interface ProfileSnapshot {
  version: number | null | undefined;
  categories: readonly ProfileCategory[];
  collecting: boolean | null;
  tracked: Tracked | null;
  trackerReadAt: number;
}

/**
 * The person's profile. While the page is open it asks for the profile's version now and then and
 * reads the profile again when the version is not the one it has, so a new node appears by itself.
 * After a failure the next look reads the profile again.
 *
 * `remove` forgets one node, one at a time, and `notice` tells how the last one ended. A node
 * leaves `state` only once the gear has said it is gone, and a read that began before the forget is
 * dropped, so it cannot bring the node back.
 */
export function useMemory(starting = false): Memory {
  const commands = useCommands();
  const client = useQueryClient();
  const owner = useId();
  const profileKey = useMemo(() => ['memory', owner, 'profile'], [owner]);
  const forgotten = useRef(new Set<string>());
  const [notice, setNotice] = useState<DeleteNotice | null>(null);
  const [deleting, setDeleting] = useState(false);
  const busy = useRef(false);
  const look = useQuery<ProfileSnapshot>({
    queryKey: profileKey,
    enabled: !starting,
    gcTime: 0,
    refetchInterval: versionPollMs,
    refetchOnWindowFocus: true,
    queryFn: async ({ signal }) => {
      const old = client.getQueryData<ProfileSnapshot>(profileKey);
      const versionReply = await reads()
        .getMemoryVersion()
        .catch(() => null);
      signal.throwIfAborted();
      const version = versionReply?.ok ? versionReply.version : undefined;
      const reload = !old || version === undefined || old.version !== version;
      if (!reload && Date.now() - old.trackerReadAt < trackerPollMs) return old;
      const [next, settings, read] = await Promise.all([
        reload
          ? client.fetchQuery({
              queryKey: ['memory', owner, 'categories'],
              queryFn: () => reads().getMemoryProfile(),
              gcTime: 0,
            })
          : null,
        reload ? readSettings(client) : null,
        readTracked(new Date(), client),
      ]);
      signal.throwIfAborted();
      if (next && !next.ok) throw new Error(next.error);
      const tracked =
        read.kind === 'failed'
          ? (old?.tracked ?? null)
          : read.kind === 'tracked'
            ? withoutForgotten(read.tracked, forgotten.current, true)
            : null;
      return {
        categories: next?.categories ?? old?.categories ?? [],
        version,
        collecting: settings
          ? settings.ok
            ? settings.collection.enabled
            : null
          : (old?.collecting ?? null),
        trackerReadAt: read.kind === 'failed' ? 0 : Date.now(),
        tracked,
      };
    },
  });
  const { data: profile } = look;
  const error = useShownError(look);
  const { readNode, invalidateNodes } = useMemoryNodes(owner, profile?.version, starting);
  const request = useMemo(
    () =>
      profile?.tracked ? matchRequestOf(buildBook(profile.categories, profile.tracked)) : null,
    [profile?.categories, profile?.tracked],
  );
  const matchInput = useMemo(() => JSON.stringify(request), [request]);
  const [input, setInput] = useState({ text: matchInput, id: 0 });
  if (input.text !== matchInput) setInput({ text: matchInput, id: input.id + 1 });
  const matchingEnabled = !starting && !!request?.kinds.length;
  // A changed request keeps the matches known until it is answered. They count only where they
  // still fit, and the names they join would otherwise come apart while the agent's model works.
  const known = useRef<Matched | undefined>(undefined);
  const { data: matched } = useQuery<Matched>({
    queryKey: ['memory', owner, 'match', input.id],
    enabled: matchingEnabled,
    gcTime: 0,
    placeholderData: () => known.current,
    queryFn: async ({ queryKey }) => {
      const old = client.getQueryData<Matched>(queryKey) ?? known.current;
      const reply =
        request &&
        (await reads()
          .matchMemoryNames(request)
          .catch(() => null));
      if (!reply?.ok || reply.state === 'unavailable')
        return { matches: old?.matches ?? [], matching: 'unavailable' };
      if (reply.state === 'working')
        return {
          matches: old?.matches ?? [],
          matching: old?.matching === 'unavailable' ? 'unavailable' : 'working',
        };
      return { matches: reply.state === 'done' ? reply.matches : [], matching: reply.state };
    },
    refetchInterval: (query) =>
      ['working', 'unavailable'].includes(query.state.data?.matching ?? '') ? versionPollMs : false,
  });
  const result = matchingEnabled ? matched : undefined;
  known.current = result;
  const ready = profile !== undefined;
  const { categories, collecting, tracked } = profile ?? {};
  // The cards and an open thing read their nodes again when this changes, so it follows what the
  // page shows, not the time of the last look.
  const state = useMemo<MemoryState>(() => {
    // A version that cannot be read reads the profile again, so an error is the profile's own.
    if (error) return { kind: 'failed', reason: message(error) };
    if (!ready) return { kind: 'reading' };
    return {
      kind: 'ready',
      categories: categories ?? [],
      collecting: collecting ?? null,
      tracked: tracked ?? null,
      matches: result?.matches ?? [],
      matching: result?.matching ?? 'done',
    };
  }, [ready, categories, collecting, tracked, error, result]);
  const remove = useCallback(
    async (factId: string, name: string, activity = false): Promise<boolean> => {
      // The state of `deleting` shows after a render; this holds at once, for a second click.
      if (busy.current) {
        return false;
      }
      busy.current = true;
      setDeleting(true);
      try {
        if (activity) {
          let forget;
          try {
            forget = await commands.forgetDashboardActivity(name);
          } catch (error) {
            forget = { ok: false as const, error: message(error) };
          }
          if (!forget.ok) {
            setNotice({ kind: 'failed', id: factId, name, reason: forget.error });
            return false;
          }
          forgotten.current.add(sameName(name));
        }
        let reply;
        try {
          reply = await commands.deleteMemoryFact(factId);
        } catch (error) {
          reply = { ok: false as const, error: message(error) };
        }
        if (!reply.ok) {
          setNotice({ kind: 'failed', id: factId, name, reason: reply.error });
          return false;
        }
        if (!currentClient(client)) return false;
        void client.cancelQueries({ queryKey: profileKey });
        client.removeQueries({ queryKey: ['memory', owner, 'categories'] });
        invalidateNodes();
        setNotice({ kind: 'deleted', name });
        client.setQueryData<ProfileSnapshot>(profileKey, (current) => {
          if (!current) return current;
          const gone = withOwned(current.categories, factId);
          return {
            ...current,
            tracked: withoutForgotten(current.tracked, forgotten.current),
            categories: current.categories.map((category) => ({
              ...category,
              facts: category.facts.filter((fact) => !gone.has(fact.fact_id)),
            })),
          };
        });
        return true;
      } finally {
        busy.current = false;
        setDeleting(false);
      }
    },
    [invalidateNodes, client, profileKey, commands, owner],
  );
  return { state, notice, deleting, remove, readNode };
}
