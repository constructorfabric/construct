import { Badge, Button, Spinner } from '@gears-frontx/ui-kit';
import { Clock } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { format } from 'date-fns';
import { LOG_TIME_OPTION, timeCardOf } from '../suggestions-protocol';
import type { Suggestion, SuggestionGroup } from '../suggestions-protocol';
import { t } from '../translation';
import styles from './log-my-time.module.css';

/** How often the button asks where the suggestion stands: as often as the Suggestions page does. */
const pollMs = 5000;

/** The date of the period the suggestion covers, as the agent froze it: `8 Dec 00:00`. */
function sinceText(suggestion: Suggestion): string | null {
  const at = new Date(suggestion.since ?? '');
  return Number.isNaN(at.getTime()) ? null : format(at, 'd MMM HH:mm');
}

/** The first line of a report, without its mark-up: what the row says of what was done. */
function firstLine(report: string): string {
  const line = report
    .split('\n')
    .map((part) =>
      part
        .replace(/[*`#>]/g, '')
        .replace(/^\s*[-•]\s*/, '')
        .trim(),
    )
    .find((part) => part !== '');
  return line ?? '';
}

/**
 * The Log my time button of the Time tracker. It is a shortcut to the suggestion of that name: it
 * has the agent make the suggestion when there is time on tickets to log, and runs it. The state it
 * shows is the suggestion's own, read from the agent: running while the run goes, done with what the
 * run says it logged, and a line of why when there is nothing to log.
 */
export function LogMyTime(): ReactNode {
  const [card, setCard] = useState<{
    readonly suggestion: Suggestion;
    readonly group: SuggestionGroup;
  } | null>(null);
  const [pressing, setPressing] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const alive = useRef(true);
  const read = useCallback(async (): Promise<void> => {
    try {
      const result = await window.constructAgent.getSuggestions();
      if (alive.current && result.ok) {
        setCard(timeCardOf(result.suggestions));
      }
    } catch {
      // The next read tries again; the button keeps what it shows.
    }
  }, []);
  useEffect(() => {
    alive.current = true;
    void read();
    const timer = setInterval(() => void read(), pollMs);
    return () => {
      alive.current = false;
      clearInterval(timer);
    };
  }, [read]);
  const press = async (): Promise<void> => {
    setPressing(true);
    setNote(null);
    try {
      const made = await window.constructAgent.makeTimeCard();
      if (!made.ok) {
        setNote(made.error);
        return;
      }
      await read();
      if (!made.running) {
        // The answer comes when the run has ended, which takes as long as the work does.
        const run = await window.constructAgent.chooseSuggestion(made.id, LOG_TIME_OPTION);
        if (!run.ok && alive.current) {
          setNote(run.error);
        }
      }
    } catch {
      setNote(t('TimeTracker.LogMyTime.Unreachable'));
    } finally {
      if (alive.current) {
        setPressing(false);
        await read();
      }
    }
  };
  const group = card?.group ?? null;
  const running = pressing || group === 'running';
  const run = card?.suggestion.run ?? null;
  const failed = group === 'new' && run?.status === 'failed' ? run.message : null;
  const since = card !== null && group !== 'done' ? sinceText(card.suggestion) : null;
  const state = running ? 'running' : failed !== null ? 'failed' : (group ?? 'idle');
  return (
    <div className={styles.logMyTime} data-log-state={state}>
      <Button
        id="log-my-time"
        variant="outline"
        size="sm"
        title={t('TimeTracker.LogMyTime.Hint')}
        icon={running ? <Spinner aria-hidden="true" role="presentation" /> : <Clock />}
        disabled={running}
        onClick={() => void press()}
      >
        {running ? t('TimeTracker.LogMyTime.Running') : t('TimeTracker.LogMyTime')}
      </Button>
      {note !== null ? (
        <span className={styles.status} data-log-note role="status">
          <span className={styles.line} title={note}>
            {note}
          </span>
        </span>
      ) : failed !== null ? (
        <span className={styles.status} data-log-problem>
          <Badge variant="warning" dot>
            {t('TimeTracker.LogMyTime.Problem')}
          </Badge>
          <span className={styles.line} title={failed}>
            {failed}
          </span>
        </span>
      ) : group === 'done' && card !== null && !running ? (
        <span className={styles.status} data-log-done>
          <Badge variant="success" dot>
            {t('TimeTracker.LogMyTime.Done')}
          </Badge>
          <span className={styles.line} title={run?.message}>
            {firstLine(run?.message ?? '')}
          </span>
        </span>
      ) : (
        since !== null && (
          <span className={styles.status} data-log-since>
            {t('TimeTracker.LogMyTime.Since', { date: since })}
          </span>
        )
      )}
    </div>
  );
}
