import { useQueryClient } from '@tanstack/react-query';
import { refreshSettings } from './queries/settings';
import { useCommands } from './queries/commands';
import { useState } from 'react';
import type { AgentStatus } from '../agent-status';
import { grantsToGive } from '../screen-grants';

/**
 * Where the first-run walk-through stands. `start`: the greeting and the question whether to set
 * Construct up now; nothing is collected. `later`: the answer was Later, nothing is saved and the
 * question comes back at the next start. `pick`: the question of what may be read, and nothing
 * is collected until it is answered. `grants`: the answer was Allow with apps and websites, and a
 * permission of the system is not given; the permissions are shown one at a time, and nothing else
 * is shown until the person leaves the step. `read`: the answer was Allow; the tools it names are
 * shown with how they stand and the first read of the recent sessions waits for Start. `declined`:
 * the answer was no, and the walk-through ends there.
 */
export type OnboardingStage = 'start' | 'later' | 'pick' | 'grants' | 'read' | 'declined';

/** How the person left the permissions step: with nothing left to give, or without the permissions. */
export type GrantsAnswer = 'continue' | 'without';

export interface OnboardingState {
  readonly stage: OnboardingStage;
  readonly sources: readonly string[];
  /** The sources switched on in the question; none is saved until the answer. */
  readonly chosen: Readonly<Record<string, boolean>>;
  readonly choose: (source: string, on: boolean) => void;
  readonly saving: boolean;
  readonly error: string | null;
  /** The agent's saved collection switch is off and its Construct host is still starting. */
  readonly starting: boolean;
  /** Saves the answer: Allow with the sources kept on, or no collection at all. */
  readonly answer: (allow: boolean) => Promise<void>;
  /** Yes to the first question: on to the question of what may be read. */
  readonly begin: () => void;
  /** Later to the first question: nothing is saved. */
  readonly later: () => void;
  /** The answer to the permissions step: null before it, and when the step was not needed. */
  readonly grantsAnswer: GrantsAnswer | null;
  /** Leaves the permissions step: on to the tools and the first read. */
  readonly leaveGrants: (answer: GrantsAnswer) => void;
}

/**
 * The state of the first-run walk-through. It lives above the chat page, so the person can look at
 * another page and come back to the same step. `sources` is what the agent asks about, or null
 * while it asks nothing. Either answer moves the walk-through on only after the agent saved it;
 * when the agent refuses, the question stays open with the error, so the text never promises
 * what was not saved.
 */
export function useOnboarding(
  sources: readonly string[] | null,
  switchOn: boolean,
  status: AgentStatus | null,
): OnboardingState {
  const client = useQueryClient();
  const commands = useCommands();
  const asked = sources ?? [];
  const [stage, setStage] = useState<OnboardingStage>('start');
  // Every source starts off, as in the design; only the ones the person ticked are kept here.
  const [switched, setSwitched] = useState<Record<string, boolean>>({});
  const chosen = Object.fromEntries(asked.map((source) => [source, switched[source] ?? false]));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [grantsAnswer, setGrantsAnswer] = useState<GrantsAnswer | null>(null);
  // An Allow that turns the saved switch from off to on needs the agent's Construct host, and the
  // agent refuses it until the host is up. With the switch on, as on a new install, it saves at once.
  const starting =
    !switchOn && status?.state === 'running' && status.construct?.state === 'starting';

  const answer = async (allow: boolean): Promise<void> => {
    if (saving) {
      return;
    }
    setSaving(true);
    const result = await commands.answerCollection({
      allow,
      chosen: allow ? chosen : {},
    });
    setSaving(false);
    if (result.ok) {
      refreshSettings(client, result);
      const collecting = allow && Object.values(chosen).some(Boolean);
      // Apps and websites reads nothing until the system's permissions are given, so they come first.
      const grants = status?.state === 'running' ? status.grants : undefined;
      const asksGrants = chosen.screen === true && grantsToGive(grants);
      setError(null);
      setStage(!collecting ? 'declined' : asksGrants ? 'grants' : 'read');
    } else {
      setError(result.error);
    }
  };

  return {
    stage,
    sources: asked,
    chosen,
    choose: (source, on) => setSwitched((current) => ({ ...current, [source]: on })),
    saving,
    error,
    starting,
    answer,
    begin: () => {
      setError(null);
      setStage('pick');
    },
    later: () => {
      setError(null);
      setStage('later');
    },
    grantsAnswer,
    leaveGrants: (given) => {
      setGrantsAnswer(given);
      setStage('read');
    },
  };
}
