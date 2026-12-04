import type { TaskRow } from '../dashboard-protocol';
import { lastDays } from './dashboard-period';
import { tasksOf, trackerBlock } from './time-tracker';

/**
 * The projects, the activities and the products the Time tracker counted in its last
 * [`TRACKED_DAYS`] days, under its own names, each name as the Time tracker writes it. "No project", which the agent gives to work it
 * cannot place, is a name like any other: the Time tracker counts it. "Not classified" is no
 * activity, so Memory does not list it.
 */
export interface Tracked {
  readonly projects: readonly string[];
  readonly activities: readonly string[];
  readonly products: readonly string[];
  /** The tasks the names come from, with their time in those days. */
  readonly tasks: readonly TrackedTask[];
}

/** A task the Time tracker counted, as Memory shows it on the page of a project or an activity. */
export interface TrackedTask {
  readonly name: string;
  readonly project: string;
  readonly activity: string;
  /** `''` when the agent placed the task under no product. */
  readonly product: string;
  readonly ticket: string;
  readonly ticketUrl: string;
  readonly minutes: number;
  readonly unclear: boolean;
}

/** How many days, today the last of them, Memory takes from the Time tracker. */
export const TRACKED_DAYS = 14;

/** The name the agent gives to work it cannot place in an activity. */
export const NOT_CLASSIFIED = 'Not classified';

/** How a profile entry is matched to a name of the Time tracker: the same letters, in any case. */
export function sameName(name: string): string {
  return name.trim().toLocaleLowerCase();
}

function namesOf(names: readonly string[]): string[] {
  return [...new Set(names.filter((name) => name !== ''))].sort((first, second) =>
    first.localeCompare(second),
  );
}

/**
 * The projects, activities and products of the tasks, each name once, exactly as the tasks have it, and the
 * tasks themselves; a task without its time counts none.
 */
export function trackedOf(tasks: readonly (TaskRow & { readonly minutes?: number })[]): Tracked {
  return {
    projects: namesOf(tasks.map((task) => task.project)),
    activities: namesOf(tasks.map((task) => task.activity)).filter(
      (name) => name !== NOT_CLASSIFIED,
    ),
    products: namesOf(tasks.map((task) => task.product)),
    tasks: tasks.map((task) => ({
      name: task.name,
      project: task.project,
      activity: task.activity,
      product: task.product,
      ticket: task.ticket,
      ticketUrl: task.ticketUrl,
      minutes: task.minutes ?? 0,
      unclear: task.unclear,
    })),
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
 * What the Time tracker counts in the [`TRACKED_DAYS`] days up to the day of `now`: its block of
 * tasks over those days. They are always the latest ones, whatever the page is paged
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
      days: lastDays(now, TRACKED_DAYS),
      widget: widget.id,
    });
    return numbers.ok
      ? { kind: 'tracked', tracked: trackedOf(tasksOf(numbers.groups, numbers.totalMinutes)) }
      : { kind: 'failed', reason: numbers.error };
  } catch (error) {
    return { kind: 'failed', reason: error instanceof Error ? error.message : String(error) };
  }
}
