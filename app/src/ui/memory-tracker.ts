import type { TaskRow } from '../dashboard-protocol';
import { periodDays } from './dashboard-period';
import { tasksOf, trackerBlock } from './time-tracker';

/**
 * The projects and the activities the Time tracker counted in the current week, under its own
 * names, each name as the Time tracker writes it. "No project", which the agent gives to work it
 * cannot place, is a name like any other: the Time tracker counts it. "Not classified" is no
 * activity, so Memory does not list it.
 */
export interface Tracked {
  readonly projects: readonly string[];
  readonly activities: readonly string[];
}

/** The name the agent gives to work it cannot place in an activity. */
const NOT_CLASSIFIED = 'Not classified';

/** How a profile entry is matched to a name of the Time tracker: the same letters, in any case. */
export function sameName(name: string): string {
  return name.trim().toLocaleLowerCase();
}

function namesOf(names: readonly string[]): string[] {
  return [...new Set(names.filter((name) => name !== ''))].sort((first, second) =>
    first.localeCompare(second),
  );
}

/** The projects and activities of the tasks, each name once, exactly as the tasks have it. */
export function trackedOf(tasks: readonly TaskRow[]): Tracked {
  return {
    projects: namesOf(tasks.map((task) => task.project)),
    activities: namesOf(tasks.map((task) => task.activity)).filter(
      (name) => name !== NOT_CLASSIFIED,
    ),
  };
}

/**
 * What a read of the Time tracker came to: it counted (`tracked`), the page has no block of tasks
 * to count (`none`: Memory then stands on the profile alone), or the agent could not say
 * (`failed`: the last good answer stands, and the next look asks again).
 */
export type TrackerRead =
  | { readonly kind: 'tracked'; readonly tracked: Tracked }
  | { readonly kind: 'none' }
  | { readonly kind: 'failed'; readonly reason: string };

/**
 * What the Time tracker counts in the week of `now`: its block of tasks over the seven days of the
 * week, as the page asks for them. The week is always the current one, whatever the page is paged
 * to, so that Memory says what is being worked on now.
 */
export async function readTracked(now: Date): Promise<TrackerRead> {
  try {
    const reply = await window.constructAgent.getDashboardDocument();
    if (!reply.ok) {
      return { kind: 'failed', reason: reply.error };
    }
    const widget = reply.document === null ? undefined : trackerBlock(reply.document);
    if (widget === undefined) {
      return { kind: 'none' };
    }
    const numbers = await window.constructAgent.getDashboardNumbers({
      days: periodDays('this_week', now),
      widget: widget.id,
    });
    return numbers.ok
      ? { kind: 'tracked', tracked: trackedOf(tasksOf(numbers.groups, numbers.totalMinutes)) }
      : { kind: 'failed', reason: numbers.error };
  } catch (error) {
    return { kind: 'failed', reason: error instanceof Error ? error.message : String(error) };
  }
}
