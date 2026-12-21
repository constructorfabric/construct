import { useCallback, useEffect, useRef, useState } from 'react';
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
   * Reads one node. A read is kept until the profile changes, for the cards that show the same
   * node again; `fresh` asks the gear again, as a page that opens does.
   */
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
}

/** How many node reads the cards have under way at once. */
const maxCardReads = 4;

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
  const [state, setState] = useState<MemoryState>({ kind: 'reading' });
  const [notice, setNotice] = useState<DeleteNotice | null>(null);
  const [deleting, setDeleting] = useState(false);
  /** Counts the nodes forgotten; a read that began before one must not bring it back. */
  const deleted = useRef(0);
  const busy = useRef(false);
  /** The node reads of this profile; a new profile makes them old. */
  const nodes = useRef(new Map<string, Promise<NodeResult>>());
  /** The card reads that wait for a place, and how many are under way. */
  const waiting = useRef<(() => void)[]>([]);
  const reading = useRef(0);
  const readNode = useCallback((factId: string, fresh = false): Promise<NodeResult> => {
    const known = fresh ? undefined : nodes.current.get(factId);
    if (known !== undefined) {
      return known;
    }
    const call = (): Promise<NodeResult> =>
      window.constructAgent
        .getMemoryNode(factId)
        .catch((error: unknown): NodeResult => ({ ok: false, error: message(error) }));
    // A page that opens reads at once; the cards queue, so a burst of them is not a burst of reads.
    const read = fresh
      ? call()
      : new Promise<NodeResult>((resolve) => {
          const start = (): void => {
            reading.current += 1;
            void call().then((result) => {
              reading.current -= 1;
              waiting.current.shift()?.();
              resolve(result);
            });
          };
          if (reading.current < maxCardReads) {
            start();
          } else {
            waiting.current.push(start);
          }
        });
    nodes.current.set(factId, read);
    // A failed read is not kept: asking again may work.
    void read.then((result) => {
      if (!result.ok && nodes.current.get(factId) === read) {
        nodes.current.delete(factId);
      }
    });
    return read;
  }, []);
  /** The activities forgotten, until a read of the Time tracker no longer counts them. */
  const forgotten = useRef(new Set<string>());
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
            forget = await window.constructAgent.forgetDashboardActivity(name);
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
          reply = await window.constructAgent.deleteMemoryFact(factId);
        } catch (error) {
          reply = { ok: false as const, error: message(error) };
        }
        if (!reply.ok) {
          setNotice({ kind: 'failed', id: factId, name, reason: reply.error });
          return false;
        }
        deleted.current += 1;
        nodes.current.clear();
        // The reads still waiting were asked for the old profile: the cards ask again.
        waiting.current = [];
        setNotice({ kind: 'deleted', name });
        setState((current) => {
          if (current.kind !== 'ready') {
            return current;
          }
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
    [],
  );
  useEffect(() => {
    if (starting) return;
    let cancelled = false;
    let version: number | null = null;
    /** What the Time tracker last counted; a read that fails leaves it as it was. */
    let tracked: Tracked | null = null;
    let trackerFailure = '';
    /** When the Time tracker was last read well; 0 until then, so a failed read is asked again. */
    let trackerReadAt = 0;
    /** The profile last read, for the requests of the matches. */
    let categories: readonly ProfileCategory[] = [];
    /** The agent's matches, the request they answer, and whether to ask again for it. */
    let matches: readonly NameMatch[] = [];
    let matching: MatchState = 'done';
    let matchKey = '';
    let matchAgain = false;
    /**
     * Asks the agent to match the names left, when they or the entries changed, or when it did not
     * answer them yet; answers whether the matches or how matching stands changed. A failure keeps
     * the matches known, which count only where they still fit, and the next look asks again.
     */
    const askMatches = async (): Promise<boolean> => {
      const before = JSON.stringify([matches, matching]);
      const settle = (next: readonly NameMatch[], state: MatchState): boolean => {
        matches = next;
        matching = state;
        return JSON.stringify([matches, matching]) !== before;
      };
      const request = tracked === null ? null : matchRequestOf(buildBook(categories, tracked));
      const key = request === null ? '' : JSON.stringify(request);
      if (request === null || request.kinds.length === 0) {
        matchKey = key;
        matchAgain = false;
        return settle([], 'done');
      }
      if (key === matchKey && !matchAgain) {
        return false;
      }
      let reply;
      try {
        reply = await window.constructAgent.matchMemoryNames(request);
      } catch {
        reply = null;
      }
      if (reply === null || !reply.ok) {
        matchAgain = true;
        return settle(matches, 'unavailable');
      }
      matchKey = key;
      // While the agent asks the model, or after the model failed, the next look asks again.
      matchAgain = reply.state === 'working' || reply.state === 'unavailable';
      switch (reply.state) {
        case 'working':
          return settle(matches, matching === 'unavailable' ? 'unavailable' : 'working');
        case 'unavailable':
          return settle(matches, 'unavailable');
        case 'done':
          return settle(reply.matches, 'done');
        default:
          return settle([], reply.state);
      }
    };
    /** Asks the Time tracker again; answers whether what it counted is not what was known. */
    const readTracker = async (): Promise<boolean> => {
      const read = await readTracked(new Date());
      if (read.kind === 'failed') {
        // The next look asks again; the reason is told once, not at every look.
        if (read.reason !== trackerFailure) {
          trackerFailure = read.reason;
          console.warn(`Memory could not read what the Time tracker counted: ${read.reason}`);
        }
        return false;
      }
      trackerFailure = '';
      trackerReadAt = Date.now();
      const next =
        read.kind === 'tracked' ? withoutForgotten(read.tracked, forgotten.current, true) : null;
      const changed = JSON.stringify(next) !== JSON.stringify(tracked);
      tracked = next;
      return changed;
    };
    /** Shows what the Time tracker counted and the matches as they now are, when they changed. */
    const publish = (changed: boolean): void => {
      if (!changed || cancelled) {
        return;
      }
      const [now, found, standing] = [tracked, matches, matching];
      setState((current) =>
        current.kind === 'ready'
          ? { ...current, tracked: now, matches: found, matching: standing }
          : current,
      );
    };
    let loaded = false;
    let looking = false;
    const fail = (reason: string): void => {
      loaded = false;
      if (!cancelled) {
        setState({ kind: 'failed', reason });
      }
    };
    const load = async (): Promise<void> => {
      const startedAt = deleted.current;
      // The version is read before the profile: a change in between shows at the next look.
      const versionReply = await window.constructAgent.getMemoryVersion();
      const [profile, settings] = await Promise.all([
        window.constructAgent.getMemoryProfile(),
        window.constructAgent.getSettings(),
        readTracker(),
      ]);
      // A read before a forget may still hold the node: the next look reads it again.
      if (cancelled || startedAt !== deleted.current) {
        return;
      }
      if (!profile.ok) {
        fail(profile.error);
        return;
      }
      categories = profile.categories;
      loaded = true;
      // A version that cannot be read is a version no look will match, so the next look reads again.
      version = versionReply.ok ? versionReply.version : -1;
      nodes.current.clear();
      // The reads still waiting were asked for the old profile: the cards ask again.
      waiting.current = [];
      setState({
        kind: 'ready',
        categories: profile.categories,
        collecting: settings.ok ? settings.collection.enabled : null,
        tracked,
        matches,
        matching,
      });
      // The page shows with the matches known so far; the agent's answer follows when it comes.
      const matched = await askMatches();
      if (startedAt === deleted.current) {
        publish(matched);
      }
    };
    const look = async (): Promise<void> => {
      // A slow call is waited for, not stacked on.
      if (looking) {
        return;
      }
      looking = true;
      try {
        if (!loaded) {
          await load();
          return;
        }
        let reply;
        try {
          reply = await window.constructAgent.getMemoryVersion();
        } catch {
          reply = null;
        }
        if (cancelled) {
          return;
        }
        if (reply === null || !reply.ok) {
          // A version that cannot be read is not a profile that cannot: the page stays as it is and
          // the next look reads the profile again, which says so if it cannot be read either.
          loaded = false;
        } else if (reply.version !== version) {
          await load();
        } else if (Date.now() - trackerReadAt >= trackerPollMs) {
          // The days moved on, or a project got its first minutes: the profile is as it was.
          const counted = await readTracker();
          const matched = await askMatches();
          publish(counted || matched);
        } else if (matchAgain) {
          // The agent is asking its model, or waits to try it again: its answer shows at the next
          // look, not at the next read of the Time tracker. The agent keeps its own wait.
          publish(await askMatches());
        }
      } catch (error) {
        fail(message(error));
      } finally {
        looking = false;
      }
    };
    void look();
    const timer = setInterval(() => {
      void look();
    }, versionPollMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [starting]);
  return { state, notice, deleting, remove, readNode };
}
