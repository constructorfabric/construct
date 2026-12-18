import { Alert, Button, Heading, Spinner, Text } from '@gears-frontx/ui-kit';
import {
  Archive,
  Brain,
  BriefcaseBusiness,
  Compass,
  Globe,
  LockKeyhole,
  UserRound,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import type { VaultAction, VaultStatus } from '../vault-protocol';
import { App } from './App';
import { GlasshousePage } from './GlasshousePage';
import { WebBrowserPage } from './WebBrowserPage';
import { ActiveVault } from './VaultSettings';
import styles from './vault.module.css';

function GateContent({ status }: { readonly status: VaultStatus }): ReactNode {
  const [needsMove, setNeedsMove] = useState(false);
  const [failure, setFailure] = useState('');
  useEffect(() => {
    void window.constructAgent.getNeedsMove().then(setNeedsMove);
  }, []);
  const ask = async (input: VaultAction): Promise<void> => {
    setFailure('');
    const result = await window.constructAgent.memoryVault(input).catch(() => null);
    if (!result || result.error || (input.action === 'unlock' && result.space !== input.space)) {
      setFailure(t(input.action === 'migrate' ? 'Vault.MigrationFailed' : 'Vault.UnlockFailed'));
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
      <Spinner
        label={t(
          status.state === 'locking'
            ? 'Vault.Locking'
            : status.migration
              ? 'Vault.Migrating'
              : 'Vault.Unlocking',
        )}
      />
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
  return (
    <>
      <LockKeyhole aria-hidden size={26} />
      <Heading typography="display" render={<h1 />}>
        {t(status.migration ? 'Vault.MigrateTitle' : 'Vault.Title')}
      </Heading>
      <Text tone="muted">{t(status.migration ? 'Vault.MigrateHint' : 'Vault.Hint')}</Text>
      {failure !== '' && (
        <Alert variant="destructive" role="alert">
          {failure}
        </Alert>
      )}
      {status.migration ? (
        <Button icon={<Archive />} onClick={() => void ask({ action: 'migrate' })}>
          {t('Vault.Migrate')}
        </Button>
      ) : (
        <>
          <div className={styles.choices}>
            {(['work', 'personal'] as const).map((space) => {
              const Icon = space === 'work' ? BriefcaseBusiness : UserRound;
              const label = t(`MemoryPage.Space.${space}`);
              return (
                <div className={styles.space} key={space}>
                  <Icon aria-hidden size={18} />
                  <strong>{label}</strong>
                  <Button
                    id={`unlock-${space}`}
                    aria-label={t('Vault.UnlockSpace', { space: label })}
                    variant="outline"
                    onClick={() => void ask({ action: 'unlock', space })}
                  >
                    {t('Vault.Unlock')}
                  </Button>
                </div>
              );
            })}
          </div>
          {status.archive && (
            <Button
              variant="ghost"
              icon={<Archive />}
              onClick={() => void ask({ action: 'review' })}
            >
              {t('Vault.Review')}
            </Button>
          )}
        </>
      )}
      <Text tone="muted">{t('Vault.Timeout')}</Text>
    </>
  );
}

/** Only independent browser pages are available here. No chat, profile or collection hooks run. */
function Locked({ status }: { readonly status: VaultStatus }): ReactNode {
  const [page, setPage] = useState<'memory' | 'browser' | 'glasshouse'>('memory');
  useEffect(() => window.constructAgent.onBrowserOpened(() => setPage('browser')), []);
  return (
    <main className={styles.shell}>
      <nav aria-label={t('App.Navigation')} className={styles.nav}>
        {(
          [
            ['memory', Brain, 'App.Memory'],
            ['browser', Compass, 'App.Browser'],
            ['glasshouse', Globe, 'App.Glasshouse'],
          ] as const
        ).map(([id, Icon, label]) => (
          <Button
            key={id}
            variant={page === id ? 'outline' : 'ghost'}
            icon={<Icon />}
            aria-current={page === id ? 'page' : undefined}
            onClick={() => setPage(id)}
          >
            {t(label)}
          </Button>
        ))}
      </nav>
      {page === 'browser' ? (
        <WebBrowserPage />
      ) : page === 'glasshouse' ? (
        <GlasshousePage />
      ) : (
        <div className={styles.center}>
          <section className={styles.prompt}>
            <GateContent status={status} />
          </section>
        </div>
      )}
    </main>
  );
}

export function VaultGate(): ReactNode {
  const [status, setStatus] = useState<VaultStatus | null>();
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
  return <Locked status={status} />;
}
