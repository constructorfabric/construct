import { Button } from '@gears-frontx/ui-kit';
import { Lock, RotateCw } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { BlockedAction, Bounds } from '../glasshouse';
import type { ProctorState } from '../proctor';
import { t } from '../translation';
import { BrowserBox, boxMessage } from './BrowserBox';
import styles from './glasshouse.module.css';

const blockedTexts = {
  download: 'Proctor.Blocked.Download',
  print: 'Proctor.Blocked.Print',
  tools: 'Proctor.Blocked.Tools',
} as const satisfies Record<BlockedAction, string>;

const hideProctor = (): void => {
  void window.constructAgent.hideProctor();
};

/** An exam opened by a construct://proctor deep link, with reload for recovery. */
export function ProctorPage(): ReactNode {
  const [state, setState] = useState<ProctorState | null>(null);
  const address = state?.address ?? '';

  useEffect(() => window.constructAgent.onProctorState(setState), []);
  const show = useCallback((bounds: Bounds) => {
    void window.constructAgent.showProctor(bounds).then(setState);
  }, []);

  const reload = (): void => {
    void window.constructAgent.stepProctor('reload');
  };

  const problem = state?.problem ?? null;
  const empty = state !== null && address === '' && problem === null;
  return (
    <div className={styles.page}>
      <div className={styles.bar}>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Proctor.Reload')}
          onClick={reload}
        >
          <RotateCw aria-hidden />
        </Button>
        <span id="proctor-restricted" className={styles.sign} title={t('Proctor.RestrictedHint')}>
          <Lock aria-hidden size={14} />
          {t('Proctor.Restricted')}
        </span>
      </div>
      {state?.screenshot === 'open' ? (
        <p id="proctor-screenshot" role="status" className={styles.info}>
          {t('Proctor.ScreenshotOpen')}
        </p>
      ) : null}
      {state?.blocked == null ? null : (
        <p id="proctor-blocked" role="status" className={styles.info}>
          {t(blockedTexts[state.blocked])}
        </p>
      )}
      <BrowserBox id="proctor" problem={problem} show={show} hide={hideProctor} reload={reload}>
        {empty ? (
          <p id="proctor-empty" className={boxMessage}>
            {t('Proctor.NoActiveExam')}
          </p>
        ) : null}
      </BrowserBox>
    </div>
  );
}
