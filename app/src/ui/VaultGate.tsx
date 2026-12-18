import { Alert, Button, Heading, Spinner, StatusDot, Text } from '@gears-frontx/ui-kit';
import { Archive, Fingerprint, LockKeyhole } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import type { VaultAction, VaultSpace, VaultStatus } from '../vault-protocol';
import { App } from './App';
import symbol from './components/construct-symbol.png';
import { ActiveVault } from './VaultSettings';
import { VaultBackdrop, VaultWelcome } from './VaultWelcome';
import styles from './vault.module.css';

function GateContent({
  status,
  initialSpace,
}: {
  readonly status: VaultStatus;
  readonly initialSpace: VaultSpace;
}): ReactNode {
  const [needsMove, setNeedsMove] = useState(false);
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);
  const [space, setSpace] = useState(initialSpace);
  const [password, setPassword] = useState(false);
  const protectedSpace = status.privacy?.enabled !== false;
  const unlock = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    void window.constructAgent.getNeedsMove().then(setNeedsMove);
  }, []);
  useEffect(() => {
    if (status.state === 'locked') unlock.current?.focus();
  }, [status.state]);
  const ask = async (input: VaultAction): Promise<void> => {
    setBusy(true);
    setFailure('');
    const result = await window.constructAgent.memoryVault(input).catch(() => null);
    setBusy(false);
    setPassword(false);
    if (
      !result ||
      result.error ||
      (input.action === 'unlock' && result.space !== input.space) ||
      (input.action === 'privacy' &&
        (!result.privacy?.asked || result.privacy.enabled !== input.enabled))
    ) {
      setFailure(
        t(
          input.action === 'migrate'
            ? 'Vault.MigrationFailed'
            : input.action === 'privacy'
              ? 'Privacy.Failed'
              : 'Vault.UnlockFailed',
        ),
      );
    }
  };
  if (status.state === 'error')
    return (
      <>
        <Heading typography="display" render={<h1 />}>
          {t('Vault.Unavailable')}
        </Heading>
        <Alert role="alert">
          {t(
            needsMove
              ? 'App.NeedsMove'
              : status.error
                ? 'Vault.EjectFailed'
                : 'Vault.UnavailableHint',
          )}
        </Alert>
        <Button onClick={() => void ask({ action: 'lock' })}>{t('Vault.Retry')}</Button>
      </>
    );
  if (status.state === 'unlocking' || status.state === 'locking')
    return (
      <>
        <Spinner
          label={t(
            status.state === 'locking'
              ? 'Vault.Locking'
              : status.migration
                ? 'Vault.Migrating'
                : 'Vault.Unlocking',
          )}
        />
        {password && status.state === 'unlocking' && (
          <Text role="status" tone="muted">
            {t('Vault.PasswordHint')}
          </Text>
        )}
      </>
    );
  if (status.space === 'review')
    return (
      <>
        <Heading typography="display" render={<h1 />}>
          {t('Vault.Archive')}
        </Heading>
        <Text tone="muted">{t('Vault.ReviewHint')}</Text>
        <code className={styles.path}>{status.archivePath}</code>
        <Button icon={<LockKeyhole />} onClick={() => void ask({ action: 'lock' })}>
          {t('Vault.LockArchive')}
        </Button>
      </>
    );
  if (status.privacy?.asked === false) {
    return (
      <VaultWelcome
        existing={status.existing === true}
        busy={busy}
        failure={failure}
        choose={(enabled) => {
          // Creating the first protected space already requires user presence.
          // A separate policy confirmation here would ask for two fingerprints.
          void ask(
            enabled && !status.migration
              ? { action: 'unlock', space }
              : { action: 'privacy', enabled, minutes: 10 },
          );
        }}
      />
    );
  }
  const alert = failure && (
    <Alert variant="destructive" role="alert">
      {failure}
    </Alert>
  );
  if (status.migration)
    return (
      <>
        <Archive size={26} aria-hidden />
        <Heading typography="heading-1" render={<h1 />}>
          {t('Vault.MigrateTitle')}
        </Heading>
        <Text tone="muted">{t('Vault.MigrateHint')}</Text>
        {alert}
        <Button disabled={busy} onClick={() => void ask({ action: 'migrate' })}>
          {t('Vault.Migrate')}
        </Button>
      </>
    );
  return (
    <>
      <img src={symbol} className={styles.logo} width="56" height="56" alt="" />
      <Heading typography="heading-1" render={<h1 />}>
        {t(protectedSpace ? 'Vault.Title' : 'Vault.Choose')}
      </Heading>
      {protectedSpace && <Text tone="muted">{t('Vault.Hint')}</Text>}
      <div className={styles.choices} role="group" aria-label={t('Vault.Select')}>
        {(['work', 'personal'] as const).map((choice) => (
          <button
            key={choice}
            type="button"
            disabled={busy}
            aria-pressed={space === choice}
            onClick={() => {
              setSpace(choice);
              setFailure('');
              setPassword(false);
            }}
          >
            {t(`MemoryPage.Space.${choice}`)}
          </button>
        ))}
      </div>
      {alert}
      <Button
        ref={unlock}
        id={`unlock-${space}`}
        size="lg"
        className={styles.unlock}
        icon={protectedSpace ? <Fingerprint /> : undefined}
        disabled={busy}
        onClick={() => void ask({ action: 'unlock', space })}
      >
        {protectedSpace
          ? t('Vault.Unlock')
          : t('Vault.Open', { space: t(`MemoryPage.Space.${space}`) })}
      </Button>
      {protectedSpace && (
        <button
          type="button"
          disabled={busy}
          className={styles.link}
          onClick={() => {
            setPassword(true);
            void ask({ action: 'unlock', space });
          }}
        >
          {t('Vault.Password')}
        </button>
      )}
      {status.archive && (
        <Button
          variant="ghost"
          size="sm"
          disabled={busy}
          icon={<Archive />}
          onClick={() => void ask({ action: 'review' })}
        >
          {t('Vault.Review')}
        </Button>
      )}
    </>
  );
}

export function VaultGate(): ReactNode {
  const [status, setStatus] = useState<VaultStatus | null>();
  const [lastSpace, setLastSpace] = useState<VaultSpace>('work');
  const opened = useRef(false);
  useEffect(() => {
    if (status?.state === 'unlocked' && (status.space === 'personal' || status.space === 'work')) {
      opened.current = true;
      setLastSpace(status.space);
    }
    // Only auto-open on a fresh window or after initial setup. Never retry a
    // failed unlock or undo an explicit lock when a status poll arrives.
    if (
      status?.state === 'locked' &&
      status.privacy?.asked &&
      !status.privacy.enabled &&
      !status.migration &&
      !opened.current
    ) {
      opened.current = true;
      void window.constructAgent.memoryVault({ action: 'unlock', space: lastSpace });
    }
  }, [status, lastSpace]);
  useEffect(() => {
    let fresh = true;
    const remove = window.constructAgent.onVaultChanged((next) => {
      fresh = false;
      setStatus(next);
    });
    void window.constructAgent.memoryVault({ action: 'status' }).then(
      (value) => {
        if (fresh) setStatus(value);
      },
      () => {
        if (fresh) setStatus({ state: 'error', space: null, migration: false, routes: {} });
      },
    );
    return () => {
      fresh = false;
      remove();
    };
  }, []);
  if (status === undefined) return null;
  if (status === null) return <App />;
  if (status.state === 'unlocked' && (status.space === 'work' || status.space === 'personal')) {
    return (
      <ActiveVault.Provider value={{ ...status, space: status.space }}>
        <App key={status.space} />
      </ActiveVault.Provider>
    );
  }
  const welcome = status.state === 'locked' && status.privacy?.asked === false;
  return (
    <main className={styles.shell}>
      <VaultBackdrop />
      <div className={welcome ? undefined : styles.center}>
        <section className={styles.prompt}>
          <GateContent status={status} initialSpace={lastSpace} />
        </section>
        {status.state === 'locked' &&
          !welcome &&
          !status.migration &&
          status.privacy?.enabled !== false && (
            <div className={styles.foot}>
              <StatusDot tone="success" label={t('Vault.AgentRunning')} />
            </div>
          )}
      </div>
    </main>
  );
}
