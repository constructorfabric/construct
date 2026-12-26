import type { QueryClient } from '@tanstack/react-query';
import { dashboardDocument, numbersOptions } from './queries/dashboard';
import { currentClient } from './queries/client';
import type { TaskRow } from '../dashboard-protocol';
import { addDays } from 'date-fns';
import { mondayOf, weekBounds } from './dashboard-period';
import { tasksOf, trackerBlock } from './time-tracker';

/**
 * The projects, activities and products the Time tracker counted last week and this week (the
 * weeks of its Week view), each name as it writes it. "No project" is a name like any other;
 * "Not classified" is no activity, so Memory does not list it.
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
  /** Over last week and this week. */
  readonly minutes: number;
  /** Of `minutes`, those of this week. */
  readonly thisWeek: number;
  readonly unclear: boolean;
}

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
export function trackedOf(
  tasks: readonly (TaskRow & { readonly minutes?: number; readonly thisWeek?: number })[],
): Tracked {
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
      thisWeek: task.thisWeek ?? 0,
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

type Counted = TaskRow & { readonly minutes: number };

/**
 * The tasks of both weeks, a task counted in both once, with its time of both and of this week.
 */
export function bothWeeks(
  last: readonly Counted[],
  current: readonly Counted[],
): (Counted & { readonly thisWeek: number })[] {
  const key = (task: Counted): string =>
    JSON.stringify([
      task.name,
      task.project,
      task.activity,
      task.product,
      task.ticket,
      task.unclear,
    ]);
  const tasks = new Map<string, Counted & { thisWeek: number }>();
  for (const task of last) {
    const known = tasks.get(key(task));
    tasks.set(key(task), { ...task, minutes: (known?.minutes ?? 0) + task.minutes, thisWeek: 0 });
  }
  for (const task of current) {
    const known = tasks.get(key(task));
    tasks.set(key(task), {
      ...task,
      minutes: (known?.minutes ?? 0) + task.minutes,
      thisWeek: (known?.thisWeek ?? 0) + task.minutes,
    });
  }
  return [...tasks.values()];
}

/**
 * What the Time tracker counts last week and this week, the weeks of `now` and the one before it as
 * its Week view pages them, so that each week's time is the one that view shows: its block of tasks
 * over each week. They are always the latest weeks, whatever the page is paged to, so that Memory
 * says what is being worked on now.
 */
export async function readTracked(now: Date, client: QueryClient): Promise<TrackerRead> {
  try {
    const reply = await client.fetchQuery(dashboardDocument);
    if (!currentClient(client)) return { kind: 'none' };
    const widget = reply.document === null ? undefined : trackerBlock(reply.document);
    if (widget === undefined) {
      return { kind: 'none' };
    }
    const [last, current] = await Promise.all(
      [weekBounds(addDays(mondayOf(now), -7)), weekBounds(now)].map((days) =>
        client.fetchQuery(numbersOptions({ days, widget: widget.id }, reply.document)),
      ),
    );
    if (last === undefined || !last.ok) {
      return { kind: 'failed', reason: last?.ok === false ? last.error : 'no answer' };
    }
    if (current === undefined || !current.ok) {
      return { kind: 'failed', reason: current?.ok === false ? current.error : 'no answer' };
    }
    return {
      kind: 'tracked',
      tracked: trackedOf(
        bothWeeks(
          tasksOf(last.groups, last.totalMinutes),
          tasksOf(current.groups, current.totalMinutes),
        ),
      ),
    };
  } catch (error) {
    return { kind: 'failed', reason: error instanceof Error ? error.message : String(error) };
  }
}
