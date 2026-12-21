import { Alert, Button, Heading, Spinner, StatusDot, Text } from '@gears-frontx/ui-kit';
import { Fingerprint } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import type { VaultAction, VaultStatus } from '../vault-protocol';
import { App } from './App';
import symbol from './components/construct-symbol.png';
import { ActiveVault } from './VaultSettings';
import { VaultBackdrop, VaultWelcome } from './VaultWelcome';
import styles from './vault.module.css';

function GateContent({ status }: { readonly status: VaultStatus }): ReactNode {
  const [needsMove, setNeedsMove] = useState(false);
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);
  const [password, setPassword] = useState(false);
  const protectedMemory = status.privacy?.enabled !== false;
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
      (input.action === 'unlock' && result.state !== 'unlocked') ||
      (input.action === 'privacy' &&
        (!result.privacy?.asked || result.privacy.enabled !== input.enabled))
    ) {
      setFailure(t(input.action === 'privacy' ? 'Privacy.Failed' : 'Vault.UnlockFailed'));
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
        <Spinner label={t(status.state === 'locking' ? 'Vault.Locking' : 'Vault.Unlocking')} />
        {password && status.state === 'unlocking' && (
          <Text role="status" tone="muted">
            {t('Vault.PasswordHint')}
          </Text>
        )}
      </>
    );
  if (status.privacy?.asked === false) {
    return (
      <VaultWelcome
        existing={status.existing === true}
        busy={busy}
        failure={failure}
        choose={(enabled) => {
          // The first protected unlock already requires user presence.
          // A separate policy confirmation here would ask for two fingerprints.
          void ask(enabled ? { action: 'unlock' } : { action: 'privacy', enabled, minutes: 10 });
        }}
      />
    );
  }
  const alert = failure && (
    <Alert variant="destructive" role="alert">
      {failure}
    </Alert>
  );
  return (
    <>
      <img src={symbol} className={styles.logo} width="56" height="56" alt="" />
      <Heading typography="heading-1" render={<h1 />}>
        {t(protectedMemory ? 'Vault.Title' : 'App.Name')}
      </Heading>
      {protectedMemory && <Text tone="muted">{t('Vault.Hint')}</Text>}
      {alert}
      <Button
        ref={unlock}
        id="unlock-construct"
        size="lg"
        className={styles.unlock}
        icon={protectedMemory ? <Fingerprint /> : undefined}
        disabled={busy}
        onClick={() => void ask({ action: 'unlock' })}
      >
        {t(protectedMemory ? 'Vault.Unlock' : 'Vault.Open')}
      </Button>
      {protectedMemory && (
        <button
          type="button"
          disabled={busy}
          className={styles.link}
          onClick={() => {
            setPassword(true);
            void ask({ action: 'unlock' });
          }}
        >
          {t('Vault.Password')}
        </button>
      )}
    </>
  );
}

export function VaultGate(): ReactNode {
  const [status, setStatus] = useState<VaultStatus | null>();
  const opened = useRef(false);
  useEffect(() => {
    if (status?.state === 'unlocked') opened.current = true;
    // Only auto-open on a fresh window or after initial setup. Never retry a
    // failed unlock or undo an explicit lock when a status poll arrives.
    if (
      status?.state === 'locked' &&
      status.privacy?.asked &&
      !status.privacy.enabled &&
      !opened.current
    ) {
      opened.current = true;
      void window.constructAgent.memoryVault({ action: 'unlock' });
    }
  }, [status]);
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
        if (fresh) setStatus({ state: 'error' });
      },
    );
    return () => {
      fresh = false;
      remove();
    };
  }, []);
  if (status === undefined) return null;
  if (status === null) return <App />;
  if (status.state === 'unlocked') {
    return (
      <ActiveVault.Provider value={status}>
        <App />
      </ActiveVault.Provider>
    );
  }
  const welcome = status.state === 'locked' && status.privacy?.asked === false;
  return (
    <main className={styles.shell}>
      <VaultBackdrop />
      <div className={welcome ? undefined : styles.center}>
        <section className={styles.prompt}>
          <GateContent status={status} />
        </section>
        {status.state === 'locked' && !welcome && status.privacy?.enabled !== false && (
          <div className={styles.foot}>
            <StatusDot tone="success" label={t('Vault.AgentRunning')} />
          </div>
        )}
      </div>
    </main>
  );
}
