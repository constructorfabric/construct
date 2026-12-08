import { Alert } from '@gears-frontx/ui-kit';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';
import { SwitchRow } from './components/SwitchRow';

/** The Browser access section is not shown where the app opens no port and writes no file: Windows. */
export const browserChatAvailable = (): boolean => !navigator.platform.includes('Win');

/**
 * The switch that lets the chat use the Browser page. The app opens its debugging port at the
 * start, when the switch is on, so a change applies after the app starts again, and the section
 * says so once the switch is changed. The chat runs its browser tool with `npx`: when the app does
 * not find it, the section says the chat has no Browser access until Node is installed.
 */
export function BrowserChatSection(): ReactNode {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [changed, setChanged] = useState(false);
  // `null` until the app has looked for `npx`.
  const [npx, setNpx] = useState<boolean | null>(null);

  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.getBrowserChat().then((saved) => {
      if (!cancelled) {
        setEnabled(saved);
      }
    });
    void window.constructAgent.hasNpx().then((found) => {
      if (!cancelled) {
        setNpx(found);
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // The switch shows what the app kept: one that could not be saved goes back, and changes nothing.
  const change = (next: boolean): void => {
    setEnabled(next);
    void window.constructAgent.setBrowserChat(next).then((saved) => {
      setEnabled(saved);
      setChanged((was) => was || saved === next);
    });
  };

  return (
    <Section
      titleId="browser-chat-title"
      card
      title={t('BrowserChat.Title')}
      description={t('BrowserChat.Description')}
      notice={changed ? t('BrowserChat.Restart') : null}
      noticeId="browser-chat-restart"
      after={
        enabled !== false &&
        npx === false && (
          <Alert id="browser-chat-npx" role="status" className={styles.outcome}>
            {t('BrowserChat.NoNpx')}
          </Alert>
        )
      }
    >
      <SwitchRow
        id="browser-chat-enabled"
        label={t('BrowserChat.Switch')}
        description={t('BrowserChat.SwitchHint')}
        checked={enabled ?? true}
        disabled={enabled === null}
        onChange={change}
      />
    </Section>
  );
}
