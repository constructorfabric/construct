import { events } from './queries/bridge';
import { useProgressListener } from './queries/settings';
import { useCommands } from './queries/commands';
import { Alert, Button, Spinner, Text } from '@gears-frontx/ui-kit';
import { CircleCheck, CircleX, Play, X } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { memoryRowsAfter } from '../memory-check-protocol';
import type { MemoryCheckResult, MemoryCheckRow } from '../memory-check-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';

/** Nothing run yet, a run under way, or how the last one ended. */
type State =
  | { readonly kind: 'idle' }
  | {
      readonly kind: 'running';
      readonly rows: readonly MemoryCheckRow[];
      readonly progress: { readonly done: number; readonly of: number } | null;
    }
  | {
      readonly kind: 'ended';
      readonly result: MemoryCheckResult;
      readonly rows: readonly MemoryCheckRow[];
    };

const capitalised = (name: string): string => name.charAt(0).toUpperCase() + name.slice(1);
const count = (n: number): string => n.toLocaleString('en-US');

/**
 * The memory check on the connected model: one line for each kind of thing, the verdict and the
 * tokens it cost. A run takes minutes, so the button is off while it goes, and a run that failed
 * or was cancelled says so. Never the cases and never the model's output.
 */
export function MemoryCheckBlock({ connected }: { readonly connected: boolean }): ReactNode {
  const track = useProgressListener();
  const commands = useCommands();
  const [state, setState] = useState<State>({ kind: 'idle' });
  const running = state.kind === 'running';

  const run = async (): Promise<void> => {
    let rows: readonly MemoryCheckRow[] = [];
    setState({ kind: 'running', rows, progress: null });
    const stopListening = track(
      events().onMemoryCheckProgress((progress) => {
        rows = memoryRowsAfter(rows, progress);
        const next = rows;
        setState((current) =>
          current.kind === 'running'
            ? {
                kind: 'running',
                rows: next,
                progress:
                  progress.event === 'case'
                    ? { done: progress.done, of: progress.of }
                    : current.progress,
              }
            : current,
        );
      }),
    );
    let result: MemoryCheckResult;
    try {
      result = await commands.runMemoryCheck();
    } finally {
      stopListening();
    }
    // A run that did not finish leaves no row waiting: rows it never scored are not shown.
    setState({
      kind: 'ended',
      result,
      rows: result.checks,
    });
  };

  const rows = state.kind === 'idle' ? [] : state.rows;
  return (
    <Section
      titleId="memory-check-title"
      card
      title={t('MemoryCheck.Title')}
      description={t('MemoryCheck.Description')}
      actions={
        <>
          <Button
            id="memory-check-run"
            icon={<Play />}
            type="button"
            variant="secondary"
            loading={running}
            disabled={running || !connected}
            onClick={() => void run()}
          >
            {t('MemoryCheck.Run')}
          </Button>
          {running && (
            <Button
              id="memory-check-cancel"
              icon={<X />}
              type="button"
              variant="secondary"
              onClick={() => void commands.cancelMemoryCheck()}
            >
              {t('MemoryCheck.Cancel')}
            </Button>
          )}
        </>
      }
      after={
        <div
          id="memory-check"
          data-state={state.kind === 'ended' ? state.result.result : state.kind}
        >
          {!connected && (
            <Text id="memory-check-note" tone="muted" className={styles.detail}>
              {t('MemoryCheck.NotConnected')}
            </Text>
          )}
          {connected && state.kind === 'idle' && (
            <Text id="memory-check-note" tone="muted" className={styles.detail}>
              {t('MemoryCheck.NothingRun')}
            </Text>
          )}
          {state.kind === 'running' && (
            <Text id="memory-check-note" tone="muted" className={styles.detail}>
              {state.progress === null
                ? t('MemoryCheck.Starting')
                : t('MemoryCheck.Progress', state.progress)}
            </Text>
          )}
          {rows.length > 0 && (
            <ul
              id="memory-check-rows"
              className={styles.checks}
              aria-label={t('MemoryCheck.Label')}
            >
              {rows.map((row) => (
                <MemoryRow key={row.name} row={row} />
              ))}
            </ul>
          )}
          {state.kind === 'ended' && <MemoryOutcome result={state.result} />}
        </div>
      }
    />
  );
}

function MemoryRow({ row }: { readonly row: MemoryCheckRow }): ReactNode {
  const tone = row.good === null ? 'running' : row.good ? 'works' : 'failed';
  return (
    <li className={styles.check} data-check={row.name} data-state={tone}>
      <span className={styles.checkIcon} aria-hidden="true">
        {tone === 'running' && <Spinner compact role="presentation" aria-label={undefined} />}
        {tone === 'works' && <CircleCheck className={styles.checkWorks} />}
        {tone === 'failed' && <CircleX className={styles.checkFailed} />}
      </span>
      <span className={styles.checkText}>
        <span className={styles.checkName}>{capitalised(row.name)}</span>
        {t('MemoryCheck.Separator')}
        {tone === 'running'
          ? t('MemoryCheck.Running')
          : row.good === true
            ? t('MemoryCheck.Good')
            : t('MemoryCheck.NotGood')}
      </span>
    </li>
  );
}

function MemoryOutcome({ result }: { readonly result: MemoryCheckResult }): ReactNode {
  switch (result.result) {
    case 'finished':
      return (
        <Alert
          id="memory-check-outcome"
          className={styles.outcome}
          variant={result.good ? 'default' : 'destructive'}
          role={result.good ? 'status' : 'alert'}
        >
          {result.good ? t('MemoryCheck.VerdictGood') : t('MemoryCheck.VerdictNotGood')}{' '}
          {result.noVerdict > 0 && `${t('MemoryCheck.NoVerdict', { count: result.noVerdict })} `}
          {t('MemoryCheck.Tokens', {
            tokensIn: count(result.tokensIn),
            tokensOut: count(result.tokensOut),
          })}
        </Alert>
      );
    case 'failed':
      return (
        <Alert
          id="memory-check-outcome"
          className={styles.outcome}
          variant="destructive"
          role="alert"
        >
          {t('MemoryCheck.Failed', { reason: result.error })}
        </Alert>
      );
    case 'cancelled':
      return (
        <Alert id="memory-check-outcome" className={styles.outcome} role="status">
          {t('MemoryCheck.Cancelled')}
        </Alert>
      );
  }
}
