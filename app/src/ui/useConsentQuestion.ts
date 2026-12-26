import { events } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { settingsOptions, refreshSettings } from './queries/settings';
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
  const client = useQueryClient();
  const [answer, setAnswer] = useState<{
    sources: readonly string[] | null;
    switchOn: boolean;
  } | null>(null);
  const { data, failureCount, isError } = useQuery({
    queryKey: ['consent', agentPid],
    enabled: agentPid !== null && answer === null,
    gcTime: 0,
    retry: retries,
    retryDelay: retryMs,
    queryFn: async () => {
      const settings = await client.fetchQuery(settingsOptions);
      return !settings.answered && settings.notice === null
        ? { sources: settings.sources, switchOn: settings.collection.enabled }
        : { sources: null, switchOn: true };
    },
  });
  if (data && !answer) setAnswer(data);
  const sources = answer?.sources ?? null;
  const switchOn = answer?.switchOn ?? true;
  const looked = answer !== null;
  const pending = !looked && !isError && failureCount === 0;
  useEffect(() => events().onCollectionChanged(() => refreshSettings(client)), [client]);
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
    done: () => setAnswer({ sources: null, switchOn }),
    ask: (asked, on) => setAnswer({ sources: asked, switchOn: on }),
  };
}
