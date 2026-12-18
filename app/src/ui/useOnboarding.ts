import { ActiveVault } from './VaultSettings';
import { vaultSources } from '../vault-protocol';
import { t } from '../translation';
import { useContext, useState } from 'react';
import type { AgentStatus } from '../agent-status';

/**
 * Where the first-run walk-through stands. `start`: the greeting and the question whether to set
 * Construct up now; nothing is collected. `later`: the answer was Later, nothing is saved and the
 * question comes back at the next start. `pick`: the question of what may be read, and nothing
 * is collected until it is answered. `read`: the answer was Allow; the tools it names are shown
 * with how they stand and the first read of the recent sessions starts by itself. `declined`: the
 * answer was no, and the walk-through ends there.
 */
export type OnboardingStage = 'start' | 'later' | 'pick' | 'read' | 'declined';

export interface OnboardingState {
  readonly stage: OnboardingStage;
  readonly sources: readonly string[];
  /** The sources switched on in the question; none is saved until the answer. */
  readonly chosen: Readonly<Record<string, boolean>>;
  readonly blocked: (source: string) => boolean;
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
  const asked = sources ?? [];
  const vault = useContext(ActiveVault);
  const blocked = (source: string): boolean => {
    if (!vault) return false;
    const key = vaultSources.find((one) => one === source.replaceAll('_', '-'));
    if (!key) return true;
    const owner = vault.owners?.[key] ?? vault.routes[key];
    return owner !== undefined && owner !== vault.space;
  };
  const [stage, setStage] = useState<OnboardingStage>('start');
  // Every source starts off, as in the design; only the ones the person ticked are kept here.
  const [switched, setSwitched] = useState<Record<string, boolean>>({});
  const chosen = Object.fromEntries(
    asked.map((source) => [source, !blocked(source) && switched[source] === true]),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // An Allow that turns the saved switch from off to on needs the agent's Construct host, and the
  // agent refuses it until the host is up. With the switch on, as on a new install, it saves at once.
  const starting =
    !switchOn && status?.state === 'running' && status.construct?.state === 'starting';

  const answer = async (allow: boolean): Promise<void> => {
    if (saving) {
      return;
    }
    setSaving(true);
    const result = await window.constructAgent.answerCollection({
      allow,
      chosen: allow ? chosen : {},
    });
    // A failed consent write must never bind a source permanently. Unassigned sources
    // stay blocked at the agent until the second write succeeds.
    if (result.ok && vault && allow) {
      const routes = { ...vault.routes };
      for (const key of vaultSources) {
        if (chosen[key.replaceAll('-', '_')]) routes[key] = vault.space;
      }
      const saved = await window.constructAgent
        .memoryVault({ action: 'routes', routes })
        .catch(() => null);
      if (
        !saved ||
        saved.space !== vault.space ||
        saved.error ||
        vaultSources.some((key) => routes[key] !== saved.routes[key])
      ) {
        setSaving(false);
        setError(t('Vault.SaveFailed'));
        return;
      }
    }
    setSaving(false);
    if (result.ok) {
      const collecting = allow && Object.values(chosen).some(Boolean);
      setError(null);
      setStage(collecting ? 'read' : 'declined');
    } else {
      setError(result.error);
    }
  };

  return {
    stage,
    sources: asked,
    chosen,
    blocked,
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
  };
}
