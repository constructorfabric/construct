import { Alert, Button, Heading, StatusDot, Text } from '@gears-frontx/ui-kit';
import { Fingerprint } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import { requiresAuthentication, type VaultStatus } from '../vault-protocol';
import { App } from './App';
import { StartingConstruct } from './StartingConstruct';
import symbol from './components/construct-symbol.png';
import { ActiveVault } from './VaultSettings';
import { VaultBackdrop } from './VaultBackdrop';
import styles from './vault.module.css';

function GateContent({ status }: { readonly status: VaultStatus }): ReactNode {
  const [needsMove, setNeedsMove] = useState(false);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const protectedMemory = requiresAuthentication(status);
  const unlock = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    void window.constructAgent.getNeedsMove().then(setNeedsMove);
  }, []);
  useEffect(() => {
    if (status.state === 'locked') unlock.current?.focus();
  }, [status.state]);
  const ask = async (action: 'unlock' | 'lock'): Promise<void> => {
    setBusy(true);
    setFailed(false);
    const result = await window.constructAgent.memoryVault({ action }).catch(() => null);
    setBusy(false);
    if (!result || result.error || (action === 'unlock' && result.state !== 'unlocked')) {
      setFailed(true);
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
        <Button onClick={() => void ask('lock')}>{t('Vault.Retry')}</Button>
      </>
    );
  const alert = (failed || status.error) && (
    <Alert variant="destructive" role="alert">
      {t(protectedMemory ? 'Vault.UnlockFailed' : 'Vault.OpenFailed')}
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
        onClick={() => void ask('unlock')}
      >
        {t(protectedMemory ? 'Vault.Unlock' : 'Vault.Open')}
      </Button>
      {protectedMemory && (
        <button
          type="button"
          disabled={busy}
          className={styles.link}
          onClick={() => void ask('unlock')}
        >
          {t('Vault.Password')}
        </button>
      )}
    </>
  );
}

export function VaultGate(): ReactNode {
  const [status, setStatus] = useState<VaultStatus | null>();
  useEffect(() => {
    let fresh = true;
    let canAutoOpen = true;
    const receive = (next: VaultStatus | null): void => {
      if (next?.state === 'unlocked' || next?.state === 'locking') canAutoOpen = false;
      // Consume the automatic open before rendering a manual Open button.
      // An explicit lock or a failed attempt must never trigger another try.
      if (canAutoOpen && next?.state === 'locked' && !requiresAuthentication(next) && !next.error) {
        canAutoOpen = false;
        setStatus({ state: 'starting' });
        void window.constructAgent
          .memoryVault({ action: 'unlock' })
          .catch(() => setStatus({ state: 'error' }));
        return;
      }
      setStatus(next);
    };
    const remove = window.constructAgent.onVaultChanged((next) => {
      fresh = false;
      receive(next);
    });
    void window.constructAgent.memoryVault({ action: 'status' }).then(
      (value) => {
        if (fresh) receive(value);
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
  if (
    status === undefined ||
    status?.state === 'starting' ||
    status?.state === 'unlocking' ||
    status?.state === 'locking'
  )
    return <StartingConstruct />;
  if (status === null) return <App />;
  if (status.state === 'unlocked') {
    return (
      <ActiveVault.Provider value={status}>
        <App />
      </ActiveVault.Provider>
    );
  }
  return (
    <main className={styles.shell}>
      <VaultBackdrop />
      <div className={styles.center}>
        <section className={styles.prompt}>
          <GateContent status={status} />
        </section>
        {status.state === 'locked' && requiresAuthentication(status) && (
          <div className={styles.foot}>
            <StatusDot tone="success" label={t('Vault.AgentRunning')} />
          </div>
        )}
      </div>
    </main>
  );
}
