import { useEffect, useRef, useState } from 'react';
import { mergeProgress } from '../suggestions-protocol';
import type { RunProgress } from '../suggestions-protocol';

/** How often the page asks what the runs on it have done, while it is open and they go on. */
export const progressPollMs = 2000;

/** What an agent that does not have the command answers with. */
const unknownCommand = 'unknown command';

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
): RunProgressFeed {
  const [steps, setSteps] = useState<Readonly<Record<string, RunProgress>>>({});
  const [supported, setSupported] = useState(true);
  // What the asks that start now say they have: each is made after the latest entry known.
  const have = useRef<Readonly<Record<string, RunProgress>>>({});
  useEffect(() => {
    have.current = steps;
  }, [steps]);

  const read = async (id: string, alive: () => boolean): Promise<void> => {
    const result = await window.constructAgent
      .getSuggestionProgress(id, have.current[id]?.last ?? 0)
      .catch(() => ({ ok: false as const, error: 'the app could not ask the agent' }));
    if (!alive()) {
      return;
    }
    if (!result.ok) {
      if (result.error === unknownCommand) {
        setSupported(false);
      }
      return;
    }
    setSteps((current) => {
      const known = current[id];
      // Nothing came and nothing changed: the page is not drawn again.
      if (
        known !== undefined &&
        known.session === result.session &&
        known.last === result.last &&
        known.running === result.running &&
        result.entries.length === 0
      ) {
        return current;
      }
      return { ...current, [id]: mergeProgress(known ?? null, result) };
    });
  };

  const key = going.join(',');
  useEffect(() => {
    if (!supported || key === '') {
      return;
    }
    const ids = key.split(',');
    let current = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async (): Promise<void> => {
      await Promise.all(ids.map((id) => read(id, () => current)));
      if (current) {
        timer = setTimeout(() => void tick(), progressPollMs);
      }
    };
    void tick();
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [key, supported]);

  const openedId = opened?.id ?? null;
  const openedRunning = opened?.running ?? false;
  useEffect(() => {
    if (!supported || openedId === null || openedRunning) {
      return;
    }
    let current = true;
    void read(openedId, () => current);
    return () => {
      current = false;
    };
  }, [openedId, openedRunning, supported]);

  return { steps, supported };
}
