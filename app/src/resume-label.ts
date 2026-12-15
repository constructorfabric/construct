import { addDays, format, isSameDay, startOfDay } from 'date-fns';

/** When a timed pause ends, in words: a time today, "tomorrow at 00:00", or a day and time. */
export function resumeLabel(resumeAt: number, now: Date): string {
  const at = new Date(resumeAt);
  if (isSameDay(at, now)) {
    return format(at, 'HH:mm');
  }
  if (isSameDay(at, addDays(now, 1))) {
    return `tomorrow at ${format(at, 'HH:mm')}`;
  }
  return format(at, "EEE d MMM 'at' HH:mm");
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
