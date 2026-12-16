import type { GroupMinutes } from './dashboard-protocol';
import type { DashboardHandlers } from './dashboard-calls';
import { periodDays } from './ui/dashboard-period';
import { tasksOf, trackerBlock } from './ui/time-tracker';

/** The minutes the tasks of a block of the Time tracker add up to: the number My tracker shows. */
export function trackedTotal(groups: readonly GroupMinutes[], totalMinutes: number): number {
  return tasksOf(groups, totalMinutes).reduce((sum, task) => sum + task.minutes, 0);
}

/**
 * The minutes tracked today, counted as My tracker counts them; null when there is no block of
 * the Time tracker, the agent cannot answer, or it is still reading the history.
 */
export async function todayTracked(
  dashboard: Pick<DashboardHandlers, 'document' | 'numbers'>,
  now: Date,
): Promise<number | null> {
  const read = await dashboard.document();
  if (!read.ok || read.document === null) {
    return null;
  }
  const widget = trackerBlock(read.document);
  if (widget === undefined) {
    return null;
  }
  const numbers = await dashboard.numbers({ days: periodDays('today', now), widget: widget.id });
  return numbers.ok ? trackedTotal(numbers.groups, numbers.totalMinutes) : null;
}
