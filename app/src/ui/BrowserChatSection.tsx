import { reads } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { useCommands } from './queries/commands';
import { Alert } from '@gears-frontx/ui-kit';
import { useState } from 'react';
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
  const commands = useCommands();
  const client = useQueryClient();
  const [changed, setChanged] = useState(false);
  const [saving, setSaving] = useState(false);
  const key = ['browserChat', 'enabled'];
  const { data: enabled = null } = useQuery({
    queryKey: key,
    queryFn: () => reads().getBrowserChat(),
  });
  const { data: npx } = useQuery({
    queryKey: ['browserChat', 'npx'],
    queryFn: () => reads().hasNpx(),
  });
  const change = (next: boolean) => {
    setSaving(true);
    void commands.setBrowserChat(next).then((saved) => {
      if (!currentClient(client)) return;
      client.setQueryData(key, saved);
      setChanged((was) => was || saved === next);
      setSaving(false);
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
        disabled={saving || enabled === null}
        onChange={change}
      />
    </Section>
  );
}
