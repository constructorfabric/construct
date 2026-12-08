import { Alert, Button } from '@gears-frontx/ui-kit';
import { Plug, Unplug } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { ClaudeMemoryResult, ClaudeTarget } from '../claude-memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';

const texts = {
  code: {
    id: 'claude-memory',
    title: 'ClaudeMemory.Code.Title',
    description: 'ClaudeMemory.Code.Description',
    connect: 'ClaudeMemory.Code.Connect',
    connected: 'ClaudeMemory.Code.Connected',
    notInstalled: 'ClaudeMemory.Code.NotInstalled',
    failed: 'ClaudeMemory.Code.Failed',
  },
  app: {
    id: 'claude-app-memory',
    title: 'ClaudeMemory.App.Title',
    description: 'ClaudeMemory.App.Description',
    connect: 'ClaudeMemory.App.Connect',
    connected: 'ClaudeMemory.App.Connected',
    notInstalled: 'ClaudeMemory.App.NotInstalled',
    failed: 'ClaudeMemory.App.Failed',
  },
} as const;

/**
 * Construct's memory in the person's own Claude Code or Claude app: one button makes Construct one
 * of its MCP servers, and the same place takes it out.
 */
export function ClaudeMemorySection({ target }: { readonly target: ClaudeTarget }): ReactNode {
  const [result, setResult] = useState<ClaudeMemoryResult | null>(null);
  const [pending, setPending] = useState<'connect' | 'disconnect' | null>(null);
  const text = texts[target];

  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.getClaudeMemory(target).then((read) => {
      if (!cancelled) {
        setResult(read);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [target]);

  const act = (kind: 'connect' | 'disconnect'): void => {
    setPending(kind);
    const call =
      kind === 'connect'
        ? window.constructAgent.connectClaudeMemory(target)
        : window.constructAgent.disconnectClaudeMemory(target);
    void call.then((answer) => {
      setResult(answer);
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
            {t('ClaudeMemory.Disconnect')}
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
