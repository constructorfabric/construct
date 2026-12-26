import { reads, unavailable } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { useCommands } from './queries/commands';
import { Alert, Button } from '@gears-frontx/ui-kit';
import { Plug, Unplug } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { MemoryClient } from '../memory-client-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';

const texts = {
  'claude-code': {
    id: 'claude-memory',
    title: 'MemoryClient.ClaudeCode.Title',
    description: 'MemoryClient.ClaudeCode.Description',
    connect: 'MemoryClient.ClaudeCode.Connect',
    connected: 'MemoryClient.ClaudeCode.Connected',
    notInstalled: 'MemoryClient.ClaudeCode.NotInstalled',
    failed: 'MemoryClient.ClaudeCode.Failed',
  },
  'claude-app': {
    id: 'claude-app-memory',
    title: 'MemoryClient.ClaudeApp.Title',
    description: 'MemoryClient.ClaudeApp.Description',
    connect: 'MemoryClient.ClaudeApp.Connect',
    connected: 'MemoryClient.ClaudeApp.Connected',
    notInstalled: 'MemoryClient.ClaudeApp.NotInstalled',
    failed: 'MemoryClient.ClaudeApp.Failed',
  },
  codex: {
    id: 'codex-memory',
    title: 'MemoryClient.Codex.Title',
    description: 'MemoryClient.Codex.Description',
    connect: 'MemoryClient.Codex.Connect',
    connected: 'MemoryClient.Codex.Connected',
    notInstalled: 'MemoryClient.Codex.NotInstalled',
    failed: 'MemoryClient.Codex.Failed',
  },
} as const;

/**
 * Construct's memory in the person's own Claude Code, Claude app or Codex: one button makes
 * Construct one of its MCP servers, and the same place takes it out.
 */
export function MemoryClientSection({ target }: { readonly target: MemoryClient }): ReactNode {
  const commands = useCommands();
  const client = useQueryClient();
  const key = ['memoryClient', target];
  const { data: result = null } = useQuery({
    queryKey: key,
    queryFn: () =>
      reads()
        .getMemoryClient(target)
        .catch(() => unavailable),
  });
  const [pending, setPending] = useState<'connect' | 'disconnect' | null>(null);
  const text = texts[target];

  const act = (kind: 'connect' | 'disconnect'): void => {
    setPending(kind);
    const call =
      kind === 'connect'
        ? commands.connectMemoryClient(target)
        : commands.disconnectMemoryClient(target);
    void call.then((answer) => {
      if (!currentClient(client)) return;
      void client.cancelQueries({ queryKey: key });
      client.setQueryData(key, answer);
      setPending(null);
    });
  };

  const state = result?.ok === true ? result.state : null;
  const notice =
    state === 'connected'
      ? t(text.connected)
      : state === 'not_installed'
        ? t(text.notInstalled)
        : null;
  return (
    <Section
      titleId={`${text.id}-title`}
      card
      title={t(text.title)}
      description={t(text.description)}
      notice={notice}
      noticeId={`${text.id}-state`}
      actions={
        state === 'connected' ? (
          <Button
            id={`${text.id}-disconnect`}
            type="button"
            variant="outline"
            icon={<Unplug />}
            loading={pending === 'disconnect'}
            disabled={pending !== null}
            onClick={() => {
              act('disconnect');
            }}
          >
            {t('MemoryClient.Disconnect')}
          </Button>
        ) : (
          <Button
            id={`${text.id}-connect`}
            type="button"
            icon={<Plug />}
            loading={pending === 'connect'}
            disabled={pending !== null || result === null || state === 'not_installed'}
            onClick={() => {
              act('connect');
            }}
          >
            {t(text.connect)}
          </Button>
        )
      }
      after={
        result?.ok === false && (
          <Alert id={`${text.id}-error`} variant="destructive" className={styles.outcome}>
            {t(text.failed, { reason: result.error })}
          </Alert>
        )
      }
    />
  );
}
