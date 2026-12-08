import { Badge, Button, Spinner } from '@gears-frontx/ui-kit';
import { Clock } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { LOG_TIME_OPTION, timeCardOf } from '../suggestions-protocol';
import type { LogOutcome, Suggestion, SuggestionGroup } from '../suggestions-protocol';
import { t } from '../translation';
import styles from './log-my-time.module.css';

/** How often the button asks where the suggestion stands: as often as the Suggestions page does. */
const pollMs = 5000;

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

/** What the badge of a finished run says: Done, and how much of the list the report says is in. */
function doneText(logged: LogOutcome | undefined): string {
  return logged === undefined || logged === 'all'
    ? t('TimeTracker.LogMyTime.Done')
    : t(`TimeTracker.LogMyTime.Done.${logged}`);
}

interface Card {
  readonly suggestion: Suggestion;
  readonly group: SuggestionGroup;
}

/**
 * The Log my time button of the Time tracker, in a row of its own under the head, with the line
 * of where the suggestion stands beside it. The row is always there, so nothing moves when a line
 * comes. It is a shortcut to the suggestion of that name: it has the agent make the suggestion
 * when there is time on tickets to log, and runs it. The state it shows is the suggestion's own,
 * read from the agent: running while the run goes, done with how much of it the report says is
 * logged and its first line, and a line of why when there is nothing to log. The dates are the
 * suggestion's own words, in the zone the agent made them in.
 */
export function LogMyTime(): ReactNode {
  const [card, setCard] = useState<Card | null>(null);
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
    const again = (): void => void read();
    window.addEventListener('focus', again);
    return () => {
      alive.current = false;
      clearInterval(timer);
      window.removeEventListener('focus', again);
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
  const state = running ? 'running' : failed !== null ? 'failed' : (group ?? 'idle');
  let status: ReactNode = null;
  if (note !== null) {
    status = (
      <span className={styles.line} title={note} data-log-note>
        {note}
      </span>
    );
  } else if (failed !== null) {
    status = (
      <span className={styles.status} data-log-problem>
        <Badge variant="warning" dot>
          {t('TimeTracker.LogMyTime.Problem')}
        </Badge>
        <span className={styles.line} title={failed}>
          {failed}
        </span>
      </span>
    );
  } else if (group === 'done' && !running && card !== null) {
    const complete = card.suggestion.logged === undefined || card.suggestion.logged === 'all';
    status = (
      <span className={styles.status} data-log-done data-log-outcome={card.suggestion.logged}>
        <Badge variant={complete ? 'success' : 'warning'} dot>
          {doneText(card.suggestion.logged)}
        </Badge>
        <span className={styles.line} title={run?.message}>
          {firstLine(run?.message ?? '')}
        </span>
      </span>
    );
  } else if (card !== null) {
    // Ready or running: the suggestion says since when, in its own words.
    status = (
      <span className={styles.line} title={card.suggestion.what} data-log-since>
        {card.suggestion.what}
      </span>
    );
  }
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
      <div className={styles.live} role="status" aria-live="polite" data-log-status>
        {status}
      </div>
    </div>
  );
}
