import { useCommands } from './queries/commands';
import { Badge, Button, Text } from '@gears-frontx/ui-kit';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import { agentInSettings, hasPane, nextGrant } from '../screen-grants';
import type { Grant, GrantState } from '../screen-grants';
import { t } from '../translation';
import styles from './app.module.css';

/** Not asked yet is no refusal: nobody said no, so it is no alarm. */
const badgeVariants = {
  granted: 'success',
  denied: 'danger',
  not_asked: 'secondary',
  browser_not_running: 'secondary',
} as const satisfies Record<GrantState, string>;

/** A browser's own line is no alarm: the row's state says whether the browsers can be read at all. */
const browserBadgeVariants = {
  granted: 'success',
  denied: 'secondary',
  not_asked: 'secondary',
  browser_not_running: 'secondary',
} as const satisfies Record<GrantState, string>;

function BrowserStates({ grant }: { readonly grant: Grant }): ReactNode {
  if (grant.browsers === undefined) {
    return null;
  }
  return (
    <ul className={styles.grantBrowsers} id={`screen-grant-${grant.name}-browsers`}>
      {grant.browsers.map((browser) => (
        <li key={browser.name} className={styles.grantBrowser} data-state={browser.state}>
          <Text typography="meta" className={styles.detail}>
            {browser.name}
          </Text>
          <Badge size="xs" variant={browserBadgeVariants[browser.state]} data-state={browser.state}>
            {t(`ScreenGrants.State.${browser.state}`)}
          </Badge>
        </li>
      ))}
    </ul>
  );
}

/**
 * What the person does about a grant that is not given, or null when the state says it all. The
 * browsers are asked for by macOS itself, and only once the agent reads one, which it does not
 * before it may read the window in front.
 */
function howToGive(grant: Grant): string | null {
  if (grant.state !== 'denied' && grant.state !== 'not_asked') {
    return null;
  }
  if (grant.name !== 'automation') {
    return t('ScreenGrants.Give.TurnOn', { program: agentInSettings });
  }
  return grant.state === 'denied'
    ? t('ScreenGrants.Give.Browser', { program: agentInSettings })
    : t('ScreenGrants.Give.Asked');
}

/** The button of a row: none, its own quiet one, or the one thing to do next in the walk-through. */
type RowAction = 'none' | 'quiet' | 'next';

function GrantRow({
  grant,
  action,
  onFailed,
}: {
  readonly grant: Grant;
  readonly action: RowAction;
  readonly onFailed: (failed: boolean) => void;
}): ReactNode {
  const commands = useCommands();
  const name = t(`ScreenGrants.Name.${grant.name}`);
  const how = howToGive(grant);
  return (
    <li
      className={styles.grant}
      id={`screen-grant-${grant.name}`}
      data-state={grant.state}
      aria-current={action === 'next' ? 'step' : undefined}
    >
      <div className={styles.grantText}>
        <Text className={styles.grantName}>{name}</Text>
        <Text tone="muted" className={styles.detail}>
          {t(`ScreenGrants.Reads.${grant.name}`)}
        </Text>
        {how === null ? null : (
          <Text id={`screen-grant-${grant.name}-how`} className={styles.detail}>
            {how}
          </Text>
        )}
      </div>
      {/* The word says the state; the badge colour only backs it up. */}
      <Badge
        id={`screen-grant-${grant.name}-state`}
        variant={badgeVariants[grant.state]}
        data-state={grant.state}
      >
        {t(`ScreenGrants.State.${grant.state}`)}
      </Badge>
      {action === 'none' ? null : (
        <Button
          id={`screen-grant-${grant.name}-open`}
          variant={action === 'next' ? 'default' : 'outline'}
          size="sm"
          aria-label={t('ScreenGrants.OpenFor', { name })}
          onClick={() => {
            commands.openPane(grant.name).then(
              (opened) => {
                onFailed(!opened);
              },
              () => {
                onFailed(true);
              },
            );
          }}
        >
          {t('ScreenGrants.Open')}
        </Button>
      )}
      <BrowserStates grant={grant} />
    </li>
  );
}

/**
 * The permissions the apps and websites collection needs, each with its state. The state is read
 * from the status the app already polls, so it changes by itself when the person gives or takes a
 * grant in System Settings. An empty list reads as not known: the agent sends none when it could
 * not look. A row has no button while its pane in System Settings has nothing to turn on.
 *
 * `oneAtATime` is the walk-through: the rows are numbered in the order they are given, and only the
 * next one to give has a button.
 */
export function ScreenGrants({
  status,
  oneAtATime = false,
}: {
  readonly status: AgentStatus | null;
  readonly oneAtATime?: boolean;
}): ReactNode {
  const [openFailed, setOpenFailed] = useState(false);
  const grants = status?.state === 'running' ? status.grants : undefined;
  const next = nextGrant(grants);
  const List = oneAtATime ? 'ol' : 'ul';
  const action = (grant: Grant): RowAction => {
    if (oneAtATime) {
      return grant === next ? 'next' : 'none';
    }
    return hasPane(grant) ? 'quiet' : 'none';
  };

  return (
    <div className={styles.grantList}>
      {grants === undefined || grants.length === 0 ? (
        status === null ? null : (
          <Text id="screen-grants-unknown" tone="muted" className={styles.detail}>
            {t('ScreenGrants.Unknown')}
          </Text>
        )
      ) : (
        <List
          className={oneAtATime ? `${styles.grants} ${styles.grantSteps}` : styles.grants}
          aria-label={t('ScreenGrants.Title')}
          id="screen-grants"
        >
          {grants.map((grant) => (
            <GrantRow
              key={grant.name}
              grant={grant}
              action={action(grant)}
              onFailed={setOpenFailed}
            />
          ))}
        </List>
      )}
      {openFailed && (
        <Text id="screen-grants-open-failed" role="status" tone="muted" className={styles.detail}>
          {t('ScreenGrants.OpenFailed')}
        </Text>
      )}
    </div>
  );
}
