import { Alert, Button, Heading, StatusDot, Text } from '@gears-frontx/ui-kit';
import { Fingerprint } from 'lucide-react';
import { QueryClientProvider } from '@tanstack/react-query';
import { useNeedsMove } from './queries/shell';
import { VaultCommand, useVaultSession } from './queries/vault';
import { useContext, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import { requiresAuthentication, type VaultStatus } from '../vault-protocol';
import { App } from './App';
import { StartingConstruct } from './StartingConstruct';
import symbol from './components/construct-symbol.png';
import { ActiveVault } from './VaultSettings';
import styles from './vault.module.css';

function GateContent({ status }: { readonly status: VaultStatus }): ReactNode {
  const needsMove = useNeedsMove();
  const command = useContext(VaultCommand);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const protectedMemory = requiresAuthentication(status);
  const unlock = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (status.state === 'locked') unlock.current?.focus();
  }, [status.state]);
  const ask = async (action: 'unlock' | 'lock'): Promise<void> => {
    setBusy(true);
    setFailed(false);
    const result = await command({ action });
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
    </>
  );
}

export function VaultGate(): ReactNode {
  const { status, workspace, ask } = useVaultSession();
  if (workspace && status !== undefined) {
    return (
      <VaultCommand.Provider value={ask}>
        <ActiveVault.Provider value={status}>
          <QueryClientProvider client={workspace.client} key={workspace.id}>
            <App />
          </QueryClientProvider>
        </ActiveVault.Provider>
      </VaultCommand.Provider>
    );
  }
  if (status?.state !== 'locked' && status?.state !== 'error') return <StartingConstruct />;
  return (
    <main className={styles.shell}>
      <section className={styles.prompt}>
        <VaultCommand.Provider value={ask}>
          <GateContent status={status} />
        </VaultCommand.Provider>
      </section>
      {status.state === 'locked' && requiresAuthentication(status) && (
        <div className={styles.foot}>
          <StatusDot tone="success" label={t('Vault.AgentRunning')} />
        </div>
      )}
    </main>
  );
}
