import {
  Alert,
  Badge,
  Bubble,
  BubbleContent,
  Button,
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Item,
  ItemActions,
  ItemContent,
  ItemGroup,
  ItemMedia,
  ItemTitle,
  Message,
  MessageContent,
  Progress,
  Questionnaire,
  QuestionnaireActions,
  QuestionnaireChoice,
  QuestionnaireChoiceDescription,
  QuestionnaireChoices,
  QuestionnaireDescription,
  QuestionnaireError,
  QuestionnaireItem,
  QuestionnaireSubmit,
  QuestionnaireTitle,
  Spinner,
  Text,
} from '@gears-frontx/ui-kit';
import { useQuery } from '@tanstack/react-query';
import { BookOpen, Clock } from 'lucide-react';
import type { FormEvent, ReactNode } from 'react';
import type { LoadedSettings } from '../agent-settings';
import type { AgentStatus } from '../agent-status';
import { isRunning, setupPercent } from '../dashboard-setup-protocol';
import { nextGrant } from '../screen-grants';
import { t } from '../translation';
import styles from './app.module.css';
import { connectorName } from './connector-name';
import { OutcomeMessage } from './ModelSettingsForm';
import { settingsOptions } from './queries/settings';
import type { OnboardingState } from './useOnboarding';
import { SetupEstimateText, SetupUsedText } from './SetupCost';
import { SetupLeft } from './SetupLeft';
import { useDashboardSetup } from './useDashboardSetup';
import { canStart, useSetupEstimate } from './useSetupEstimate';
import { ScreenGrants } from './ScreenGrants';

/**
 * The name, the reading and the switch in the settings of each source the app knows; another one
 * shows the agent's name.
 */
const knownSources = {
  claude_code: ['CollectionSettingsForm.ClaudeCode', 'Consent.Reads.claude_code', 'claudeCode'],
  codex: ['CollectionSettingsForm.Codex', 'Consent.Reads.codex', 'codex'],
  chatgpt: ['CollectionSettingsForm.ChatGpt', 'Consent.Reads.chatgpt', 'chatgpt'],
  claude_app: ['CollectionSettingsForm.ClaudeApp', 'Consent.Reads.claude_app', 'claudeApp'],
  screen: ['CollectionSettingsForm.Screen', 'Consent.Reads.screen', 'screen'],
} as const;

function isKnown(source: string): source is keyof typeof knownSources {
  return Object.hasOwn(knownSources, source);
}

/** One line of the walk-through, said by Construct. */
function Say({ children }: { readonly children: ReactNode }): ReactNode {
  return (
    <Message align="start" data-role="assistant">
      <MessageContent>
        <Bubble variant="outline" align="start">
          <BubbleContent className={styles.answerText}>{children}</BubbleContent>
        </Bubble>
      </MessageContent>
    </Message>
  );
}

/** What the person answered, on the right, once a question is answered. */
function Answer({
  id,
  children,
}: {
  readonly id: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Message align="end" data-role="user" id={id}>
      <MessageContent>
        <Bubble variant="default" align="end">
          <BubbleContent className={styles.answerText}>{children}</BubbleContent>
        </Bubble>
      </MessageContent>
    </Message>
  );
}

/** The colour and short mark of each tool's tile; another tool gets a grey one with its first letter. */
const tiles: Readonly<Record<string, readonly [string, string]>> = {
  claude_code: ['#d97757', 'CC'],
  codex: ['#1f2937', 'Cx'],
  chatgpt: ['#10a37f', 'GPT'],
  claude_app: ['#d97757', 'C'],
  screen: ['#64748b', 'Aw'],
};

function Tile({ source, label }: { readonly source: string; readonly label: string }): ReactNode {
  const [color, mark] = tiles[source] ?? ['#64748b', label.slice(0, 1).toUpperCase()];
  return (
    <span className={styles.onboardingTile} style={{ background: color }} aria-hidden="true">
      {mark}
    </span>
  );
}

function sourceLabel(source: string): string {
  return isKnown(source) ? t(knownSources[source][0]) : source;
}

const startChoices = ['yes', 'later', 'never'] as const;

/** The greeting and the first question: set Construct up now, later, or never. Nothing is saved yet. */
function Start({ onboarding }: { readonly onboarding: OnboardingState }): ReactNode {
  const submit = (event: FormEvent<HTMLFormElement>): void => {
    event.preventDefault();
    const answer = new FormData(event.currentTarget).get('onboarding-start');
    if (answer === 'yes') {
      onboarding.begin();
    } else if (answer === 'later') {
      onboarding.later();
    } else if (answer === 'never') {
      void onboarding.answer(false);
    }
  };
  return (
    <div id="onboarding-start" data-question className={styles.onboardingStep}>
      <Card size="sm">
        <CardContent>
          <Questionnaire
            items={[
              {
                name: 'onboarding-start',
                choices: startChoices.map((value) => ({ value })),
                required: true,
              },
            ]}
            shortcuts="letters"
            onSubmit={submit}
          >
            <QuestionnaireItem name="onboarding-start" required>
              <QuestionnaireTitle>{t('Onboarding.Start.Question')}</QuestionnaireTitle>
              <QuestionnaireChoices>
                {startChoices.map((value) => (
                  <QuestionnaireChoice key={value} value={value} id={`onboarding-start-${value}`}>
                    {t(`Onboarding.Start.${value}`)}
                  </QuestionnaireChoice>
                ))}
              </QuestionnaireChoices>
              <QuestionnaireError />
            </QuestionnaireItem>
            <QuestionnaireActions>
              <QuestionnaireSubmit id="onboarding-start-continue">
                {t('Onboarding.Continue')}
              </QuestionnaireSubmit>
            </QuestionnaireActions>
          </Questionnaire>
        </CardContent>
      </Card>
      {onboarding.error === null ? null : (
        <OutcomeMessage id="consent-error" outcome={{ kind: 'error', text: onboarding.error }} />
      )}
    </div>
  );
}

/**
 * The question: what may be read. Every source the agent lists, none ticked. Nothing is saved until
 * the answer. Continue is the only button: the permissions of apps and websites are the next step.
 */
function Pick({ onboarding }: { readonly onboarding: OnboardingState }): ReactNode {
  const { sources, chosen, saving, error, starting } = onboarding;
  const submit = (event: FormEvent<HTMLFormElement>): void => {
    event.preventDefault();
    void onboarding.answer(true);
  };
  return (
    <div id="onboarding-pick" data-question className={styles.onboardingStep}>
      <Card size="sm">
        <CardContent>
          <Questionnaire
            items={[
              {
                name: 'onboarding-read',
                choices: sources.map((value) => ({ value })),
                required: true,
              },
            ]}
            shortcuts="letters"
            onSubmit={submit}
          >
            <QuestionnaireItem name="onboarding-read" multiple required>
              <QuestionnaireTitle>{t('Onboarding.Pick.Question')}</QuestionnaireTitle>
              <QuestionnaireDescription>{t('Onboarding.Pick.Hint')}</QuestionnaireDescription>
              <QuestionnaireChoices>
                {sources.map((source) => (
                  <QuestionnaireChoice
                    key={source}
                    value={source}
                    id={`consent-${source.replaceAll('_', '-')}`}
                    checked={chosen[source] ?? false}
                    disabled={saving}
                    onChange={(event) => onboarding.choose(source, event.currentTarget.checked)}
                  >
                    {sourceLabel(source)}
                    {isKnown(source) ? (
                      <QuestionnaireChoiceDescription>
                        {t(knownSources[source][1])}
                      </QuestionnaireChoiceDescription>
                    ) : null}
                  </QuestionnaireChoice>
                ))}
              </QuestionnaireChoices>
              <QuestionnaireError />
            </QuestionnaireItem>
            <QuestionnaireActions>
              <QuestionnaireSubmit id="consent-allow" disabled={saving || starting}>
                {t('Onboarding.Continue')}
              </QuestionnaireSubmit>
            </QuestionnaireActions>
          </Questionnaire>
        </CardContent>
      </Card>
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
    </div>
  );
}

/**
 * The permissions of apps and websites, after the answer and before anything else is shown. They are
 * shown in the order they are given, and only the next one has a button; the step's own button is
 * Continue once System Settings has nothing left to turn on, so there is one thing to press at any
 * moment. Until then the person may go on without them, and is told what the next one leaves out.
 */
function Grants({
  onboarding,
  status,
}: {
  readonly onboarding: OnboardingState;
  readonly status: AgentStatus | null;
}): ReactNode {
  const next = nextGrant(status?.state === 'running' ? status.grants : undefined);
  return (
    <div id="onboarding-grants" data-question className={styles.onboardingStep}>
      <Card size="sm">
        <CardContent>
          <ScreenGrants status={status} oneAtATime />
        </CardContent>
      </Card>
      {next === undefined ? null : (
        <Text id="onboarding-grants-without-text" tone="muted" className={styles.detail}>
          {t(`ScreenGrants.Without.${next.name}`)} {t('Onboarding.Grants.Later')}
        </Text>
      )}
      <div className={styles.onboardingActions}>
        {next === undefined ? (
          <Button
            id="onboarding-grants-continue"
            onClick={() => onboarding.leaveGrants('continue')}
          >
            {t('Onboarding.Grants.continue')}
          </Button>
        ) : (
          <Button
            id="onboarding-grants-without"
            variant="outline"
            onClick={() => onboarding.leaveGrants('without')}
          >
            {t('Onboarding.Grants.without')}
          </Button>
        )}
      </div>
    </div>
  );
}

/** How one tool stands in the agent's own status, as the badge at the end of its row. */
function ToolBadge({
  state,
  failed,
  word,
}: {
  readonly state: 'waiting' | 'connected' | 'failed' | 'other';
  readonly failed?: boolean;
  readonly word: string;
}): ReactNode {
  if (state === 'waiting') {
    return (
      <Badge variant="secondary">
        <Spinner compact role="presentation" aria-label={undefined} /> {word}
      </Badge>
    );
  }
  return (
    <Badge
      variant={state === 'connected' ? 'success' : failed === true ? 'danger' : 'secondary'}
      dot
    >
      {word}
    </Badge>
  );
}

/** Whether the saved settings have the source on. */
function isSwitchedOn(settings: LoadedSettings | undefined, source: string): boolean {
  return (
    settings !== undefined &&
    settings.answered &&
    settings.collection.enabled &&
    isKnown(source) &&
    settings.collection[knownSources[source][2]]
  );
}

/**
 * One tool of the connect step: its tile, its name and how it stands. The status tells how the
 * tool stood when the agent last looked, so right after the answer it still says off: a tool that
 * the settings have `on` is connecting then.
 */
function ToolRow({
  source,
  on,
  status,
  withoutGrants,
}: {
  readonly source: string;
  readonly on: boolean;
  readonly status: AgentStatus | null;
  /** The person chose to go on without the permissions, so they are not shown again here. */
  readonly withoutGrants: boolean;
}): ReactNode {
  const name = source.replaceAll('_', '-');
  const label = isKnown(source) ? sourceLabel(source) : connectorName(name);
  const running = status?.state === 'running' ? status : null;
  let badge: ReactNode;
  let reason: string | undefined;
  if (source === 'screen') {
    const screen = running?.screen;
    if (screen === undefined || (on && screen.state === 'off')) {
      badge = <ToolBadge state="waiting" word={t('Onboarding.Connect.Waiting')} />;
    } else {
      reason = screen.state === 'failed' ? screen.reason : undefined;
      badge = (
        <ToolBadge
          state={screen.state === 'collecting' ? 'connected' : 'other'}
          failed={screen.state === 'failed' || screen.state === 'needs_permission'}
          word={
            screen.state === 'collecting'
              ? t('Onboarding.Connect.Connected')
              : t(`StatusPage.ScreenState.${screen.state}`)
          }
        />
      );
    }
  } else {
    const connector = running?.connectors?.find((one) => one.name === name);
    if (connector?.notInstalled === true) {
      badge = <ToolBadge state="other" word={t('Onboarding.Connect.NotInstalled')} />;
    } else if (connector === undefined || (on && connector.state === 'off')) {
      badge = <ToolBadge state="waiting" word={t('Onboarding.Connect.Waiting')} />;
    } else if (connector.state === 'scanning') {
      badge = <ToolBadge state="waiting" word={t('Onboarding.Connect.Loading')} />;
    } else {
      reason = connector.state === 'failed' ? connector.reason : undefined;
      badge = (
        <ToolBadge
          state={connector.state === 'off' || connector.state === 'failed' ? 'other' : 'connected'}
          failed={connector.state === 'failed'}
          word={
            connector.state === 'off' || connector.state === 'failed'
              ? t(`StatusPage.ConnectorState.${connector.state}`)
              : t('Onboarding.Connect.Connected')
          }
        />
      );
    }
  }
  return (
    <div role="listitem" data-source={name}>
      <Item size="sm" id={`onboarding-tool-${name}`}>
        <ItemMedia>
          <Tile source={source} label={label} />
        </ItemMedia>
        <ItemContent>
          <ItemTitle>{label}</ItemTitle>
        </ItemContent>
        <ItemActions>{badge}</ItemActions>
      </Item>
      {source === 'screen' && running?.screen?.state === 'needs_permission' && !withoutGrants ? (
        <ScreenGrants status={status} />
      ) : null}
      {reason === undefined ? null : (
        <Text tone="muted" className={styles.detail}>
          {reason}
        </Text>
      )}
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
  const { data: settings } = useQuery(settingsOptions);
  const kept = onboarding.sources.filter((source) => onboarding.chosen[source]);
  return (
    <div id="onboarding-connect" className={styles.onboardingStep}>
      <Card size="sm">
        <CardContent>
          <ItemGroup role="list" aria-label={t('Onboarding.Connect.List')}>
            {kept.map((source) => (
              <ToolRow
                key={source}
                source={source}
                on={isSwitchedOn(settings, source)}
                status={status}
                withoutGrants={onboarding.grantsAnswer === 'without'}
              />
            ))}
          </ItemGroup>
        </CardContent>
      </Card>
    </div>
  );
}

/**
 * The first read. It says what it takes and who pays, counted from the sessions of the chosen tools
 * once they are loaded, and starts when the person presses Start. The card then shows how far it is
 * and what it has used, and the end says it is ready and offers the pages it filled.
 */
function Read({
  onOpenMemory,
  onOpenTracker,
}: {
  readonly onOpenMemory: () => void;
  readonly onOpenTracker: () => void;
}): ReactNode {
  const { view, start } = useDashboardSetup();
  const state = view.kind === 'ready' ? view.status.state : null;
  const estimate = useSetupEstimate(state);
  const running = state !== null && isRunning(state);
  const shown = state === 'writing_files' || state === 'reading_and_building' || state === 'done';
  // Nothing is read by a model before the person knows what it takes and starts it.
  const asks = state === 'idle' || state === 'failed' || state === 'cancelled';
  const sessions = view.kind === 'ready' ? view.status.sessions : 0;
  const progress = view.kind === 'ready' ? view.status.progress : undefined;
  const loading = view.kind === 'ready' && view.status.loading === true;
  return (
    <div id="onboarding-read" className={styles.onboardingStep}>
      <Say>{t('Onboarding.Read.Text')}</Say>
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
          {t('DashboardSetup.Failed', { reason: view.status.error ?? '' })}{' '}
          {t('DashboardSetup.FailedHelp')}
        </Alert>
      ) : null}
      {state === 'cancelled' && view.kind === 'ready' && view.refused === null ? (
        <Alert id="onboarding-read-cancelled" role="status">
          {t('DashboardSetup.Cancelled')}
        </Alert>
      ) : null}
      {asks ? (
        <Card size="sm">
          <CardContent>
            <SetupEstimateText id="onboarding-estimate" estimate={estimate} />
          </CardContent>
        </Card>
      ) : null}
      {shown ? (
        <Card size="sm" id="onboarding-read-card">
          <CardHeader>
            <CardTitle>
              {state === 'done' ? t('Onboarding.Read.Checked') : t('Onboarding.Read.Checking')}
            </CardTitle>
            <CardDescription id="onboarding-read-running" role="status">
              {state === 'done'
                ? t('Onboarding.Read.Sessions', { count: sessions })
                : loading
                  ? t('Onboarding.Read.Loading')
                  : t(`Onboarding.Read.Phase.${state}`)}
            </CardDescription>
            <CardAction>
              {state === 'done' ? (
                <Badge variant="success" dot>
                  {t('Onboarding.Read.Done')}
                </Badge>
              ) : (
                <Spinner compact role="presentation" aria-label={undefined} />
              )}
            </CardAction>
          </CardHeader>
          <CardContent>
            <Progress
              value={setupPercent(state, progress)}
              aria-label={t('Onboarding.Read.Progress')}
            />
            {running ? (
              <SetupLeft
                id="onboarding-read-left"
                progress={progress}
                className={styles.setupText}
              />
            ) : null}
            {view.kind === 'ready' ? (
              <SetupUsedText id="onboarding-used" status={view.status} />
            ) : null}
          </CardContent>
        </Card>
      ) : null}
      {state === 'done' ? (
        <>
          <Say>{t('Onboarding.Ready.Text')}</Say>
          <div className={styles.onboardingPages} id="onboarding-ready">
            <Button
              id="onboarding-open-tracker"
              icon={<Clock />}
              variant="outline"
              onClick={onOpenTracker}
            >
              {t('App.Dashboard')}
            </Button>
            <Button
              id="onboarding-open-memory"
              icon={<BookOpen />}
              variant="outline"
              onClick={onOpenMemory}
            >
              {t('App.Memory')}
            </Button>
          </div>
        </>
      ) : (
        <div className={styles.onboardingActions}>
          <Button id="onboarding-skip-read" variant="outline" onClick={onOpenMemory}>
            {t('Onboarding.Read.Skip')}
          </Button>
          {asks && view.kind === 'ready' ? (
            <Button
              id="onboarding-start-read"
              disabled={!canStart(estimate) || view.pending === 'start'}
              aria-describedby="onboarding-estimate"
              onClick={start}
            >
              {state === 'idle' ? t('Onboarding.Read.Start') : t('DashboardSetup.Retry')}
            </Button>
          ) : null}
        </div>
      )}
    </div>
  );
}

const order = { start: 0, later: 1, declined: 1, pick: 2, grants: 3, read: 4 } as const;

/**
 * The first-run walk-through, said in the chat as the design has it: a greeting and the question
 * whether to set Construct up, what it may read, the permissions of apps and websites when they are
 * chosen and not given, the tools it connects, the first read and the pages that fills. Each
 * answered question stays as the person's reply. Only the answer to the second question lets the
 * agent collect anything; the later steps read what it collected.
 */
export function Onboarding({
  onboarding,
  status,
  onOpenMemory,
  onOpenTracker,
  onOpenSettings,
  onClose,
}: {
  readonly onboarding: OnboardingState;
  readonly status: AgentStatus | null;
  readonly onOpenMemory: () => void;
  readonly onOpenTracker: () => void;
  readonly onOpenSettings: () => void;
  /** The walk-through ended without going on: the person declined or chose Later. */
  readonly onClose: () => void;
}): ReactNode {
  const { stage } = onboarding;
  const at = order[stage];
  const kept = onboarding.sources.filter((source) => onboarding.chosen[source]);
  return (
    <div id="onboarding" data-stage={stage} className={styles.onboarding}>
      <Say>{t('Onboarding.Start.Text')}</Say>
      {stage === 'start' ? <Start onboarding={onboarding} /> : null}
      {stage !== 'start' ? (
        <Answer id="onboarding-answer-start">
          {t(
            `Onboarding.Start.${stage === 'later' ? 'later' : stage === 'declined' ? 'never' : 'yes'}`,
          )}
        </Answer>
      ) : null}
      {stage === 'later' ? (
        <div id="onboarding-later" className={styles.onboardingStep}>
          <Say>{t('Onboarding.Later')}</Say>
          <div className={styles.onboardingActions}>
            <Button id="onboarding-close" variant="outline" onClick={onClose}>
              {t('Onboarding.Close')}
            </Button>
          </div>
        </div>
      ) : null}
      {stage === 'declined' ? (
        <div id="onboarding-declined" className={styles.onboardingStep}>
          <Say>{t('Onboarding.Declined')}</Say>
          <div className={styles.onboardingActions}>
            <Button id="onboarding-close" variant="outline" onClick={onClose}>
              {t('Onboarding.Close')}
            </Button>
          </div>
        </div>
      ) : null}
      {at >= order.pick ? (
        <>
          <Say>
            {t('Onboarding.Pick.Text')}
            <ol className={styles.onboardingList}>
              <li>{t('Onboarding.Pick.Time')}</li>
              <li>{t('Onboarding.Pick.Memory')}</li>
            </ol>
          </Say>
          {stage === 'pick' ? (
            <Pick onboarding={onboarding} />
          ) : (
            <Answer id="onboarding-answer-pick">{kept.map(sourceLabel).join(', ')}</Answer>
          )}
        </>
      ) : null}
      {stage === 'grants' || onboarding.grantsAnswer !== null ? (
        <>
          <Say>{t('Onboarding.Grants.Text')}</Say>
          {onboarding.grantsAnswer === null ? (
            <Grants onboarding={onboarding} status={status} />
          ) : (
            <Answer id="onboarding-answer-grants">
              {t(`Onboarding.Grants.${onboarding.grantsAnswer}`)}
            </Answer>
          )}
        </>
      ) : null}
      {at >= order.read ? (
        <>
          <Say>{t('Onboarding.Connect.Text')}</Say>
          <Connect onboarding={onboarding} status={status} />
        </>
      ) : null}
      {stage === 'read' &&
        (status?.state === 'running' && status.model === 'not set' ? (
          <div id="onboarding-model" className={styles.onboardingStep}>
            <Say>{t('Onboarding.Model')}</Say>
            <div className={styles.onboardingActions}>
              <Button id="onboarding-skip-read" variant="outline" onClick={onOpenMemory}>
                {t('Onboarding.Read.Skip')}
              </Button>
              <Button onClick={onOpenSettings}>{t('NoModel.OpenSettings')}</Button>
            </div>
          </div>
        ) : (
          <Read onOpenMemory={onOpenMemory} onOpenTracker={onOpenTracker} />
        ))}
    </div>
  );
}
