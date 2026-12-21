import type { ReactNode } from 'react';
import { t } from '../translation';
import symbol from './components/construct-symbol.png';
import styles from './vault.module.css';

/** Shared by the agent, storage and onboarding checks before a page is ready. */
export function StartingConstruct(): ReactNode {
  return (
    <main className={styles.starting} role="status" aria-label={t('Vault.Starting')}>
      <img src={symbol} width="56" height="56" alt="" />
    </main>
  );
}
