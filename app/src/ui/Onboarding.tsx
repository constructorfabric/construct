import {
  Alert,
  Bubble,
  BubbleContent,
  Button,
  Message,
  MessageContent,
  Spinner,
  Text,
} from '@gears-frontx/ui-kit';
import { Fragment, useEffect } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import { isRunning } from '../dashboard-setup-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { StatusRow } from './components/StatusRow';
import { SwitchRow } from './components/SwitchRow';
import { connectorName } from './connector-name';
import { connectorTones, screenTones } from './state-tones';
import { OutcomeMessage } from './ModelSettingsForm';
import type { OnboardingState } from './useOnboarding';
import { useDashboardSetup } from './useDashboardSetup';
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

/** One line of the walk-through, said by Construct. */
function Say({ children }: { readonly children: ReactNode }): ReactNode {
  return (
    <Message align="start" data-role="assistant">
      <MessageContent>
        <Bubble variant="ghost" align="start">
          <BubbleContent className={styles.answerText}>{children}</BubbleContent>
        </Bubble>
      </MessageContent>
    </Message>
  );
}

/** The question: every source the agent lists, each on. Nothing is saved until the answer. */
function Pick({
  onboarding,
  status,
}: {
  readonly onboarding: OnboardingState;
  readonly status: AgentStatus | null;
}): ReactNode {
  const { sources, chosen, saving, error, starting } = onboarding;
  return (
    <div id="onboarding-pick" className={styles.onboardingStep}>
      <Say>
        <strong>{t('Onboarding.Pick.Title')}</strong>
        <br />
        {t('Onboarding.Pick.Text')}
      </Say>
      <div className={styles.consentSources}>
        {sources.map((source) => {
          const on = chosen[source] ?? false;
          return (
            <Fragment key={source}>
              <SwitchRow
                id={`consent-${source.replaceAll('_', '-')}`}
                label={isKnown(source) ? t(knownSources[source][0]) : source}
                description={isKnown(source) ? t(knownSources[source][1]) : undefined}
                checked={on}
                disabled={saving}
                onChange={(next) => onboarding.choose(source, next)}
              />
              {source === 'screen' && on && <ScreenGrants status={status} />}
            </Fragment>
          );
        })}
      </div>
      <Text tone="muted" className={styles.detail}>
        {t('Onboarding.Pick.Afterwards')}
      </Text>
      {starting ? (
        <Text id="consent-starting" role="status" tone="muted" className={styles.detail}>
          {t('Consent.Starting')}
        </Text>
      ) : null}
      {error === null ? null : (
        <OutcomeMessage id="consent-error" outcome={{ kind: 'error', text: error }} />
      )}
      <div className={styles.onboardingActions}>
        <Button
          id="consent-not-now"
          variant="outline"
          disabled={saving}
          onClick={() => void onboarding.answer(false)}
        >
          {t('Consent.NotNow')}
        </Button>
        <Button
          id="consent-allow"
          disabled={saving || starting}
          onClick={() => void onboarding.answer(true)}
        >
          {t('Consent.Allow')}
        </Button>
      </div>
    </div>
  );
}

/** The tools the person kept on, with how each stands in the agent's own status. */
function Connect({
  onboarding,
  status,
}: {
  readonly onboarding: OnboardingState;
  readonly status: AgentStatus | null;
}): ReactNode {
  const kept = onboarding.sources.filter((source) => onboarding.chosen[source]);
  const running = status?.state === 'running' ? status : null;
  const connectors = running?.connectors ?? [];
  return (
    <div id="onboarding-connect" className={styles.onboardingStep}>
      <Say>
        <strong>{t('Onboarding.Connect.Title')}</strong>
        <br />
        {t('Onboarding.Connect.Text')}
      </Say>
      <div role="list" aria-label={t('Onboarding.Connect.List')}>
        {kept.map((source) => {
          const name = source.replaceAll('_', '-');
          const label = isKnown(source) ? t(knownSources[source][0]) : connectorName(name);
          // Apps and websites is not a connector: the agent reports it in a row of its own.
          if (source === 'screen') {
            const screen = running?.screen;
            return (
              <div key={source} role="listitem" data-source={name}>
                <StatusRow
                  id="onboarding-screen"
                  state={screen?.state ?? 'connecting'}
                  tone={screen === undefined ? 'neutral' : screenTones[screen.state]}
                  name={label}
                  word={
                    screen === undefined
                      ? t('Onboarding.Connect.Waiting')
                      : t(`StatusPage.Screen.${screen.state}`)
                  }
                />
                {screen?.state === 'needs_permission' ? <ScreenGrants status={status} /> : null}
                {screen?.state === 'failed' && screen.reason !== undefined ? (
                  <Text tone="muted" className={styles.detail}>
                    {screen.reason}
                  </Text>
                ) : null}
              </div>
            );
          }
          const connector = connectors.find((one) => one.name === name);
          return (
            <div key={source} role="listitem" data-source={name}>
              <StatusRow
                id={`onboarding-connector-${name}`}
                state={connector?.state ?? 'connecting'}
                tone={connector === undefined ? 'neutral' : connectorTones[connector.state]}
                name={label}
                word={
                  connector === undefined
                    ? t('Onboarding.Connect.Waiting')
                    : connector.notInstalled
                      ? t('Onboarding.Connect.NotInstalled')
                      : t(`StatusPage.Connector.${connector.state}`)
                }
              />
              {connector?.state === 'failed' && connector.reason !== undefined ? (
                <Text tone="muted" className={styles.detail}>
                  {connector.reason}
                </Text>
              ) : null}
            </div>
          );
        })}
      </div>
      <div className={styles.onboardingActions}>
        <Button id="onboarding-to-read" onClick={onboarding.toRead}>
          {t('Onboarding.Connect.Next')}
        </Button>
      </div>
    </div>
  );
}

/**
 * The first read. It starts when the person presses the button, never before, and ends with the
 * Memory page: the read finishing opens it, and so does Skip.
 */
function Read({ onOpenMemory }: { readonly onOpenMemory: () => void }): ReactNode {
  const { view, start } = useDashboardSetup();
  const state = view.kind === 'ready' ? view.status.state : null;
  useEffect(() => {
    if (state === 'done') {
      onOpenMemory();
    }
  }, [state, onOpenMemory]);
  const running = state !== null && isRunning(state);
  return (
    <div id="onboarding-read" className={styles.onboardingStep}>
      <Say>
        <strong>{t('Onboarding.Read.Title')}</strong>
        <br />
        {t('Onboarding.Read.Text')}
      </Say>
      {view.kind === 'unavailable' ? (
        <Alert id="onboarding-read-unavailable" variant="destructive" role="alert">
          {t('DashboardSetup.Unavailable', { reason: view.reason })}
        </Alert>
      ) : null}
      {view.kind === 'ready' && view.refused !== null ? (
        <Alert id="onboarding-read-refused" variant="destructive" role="alert">
          {t('DashboardSetup.Refused', { reason: view.refused })}
        </Alert>
      ) : null}
      {state === 'failed' && view.kind === 'ready' ? (
        <Alert id="onboarding-read-failed" variant="destructive" role="alert">
          {t('DashboardSetup.Failed', { reason: view.status.error ?? '' })}
        </Alert>
      ) : null}
      {running ? (
        <Text id="onboarding-read-running" role="status" tone="muted" className={styles.detail}>
          <Spinner compact role="presentation" aria-label={undefined} />{' '}
          {t('Onboarding.Read.Running')}
        </Text>
      ) : null}
      <div className={styles.onboardingActions}>
        <Button id="onboarding-skip-read" variant="outline" onClick={onOpenMemory}>
          {t('Onboarding.Read.Skip')}
        </Button>
        <Button
          id="onboarding-start-read"
          disabled={view.kind !== 'ready' || running || view.pending === 'start'}
          onClick={start}
        >
          {state === 'failed' || state === 'cancelled'
            ? t('DashboardSetup.Retry')
            : t('Onboarding.Read.Start')}
        </Button>
      </div>
    </div>
  );
}

/**
 * The first-run walk-through, said in the chat: pick the tools, see them connected, make the first
 * read, then Memory opens. Only the answer to the first step lets the agent collect anything; the
 * later steps read what it collected.
 */
export function Onboarding({
  onboarding,
  status,
  onOpenMemory,
  onClose,
}: {
  readonly onboarding: OnboardingState;
  readonly status: AgentStatus | null;
  readonly onOpenMemory: () => void;
  /** The walk-through ended without going on: the person declined. */
  readonly onClose: () => void;
}): ReactNode {
  return (
    <div id="onboarding" data-stage={onboarding.stage} className={styles.onboarding}>
      {onboarding.stage === 'pick' ? <Pick onboarding={onboarding} status={status} /> : null}
      {onboarding.stage === 'connect' ? <Connect onboarding={onboarding} status={status} /> : null}
      {onboarding.stage === 'read' ? <Read onOpenMemory={onOpenMemory} /> : null}
      {onboarding.stage === 'declined' ? (
        <div id="onboarding-declined" className={styles.onboardingStep}>
          <Say>{t('Onboarding.Declined')}</Say>
          <div className={styles.onboardingActions}>
            <Button id="onboarding-close" variant="outline" onClick={onClose}>
              {t('Onboarding.Close')}
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
