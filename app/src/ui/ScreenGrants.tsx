import { useCommands } from './queries/commands';
import { Badge, Button, Text } from '@gears-frontx/ui-kit';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { AgentStatus } from '../agent-status';
import type { Grant, GrantState } from '../screen-grants';
import { t } from '../translation';
import styles from './app.module.css';

const badgeVariants = {
  granted: 'success',
  denied: 'danger',
  not_asked: 'danger',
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

function GrantRow({
  grant,
  onFailed,
}: {
  readonly grant: Grant;
  readonly onFailed: (failed: boolean) => void;
}): ReactNode {
  const commands = useCommands();
  const name = t(`ScreenGrants.Name.${grant.name}`);
  return (
    <li className={styles.grant} id={`screen-grant-${grant.name}`} data-state={grant.state}>
      <div className={styles.grantText}>
        <Text className={styles.grantName}>{name}</Text>
        <Text tone="muted" className={styles.detail}>
          {t(`ScreenGrants.Reads.${grant.name}`)}
        </Text>
      </div>
      {/* The word says the state; the badge colour only backs it up. */}
      <Badge
        id={`screen-grant-${grant.name}-state`}
        variant={badgeVariants[grant.state]}
        data-state={grant.state}
      >
        {t(`ScreenGrants.State.${grant.state}`)}
      </Badge>
      <Button
        id={`screen-grant-${grant.name}-open`}
        variant="outline"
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
      <BrowserStates grant={grant} />
    </li>
  );
}

/**
 * The permissions the apps and websites collection needs, each with its state. The state is read
 * from the status the app already polls, so it changes by itself when the person gives or takes a
 * grant in System Settings. An empty list reads as not known: the agent sends none when it could
 * not look.
 */
export function ScreenGrants({ status }: { readonly status: AgentStatus | null }): ReactNode {
  const [openFailed, setOpenFailed] = useState(false);
  const grants = status?.state === 'running' ? status.grants : undefined;

  return (
    <div className={styles.grantList}>
      {grants === undefined || grants.length === 0 ? (
        status === null ? null : (
          <Text id="screen-grants-unknown" tone="muted" className={styles.detail}>
            {t('ScreenGrants.Unknown')}
          </Text>
        )
      ) : (
        <ul className={styles.grants} aria-label={t('ScreenGrants.Title')} id="screen-grants">
          {grants.map((grant) => (
            <GrantRow key={grant.name} grant={grant} onFailed={setOpenFailed} />
          ))}
        </ul>
      )}
      {openFailed && (
        <Text id="screen-grants-open-failed" role="status" tone="muted" className={styles.detail}>
          {t('ScreenGrants.OpenFailed')}
        </Text>
      )}
    </div>
  );
}
