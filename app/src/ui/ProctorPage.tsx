import { Button, Input } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, Lock, RotateCw } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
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

/**
 * A regular browser: an address bar with back, forward and reload, and the web page below it,
 * exactly like Glasshouse's. Reached from its own entry of the side menu, not Glasshouse's, and
 * opened the same two ways: a link (`construct://proctor?url=<address>`), or the address bar
 * here as a backup when no link reached the app wrapped this way.
 */
export function ProctorPage(): ReactNode {
  const [state, setState] = useState<ProctorState | null>(null);
  const [draft, setDraft] = useState('');
  const [refused, setRefused] = useState(false);
  const address = state?.address ?? '';

  useEffect(() => {
    setDraft(address);
  }, [address]);

  useEffect(() => window.constructAgent.onProctorState(setState), []);
  const show = useCallback((bounds: Bounds) => {
    void window.constructAgent.showProctor(bounds).then(setState);
  }, []);

  const waiting = state?.waiting ?? false;
  useEffect(() => {
    if (waiting) {
      void window.constructAgent.stepProctor('continue');
    }
  }, [waiting]);

  const submit = (event: FormEvent): void => {
    event.preventDefault();
    void window.constructAgent.goProctor(draft).then((result) => {
      setRefused(result === 'refused');
    });
  };
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    void window.constructAgent.stepProctor(which);
  };

  const problem = state?.problem ?? null;
  const empty = state !== null && state.noStartAddress && address === '' && problem === null;
  return (
    <div className={styles.page}>
      <form className={styles.bar} onSubmit={submit}>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Proctor.Back')}
          disabled={!state?.canGoBack}
          onClick={step('back')}
        >
          <ArrowLeft aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Proctor.Forward')}
          disabled={!state?.canGoForward}
          onClick={step('forward')}
        >
          <ArrowRight aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Proctor.Reload')}
          onClick={step('reload')}
        >
          <RotateCw aria-hidden />
        </Button>
        <Input
          id="proctor-address"
          aria-label={t('Proctor.Address')}
          aria-invalid={refused || undefined}
          spellCheck={false}
          autoCapitalize="off"
          value={draft}
          onValueChange={(value) => {
            setDraft(value);
            setRefused(false);
          }}
        />
        <span id="proctor-restricted" className={styles.sign} title={t('Proctor.RestrictedHint')}>
          <Lock aria-hidden size={14} />
          {t('Proctor.Restricted')}
        </span>
      </form>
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
      {refused ? (
        <p id="proctor-refused" role="alert" className={styles.note}>
          {t('Proctor.Refused')}
        </p>
      ) : null}
      <BrowserBox id="proctor" problem={problem} show={show} hide={hideProctor} reload={step('reload')}>
        {empty ? (
          <p id="proctor-empty" className={boxMessage}>
            {t('Proctor.NoStartAddress')}
          </p>
        ) : null}
      </BrowserBox>
    </div>
  );
}
