import {
  Badge,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Heading,
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemMedia,
  ItemSeparator,
  ItemTitle,
  Separator,
  Skeleton,
  Text,
  VisuallyHidden,
} from '@gears-frontx/ui-kit';
import { format } from 'date-fns';
import {
  Activity,
  Bot,
  Code,
  Cpu,
  Database,
  Gauge,
  Monitor,
  Plug,
  Power,
  Sparkles,
} from 'lucide-react';
import type { ComponentType, ReactElement, ReactNode } from 'react';
import type { AgentStatus, Connector, Part, ScreenCollection, SpendCap } from '../agent-status';
import { t } from '../translation';
import styles from './app.module.css';
import { useDelayedLoader } from './components/useDelayedLoader';
import { allWorking } from './collection-problems';
import { connectorName } from './connector-name';
import { connectorTones, screenTones, tones } from './state-tones';

type Variant = 'success' | 'warning' | 'danger' | 'secondary';

/** Green for a good state, red for a broken one, grey for what is off or not known. */
const toneVariants = { success: 'success', neutral: 'secondary', danger: 'danger' } as const;

const agentVariants = {
  running: toneVariants[tones.running],
  stopped: toneVariants[tones.stopped],
  unknown: toneVariants[tones.unknown],
} as const;

const loginVariants = {
  registered: 'success',
  not_registered: 'secondary',
  unknown: 'secondary',
  not_supported: 'secondary',
} as const;

/** A part that is still starting is amber, as the design draws it. */
const partVariants = {
  ready: 'success',
  starting: 'warning',
  failed: 'danger',
  unknown: 'secondary',
} as const;

const connectorVariants = {
  collecting: toneVariants[connectorTones.collecting],
  scanning: toneVariants[connectorTones.scanning],
  off: toneVariants[connectorTones.off],
  failed: toneVariants[connectorTones.failed],
} as const;

/** The icon of a tool's row, by the group the settings page puts the tool in. */
const connectorIcons: Readonly<Record<string, ComponentType>> = {
  'claude-code': Code,
  codex: Code,
  chatgpt: Sparkles,
  'claude-app': Sparkles,
};

/** A state in a badge: a good or broken one has the drawn dot, what is off or not known has none. */
function StateBadge({
  id,
  state,
  variant,
  children,
}: {
  readonly id: string;
  readonly state: string;
  readonly variant: Variant;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Badge id={id} variant={variant} dot={variant !== 'secondary'} data-state={state}>
      {children}
    </Badge>
  );
}

/** A row of a card's list: an icon chip, a title and its lines, and the state at the end. */
function Row({
  id,
  icon: Icon,
  title,
  badge,
  children,
}: {
  readonly id: string;
  readonly icon: ComponentType;
  readonly title: string;
  readonly badge: ReactNode;
  readonly children?: ReactNode;
}): ReactNode {
  return (
    <Item id={id} size="sm">
      <ItemMedia variant="chip">
        <Icon />
      </ItemMedia>
      <ItemContent>
        <ItemTitle>{title}</ItemTitle>
        {children}
      </ItemContent>
      <ItemActions>{badge}</ItemActions>
    </Item>
  );
}

/** A line under a row's title; a long one wraps instead of being cut after two lines. */
function Line({ id, children }: { readonly id?: string; readonly children: ReactNode }): ReactNode {
  return (
    <ItemDescription id={id} lineClamp="none">
      {children}
    </ItemDescription>
  );
}

/** The rows of a card, one under another with a line between, as wide as the card. */
function Rows({ rows }: { readonly rows: readonly ReactElement[] }): ReactNode {
  return (
    <ItemGroup className={styles.rows}>
      {rows.flatMap((row, index) =>
        index === 0
          ? [row]
          : [<ItemSeparator key={`line-${String(row.key)}`} className={styles.rowsLine} />, row],
      )}
    </ItemGroup>
  );
}

/** The title of a card: a quiet icon, then the words. */
function CardHeading({
  icon: Icon,
  children,
}: {
  readonly icon: ComponentType;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <CardHeader>
      <CardTitle render={<h2 />} className={styles.cardHeading}>
        <span className={styles.cardHeadingIcon} aria-hidden="true">
          <Icon />
        </span>
        {children}
      </CardTitle>
    </CardHeader>
  );
}

/** One part the agent runs: its name, what it does, its state and, when it is not ready, why. */
function PartRow({
  id,
  icon,
  title,
  description,
  part,
}: {
  readonly id: string;
  readonly icon: ComponentType;
  readonly title: string;
  readonly description: string;
  /** `undefined` when the agent is not running, so nothing is known of the part. */
  readonly part: Part | undefined;
}): ReactElement {
  const state = part?.state ?? 'unknown';
  return (
    <Row
      id={`component-${id}`}
      icon={icon}
      title={title}
      badge={
        <StateBadge id={`${id}-state`} state={state} variant={partVariants[state]}>
          {t(`StatusPage.Part.${state}`)}
        </StateBadge>
      }
    >
      <Line>{description}</Line>
      {part !== undefined && part.state !== 'ready' && part.reason !== undefined && (
        <Line id={`${id}-reason`}>{part.reason}</Line>
      )}
    </Row>
  );
}

/** An amount of the spend cap, in dollars. */
function dollars(amount: number): string {
  return `$${amount.toFixed(2)}`;
}

/**
 * The cap on the background work's spending, shown while one is set: what the last hour cost, and
 * once it is reached, that the work waits and when it goes on.
 */
function SpendCapRow({ cap }: { readonly cap: SpendCap }): ReactElement {
  const reached = cap.state === 'reached';
  return (
    <Row
      id="spend-cap"
      icon={Gauge}
      title={t('StatusPage.SpendCap.Title')}
      badge={
        <StateBadge
          id="spend-cap-state"
          state={cap.state}
          variant={reached ? 'warning' : 'success'}
        >
          {t(`StatusPage.SpendCapState.${cap.state}`)}
        </StateBadge>
      }
    >
      <Line id="spend-cap-spent">
        {t('StatusPage.SpendCap.Spent', {
          spent: dollars(cap.spentUsd),
          cap: dollars(cap.capUsdPerHour),
        })}
      </Line>
      {reached && (
        <Line id="spend-cap-frees">
          {cap.freesAt === undefined
            ? t('StatusPage.SpendCap.Waits')
            : t('StatusPage.SpendCap.Frees', { when: format(cap.freesAt, 'HH:mm') })}
        </Line>
      )}
    </Row>
  );
}

/** How long ago something was stored, in words: just now, minutes, or the date. */
function whenText(at: number, now: number): string {
  const minutes = Math.floor((now - at) / 60_000);
  return minutes < 1
    ? t('StatusPage.Connector.JustNow')
    : minutes < 60
      ? t('StatusPage.Connector.MinutesAgo', { minutes })
      : format(at, 'd MMM yyyy, HH:mm');
}

/** When the last turn was stored, in words; an older agent that sends no time has none to show. */
function lastTurnText(lastTurnAt: number | undefined, now: number): string {
  return lastTurnAt === undefined
    ? t('StatusPage.Connector.NoTurn')
    : t('StatusPage.Connector.LastTurn', { when: whenText(lastTurnAt, now) });
}

/** Why the apps and websites collection is not collecting: the grants it lacks, or the agent's reason. */
function screenDetail(screen: ScreenCollection): string | undefined {
  if (screen.state === 'needs_permission' && screen.missing.length > 0) {
    return t('StatusPage.Screen.Missing', {
      names: screen.missing.map((name) => t(`ScreenGrants.Name.${name}`)).join(', '),
    });
  }
  return screen.reason;
}

/** The apps and websites collection: its state in words, why when it is not collecting, samples and last sample. */
function ScreenRow({
  screen,
  now,
}: {
  readonly screen: ScreenCollection;
  readonly now: number;
}): ReactElement {
  const detail = screenDetail(screen);
  return (
    <Row
      id="screen"
      icon={Monitor}
      title={t('StatusPage.Screen.Title')}
      badge={
        <StateBadge
          id="screen-state"
          state={screen.state}
          variant={toneVariants[screenTones[screen.state]]}
        >
          {t(`StatusPage.ScreenState.${screen.state}`)}
        </StateBadge>
      }
    >
      {detail !== undefined && <Line id="screen-reason">{detail}</Line>}
      <Line id="screen-samples">
        {t('StatusPage.Screen.Samples', { count: screen.samplesToday })}
      </Line>
      <Line id="screen-last-sample">
        {screen.lastSampleAt === undefined
          ? t('StatusPage.Screen.NoSample')
          : t('StatusPage.Screen.LastSample', { when: whenText(screen.lastSampleAt, now) })}
      </Line>
    </Row>
  );
}

/** One tool the agent collects from: its state in words, why when it failed, its count and last turn. */
function ConnectorRow({
  connector,
  now,
}: {
  readonly connector: Connector;
  readonly now: number;
}): ReactElement {
  const id = `connector-${connector.name}`;
  return (
    <Row
      id={id}
      icon={connectorIcons[connector.name] ?? Plug}
      title={connectorName(connector.name)}
      badge={
        <StateBadge
          id={`${id}-state`}
          state={connector.state}
          variant={connectorVariants[connector.state]}
        >
          {t(`StatusPage.ConnectorState.${connector.state}`)}
        </StateBadge>
      }
    >
      {connector.reason !== undefined && <Line id={`${id}-reason`}>{connector.reason}</Line>}
      <Line id={`${id}-turns`}>{t('StatusPage.Connector.Turns', { count: connector.turns })}</Line>
      <Line id={`${id}-last-turn`}>{lastTurnText(connector.lastTurnAt, now)}</Line>
    </Row>
  );
}

/** One fact of the agent, a term over its value; a value the agent does not give is a dash. */
function Fact({
  id,
  term,
  value,
}: {
  readonly id: string;
  readonly term: string;
  readonly value: string | undefined;
}): ReactNode {
  return (
    <div className={styles.fact}>
      <dt>
        <Text typography="meta" tone="muted" render={<span />}>
          {term}
        </Text>
      </dt>
      <dd>
        <Text id={id} typography="label" className={styles.factValue} render={<span />}>
          {value ?? t('StatusPage.Fact.None')}
        </Text>
      </dd>
    </div>
  );
}

export function StatusPage({ status: answer }: { readonly status: AgentStatus | null }): ReactNode {
  // The page waits for the first answer: nothing for a quarter of a second, then two skeleton
  // lines for at least half a second, then the status. Any answer but `running`, and a `running` one
  // with a part that failed, is a failure and shows at once.
  const skeletonShown = useDelayedLoader(answer === null);
  const failedPart =
    answer?.state === 'running' &&
    (answer.database?.state === 'failed' || answer.construct?.state === 'failed');
  const status = skeletonShown && answer?.state === 'running' && !failedPart ? null : answer;
  const working = status !== null && allWorking(status);
  const now = Date.now();
  const running = status?.state === 'running' ? status : null;
  const connectors = running?.connectors ?? [];
  const hasCollection = running !== null && (connectors.length > 0 || running.screen !== undefined);
  // What answers the chat: Claude Code, under its plan, when the chat runs on it, otherwise the
  // agent's own model; an older agent sends none. A stopped agent shows a dash, as the design does.
  const model = running?.chat?.harness === 'claude-code' ? running.chat.label : running?.model;
  const showModel = running === null || model !== undefined;
  return (
    <>
      <div className={styles.pageHead}>
        <Heading typography="display" render={<h1 />}>
          {t('StatusPage.Title')}
        </Heading>
        {status !== null && (
          <Badge id="status-summary" variant={working ? 'success' : 'warning'} dot>
            {working ? t('StatusPage.AllWorking') : t('StatusPage.NeedsAttention')}
          </Badge>
        )}
      </div>
      <div className={styles.statusStack}>
        <Card>
          <CardContent className={styles.agentBody}>
            <Item className={styles.agentRow}>
              <ItemMedia variant="chip">
                <Bot />
              </ItemMedia>
              <ItemContent>
                <ItemTitle>
                  <h2 className={styles.agentTitle}>{t('StatusPage.Agent')}</h2>
                </ItemTitle>
              </ItemContent>
              {status !== null && (
                <ItemActions>
                  <StateBadge
                    id="agent-status"
                    state={status.state}
                    variant={agentVariants[status.state]}
                  >
                    {t(`StatusPage.Agent.${status.state}`)}
                  </StateBadge>
                </ItemActions>
              )}
            </Item>
            <Separator className={styles.agentLine} />
            {status === null ? (
              // The card keeps the space of the skeleton while the skeleton waits to show.
              <div className={styles.skeletonSpace}>
                {skeletonShown && (
                  <div id="status-checking" className={styles.skeleton}>
                    <VisuallyHidden>{t('StatusPage.Checking')}</VisuallyHidden>
                    <Skeleton className={styles.line} />
                    <Skeleton className={styles.line} />
                  </div>
                )}
              </div>
            ) : (
              <>
                <dl className={styles.facts}>
                  {showModel && (
                    <Fact id="agent-model" term={t('StatusPage.Fact.Model')} value={model} />
                  )}
                  <Fact
                    id="agent-version"
                    term={t('StatusPage.Fact.Version')}
                    value={running?.version}
                  />
                  <Fact
                    id="agent-pid"
                    term={t('StatusPage.Fact.ProcessId')}
                    value={running === null ? undefined : String(running.pid)}
                  />
                </dl>
                {status.state !== 'running' && (
                  <Text id="agent-detail" tone="muted" className={styles.detail}>
                    {status.state === 'unknown'
                      ? t('StatusPage.Agent.UnknownDetail')
                      : status.reason}
                  </Text>
                )}
              </>
            )}
          </CardContent>
        </Card>
        {status !== null && (
          <Card className={styles.rowsCard}>
            <CardHeading icon={Cpu}>{t('StatusPage.Components')}</CardHeading>
            <CardContent>
              <Rows
                rows={[
                  ...(running === null || running.database !== undefined
                    ? [
                        <PartRow
                          key="database"
                          id="database"
                          icon={Database}
                          title={t('StatusPage.Database')}
                          description={t('StatusPage.Database.Description')}
                          part={running?.database}
                        />,
                      ]
                    : []),
                  ...(running === null || running.construct !== undefined
                    ? [
                        <PartRow
                          key="construct"
                          id="construct"
                          icon={Cpu}
                          title={t('StatusPage.Construct')}
                          description={t('StatusPage.Construct.Description')}
                          part={running?.construct}
                        />,
                      ]
                    : []),
                  ...(running?.spendCap === undefined || running.spendCap.state === 'off'
                    ? []
                    : [<SpendCapRow key="spend-cap" cap={running.spendCap} />]),
                  <Row
                    key="start-at-login"
                    id="component-start-at-login"
                    icon={Power}
                    title={t('StatusPage.StartAtLogin')}
                    badge={
                      <StateBadge
                        id="start-at-login"
                        state={status.startAtLogin}
                        variant={loginVariants[status.startAtLogin]}
                      >
                        {t(`StatusPage.StartAtLogin.${status.startAtLogin}`)}
                      </StateBadge>
                    }
                  >
                    <Line>{t('StatusPage.StartAtLogin.Description')}</Line>
                  </Row>,
                ]}
              />
            </CardContent>
          </Card>
        )}
        {running !== null && hasCollection && (
          <Card className={styles.rowsCard}>
            <CardHeading icon={Activity}>{t('StatusPage.Connectors')}</CardHeading>
            <CardContent>
              <Rows
                rows={[
                  ...connectors.map((connector) => (
                    <ConnectorRow key={connector.name} connector={connector} now={now} />
                  )),
                  ...(running.screen === undefined
                    ? []
                    : [<ScreenRow key="screen" screen={running.screen} now={now} />]),
                ]}
              />
            </CardContent>
          </Card>
        )}
      </div>
    </>
  );
}
