import { Alert, Button } from '@gears-frontx/ui-kit';
import { Plug, Unplug } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { ClaudeMemoryResult } from '../claude-memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';

/**
 * Construct's memory in the person's own Claude Code: one button makes Construct one of Claude
 * Code's MCP servers, in every folder, and the same place takes it out.
 */
export function ClaudeMemorySection(): ReactNode {
  const [result, setResult] = useState<ClaudeMemoryResult | null>(null);
  const [pending, setPending] = useState<'connect' | 'disconnect' | null>(null);

  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.getClaudeMemory().then((read) => {
      if (!cancelled) {
        setResult(read);
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const act = (kind: 'connect' | 'disconnect'): void => {
    setPending(kind);
    const call =
      kind === 'connect'
        ? window.constructAgent.connectClaudeMemory()
        : window.constructAgent.disconnectClaudeMemory();
    void call.then((answer) => {
      setResult(answer);
      setPending(null);
    });
  };

  const state = result?.ok === true ? result.state : null;
  const notice =
    state === 'connected'
      ? t('ClaudeMemory.Connected')
      : state === 'no_claude_code'
        ? t('ClaudeMemory.NoClaudeCode')
        : null;
  return (
    <Section
      titleId="claude-memory-title"
      card
      title={t('ClaudeMemory.Title')}
      description={t('ClaudeMemory.Description')}
      notice={notice}
      noticeId="claude-memory-state"
      actions={
        state === 'connected' ? (
          <Button
            id="claude-memory-disconnect"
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
            id="claude-memory-connect"
            type="button"
            icon={<Plug />}
            loading={pending === 'connect'}
            disabled={pending !== null || result === null || state === 'no_claude_code'}
            onClick={() => {
              act('connect');
            }}
          >
            {t('ClaudeMemory.Connect')}
          </Button>
        )
      }
      after={
        result?.ok === false && (
          <Alert id="claude-memory-error" variant="destructive" className={styles.outcome}>
            {t('ClaudeMemory.Failed', { reason: result.error })}
          </Alert>
        )
      }
    />
  );
}
