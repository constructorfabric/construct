import { useEffect, useState } from 'react';

/** A failed read is tried again this often, this many times, while the same agent runs. */
const retryMs = 3_000;
const retries = 10;

/**
 * Whether to ask the first-start question, and about which sources. `agentPid` is the running
 * agent's process id, or null while none runs. Its settings are read once; when the person has
 * not answered yet, `sources` lists what to ask about. A read that fails is tried again every
 * few seconds, a bounded number of times, and once more from the start when another agent
 * process runs (an upgrade restarts it), so a slow or replaced agent still gets its question.
 * An agent that started with collection off for a reason of its own (an unreadable settings
 * file) is not on its first start: Settings shows that reason, and its master switch answers
 * it. `switchOn` is the saved collection switch as that read found it. `done` puts the question
 * away once it is answered; `ask` puts it up again, as Settings does before it is answered.
 *
 * The page's `data-consent-question` says where this stands: `pending` until the settings are
 * read, `asking` while the question is up, `none` once there is nothing to ask.
 */
export function useConsentQuestion(agentPid: number | null): {
  readonly pending: boolean;
  readonly sources: readonly string[] | null;
  readonly switchOn: boolean;
  readonly done: () => void;
  readonly ask: (sources: readonly string[], switchOn: boolean) => void;
} {
  const [sources, setSources] = useState<readonly string[] | null>(null);
  const [switchOn, setSwitchOn] = useState(true);
  const [pending, setPending] = useState(true);
  const [looked, setLooked] = useState(false);
  // The failed reads of this agent process: a new process starts again at 0.
  const [failed, setFailed] = useState<{ readonly pid: number | null; readonly count: number }>({
    pid: null,
    count: 0,
  });
  const attempt = failed.pid === agentPid ? failed.count : 0;
  useEffect(() => {
    if (agentPid === null || looked || attempt > retries) {
      return undefined;
    }
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    void window.constructAgent
      .getSettings()
      .catch(() => null)
      .then((result) => {
        if (!live) {
          return;
        }
        setPending(false);
        if (result?.ok) {
          setLooked(true);
          if (!result.answered && result.notice === null) {
            setSwitchOn(result.collection.enabled);
            setSources(result.sources);
          }
          return;
        }
        timer = setTimeout(() => setFailed({ pid: agentPid, count: attempt + 1 }), retryMs);
      });
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [agentPid, looked, attempt]);
  useEffect(() => {
    document.documentElement.dataset.consentQuestion = !looked
      ? 'pending'
      : sources === null
        ? 'none'
        : 'asking';
  }, [looked, sources]);
  return {
    pending,
    sources,
    switchOn,
    done: () => setSources(null),
    ask: (asked, on) => {
      setLooked(true);
      setSwitchOn(on);
      setSources(asked);
    },
  };
}
