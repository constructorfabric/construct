import { addDays, format, isSameDay, startOfDay } from 'date-fns';
import { t } from './translation';

/** When a timed pause ends: today, tomorrow or a later day, its time, and its date. */
export interface ResumeWhen {
  readonly kind: 'today' | 'tomorrow' | 'day';
  /** The time of day, as 15:00. */
  readonly time: string;
  /** The date, as Mon 21 Dec; said only of a later day. */
  readonly date: string;
}

/** When a timed pause ends, as the parts its sentences are made of. */
export function resumeLabel(resumeAt: number, now: Date): ResumeWhen {
  const at = new Date(resumeAt);
  const kind = isSameDay(at, now) ? 'today' : isSameDay(at, addDays(now, 1)) ? 'tomorrow' : 'day';
  return { kind, time: format(at, 'HH:mm'), date: format(at, 'EEE d MMM') };
}

/** The Settings line of a timed pause: "Resumes at 15:00", "Resumes tomorrow at 00:00", … */
export function resumesAt(resumeAt: number, now: Date): string {
  const { kind, time, date } = resumeLabel(resumeAt, now);
  return t(`Resume.At.${kind}`, { time, date });
}

/** The menu's state line of a timed pause: "Collection paused until 15:00", … */
export function pausedUntil(resumeAt: number, now: Date): string {
  const { kind, time, date } = resumeLabel(resumeAt, now);
  return t(`Tray.State.pausedUntil.${kind}`, { time, date });
}

/** The next local midnight after `now`, in ms since the epoch. */
export function nextMidnight(now: Date): number {
  return startOfDay(addDays(now, 1)).getTime();
}

/** How long a resume may be refused before the reason is shown: a first refusal often passes. */
const refusalGraceMs = 60_000;

/** The reason a resume was refused, once it has been over a minute past its time; else `null`. */
export function resumeReason(resumeAt: number, now: Date, refused: string | null): string | null {
  return refused !== null && now.getTime() - resumeAt > refusalGraceMs ? refused : null;
}
