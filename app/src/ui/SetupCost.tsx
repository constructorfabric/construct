import { Spinner } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { isRunning } from '../dashboard-setup-protocol';
import type { SetupEstimate, SetupStatus } from '../dashboard-setup-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { estimateTexts, usedText } from './setup-text';

/** What a setup would take and who pays for it, said before the person starts it. */
export function SetupEstimateText({
  id,
  estimate,
}: {
  readonly id: string;
  readonly estimate: SetupEstimate | null;
}): ReactNode {
  const state = estimate?.state ?? 'counting';
  return (
    <div id={id} data-state={state} role="status" className={styles.setupEstimate}>
      {estimate === null || estimate.state === 'loading' || estimate.state === 'counting' ? (
        <p className={styles.setupEstimateWaiting}>
          {/* The text says what the loader means; the kit's own status role would say it twice. */}
          <Spinner compact role="presentation" aria-label={undefined} />
          {state === 'loading' ? t('SetupCost.Loading') : t('SetupCost.Counting')}
        </p>
      ) : (
        estimateTexts(estimate).map((text) => (
          <p key={text} className={styles.setupText}>
            {text}
          </p>
        ))
      )}
    </div>
  );
}

/** What the run has used so far, or used in all once it has ended; nothing before any run. */
export function SetupUsedText({
  id,
  status,
}: {
  readonly id: string;
  readonly status: SetupStatus;
}): ReactNode {
  const running = isRunning(status.state);
  const { used } = status;
  // A run that ended before its first call used nothing.
  if (used === undefined || (!running && used.calls === 0)) {
    return null;
  }
  return (
    <p id={id} className={styles.setupText}>
      {usedText(used, running)}
    </p>
  );
}
