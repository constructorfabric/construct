import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Text,
} from '@gears-frontx/ui-kit';
import { Fragment, useState } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import { t } from '../translation';
import styles from './app.module.css';
import { SwitchRow } from './components/SwitchRow';
import { OutcomeMessage } from './ModelSettingsForm';
import { ScreenGrants } from './ScreenGrants';

/** The name and the reading of each source the app knows; another one shows the agent's name. */
const knownSources = {
  claude_code: ['CollectionSettingsForm.ClaudeCode', 'Consent.Reads.claude_code'],
  codex: ['CollectionSettingsForm.Codex', 'Consent.Reads.codex'],
  chatgpt: ['CollectionSettingsForm.ChatGpt', 'Consent.Reads.chatgpt'],
  claude_app: ['CollectionSettingsForm.ClaudeApp', 'Consent.Reads.claude_app'],
  screen: ['CollectionSettingsForm.Screen', 'Consent.Reads.screen'],
} as const;

function isKnown(source: string): source is keyof typeof knownSources {
  return Object.hasOwn(knownSources, source);
}

/**
 * The first-start question: every source the agent lists, each switched on. Nothing is saved
 * until the person answers. Allow saves the sources they kept on; Not now, Escape or the close
 * button save that nothing is collected. Either answer is final here: Settings changes it later.
 * A decline closes the dialog even when the agent could not save it: until it is saved the agent
 * collects nothing, and the question comes back at the next start.
 */
export function ConsentDialog({
  sources,
  switchOn,
  status,
  onAnswered,
}: {
  readonly sources: readonly string[];
  /** Whether the agent's saved collection switch is on; on a new install it is. */
  readonly switchOn: boolean;
  readonly status: AgentStatus | null;
  /**
   * Called when the dialog closes: after the agent saved the answer, or after a decline it could
   * not save. `collecting` is true only for a saved Allow with at least one source on.
   */
  readonly onAnswered: (collecting: boolean) => void;
}): ReactNode {
  const [chosen, setChosen] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(sources.map((source) => [source, true])),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // An Allow that turns the saved switch from off to on needs the agent's Construct host, and the
  // agent refuses it until the host is up: then, while it says the host is starting, Allow waits.
  // With the switch on, as on a new install, the agent saves the answer at once, host or not.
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
    setSaving(false);
    if (result.ok || !allow) {
      onAnswered(result.ok && allow && Object.values(chosen).some(Boolean));
    } else {
      setError(result.error);
    }
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) {
          void answer(false);
        }
      }}
    >
      <DialogContent id="consent-dialog" size="lg" closeLabel={t('Consent.NotNow')}>
        <DialogHeader>
          <DialogTitle>{t('Consent.Title')}</DialogTitle>
          <DialogDescription>{t('Consent.Description')}</DialogDescription>
        </DialogHeader>
        <div className={styles.consentSources}>
          {sources.map((source) => {
            const id = `consent-${source.replaceAll('_', '-')}`;
            const on = chosen[source] ?? false;
            return (
              <Fragment key={source}>
                <SwitchRow
                  id={id}
                  label={isKnown(source) ? t(knownSources[source][0]) : source}
                  description={isKnown(source) ? t(knownSources[source][1]) : undefined}
                  checked={on}
                  disabled={saving}
                  onChange={(next) => setChosen((current) => ({ ...current, [source]: next }))}
                />
                {source === 'screen' && on && <ScreenGrants status={status} />}
              </Fragment>
            );
          })}
        </div>
        <Text tone="muted" className={styles.detail}>
          {t('Consent.Afterwards')}
        </Text>
        {starting ? (
          <Text id="consent-starting" role="status" tone="muted" className={styles.detail}>
            {t('Consent.Starting')}
          </Text>
        ) : null}
        {error === null ? null : (
          <OutcomeMessage id="consent-error" outcome={{ kind: 'error', text: error }} />
        )}
        <DialogFooter>
          <Button
            id="consent-not-now"
            variant="outline"
            disabled={saving}
            onClick={() => void answer(false)}
          >
            {t('Consent.NotNow')}
          </Button>
          <Button
            id="consent-allow"
            disabled={saving || starting}
            onClick={() => void answer(true)}
          >
            {t('Consent.Allow')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
