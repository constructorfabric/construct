import { addDays, differenceInCalendarDays, format, startOfDay } from 'date-fns';
import type {
  CommonActivity,
  DashboardDocument,
  GroupMinutes,
  Period,
  TaskRow,
  Widget,
} from '../dashboard-protocol';
import { t } from '../translation';
import { mondayOf } from './dashboard-period';

/** Whether the page counts a day or a week: the Day / Week switch of the Time tracker. */
export type TrackerView = 'day' | 'week';

/** The ways the time spent is added up. */
export type SpentBy =
  | 'project'
  | 'activity'
  | 'ticket'
  | 'task'
  | 'incoming'
  | 'meeting'
  | 'epic'
  | 'story';

export const spentByValues: readonly SpentBy[] = [
  'project',
  'activity',
  'ticket',
  'task',
  'incoming',
  'meeting',
  'epic',
  'story',
];

/** The groupings the page offers as tabs, as in the design; another one shows only while the block is grouped by it. */
export const shownBy: readonly SpentBy[] = ['project', 'activity', 'ticket'];

/**
 * The tabs of Time spent: the design's three, and the grouping the block is written with (`named`)
 * or the one the person has chosen, which another tab does not take away: the person can always
 * come back to the grouping the block opened on.
 */
export function spentTabs(named: SpentBy, chosen: SpentBy): SpentBy[] {
  return spentByValues.filter((one) => shownBy.includes(one) || one === named || one === chosen);
}

/** The groupings whose rows hold the time that belongs to none of them as one `Unassigned` row. */
export const unassignedBy: readonly SpentBy[] = ['incoming', 'meeting', 'epic', 'story'];

/** The agent's group key of that time, which an unassigned row opens by. */
export const unassigned = 'Unassigned';

/** The activity of the work on an urgent request, the page's incoming tasks. */
const incomingActivity = 'Urgent request';

/** The activity of the work in meetings. */
const meetingActivity = 'Meetings';

/** A task of the page: the agent's row with its time in whole minutes. */
export interface Task extends TaskRow {
  readonly key: string;
  readonly minutes: number;
  /** How many sessions the task was counted from. */
  readonly sessions: number;
}

/** One row of the time spent. */
export interface SpentRow {
  /** The agent's group key, which the row opens by. */
  readonly name: string;
  /** What the row shows: the key, except for a task, which shows its name. */
  readonly label: string;
  readonly minutes: number;
  /** How many tasks the row adds up. */
  readonly tasks: number;
  /** The project of the first task, which a ticket row names under it. */
  readonly project: string;
  /**
   * For a ticket row, the link of the ticket in its tracker that its tasks have; empty when none
   * has one, and when they have two: one row never opens two trackers' tickets.
   */
  readonly ticketUrl: string;
  /** The row's share of all the rows in whole percent; the shares of the rows add up to 100. */
  readonly share: number;
}

export function taskPlaces(task: Pick<TaskRow, 'product' | 'project'>): string[] {
  const same = task.product.trim().toLocaleLowerCase() === task.project.trim().toLocaleLowerCase();
  return task.product === '' || same ? [task.project] : [task.product, task.project];
}

/** The agent's group key of the time with no ticket, which a by-ticket row opens by. */
export const noTicket = 'No ticket';

export function isTrackerWidget(widget: Widget): boolean {
  return widget.kind === 'time_spent' || widget.kind === 'task_list';
}

/**
 * Where the recommendations stand among the widgets of the Time tracker, as the design has them
 * between Time spent and Tasks, whatever else the page holds: before the first Tasks, else after
 * the last Time spent, else on top. The widgets that start above that row are `above`; the rest
 * are `below`, moved up so that they start from the top of their own grid.
 */
export function splitAtRecommendations(widgets: readonly Widget[]): {
  readonly above: Widget[];
  readonly below: Widget[];
} {
  const tasks = widgets
    .filter(({ kind }) => kind === 'task_list')
    .map(({ position }) => position.row);
  const spent = widgets
    .filter(({ kind }) => kind === 'time_spent')
    .map(({ position }) => position.row + position.height);
  const row = tasks.length > 0 ? Math.min(...tasks) : spent.length > 0 ? Math.max(...spent) : 0;
  const above = widgets.filter(({ position }) => position.row < row);
  const below = widgets.filter(({ position }) => position.row >= row);
  const top = Math.min(...below.map(({ position }) => position.row));
  return {
    above,
    below: below.map((widget) => ({
      ...widget,
      position: { ...widget.position, row: widget.position.row - top },
    })),
  };
}

/** Whether the document has a block of the Time tracker, which the page then draws as one. */
export function hasTracker(document: DashboardDocument | null): boolean {
  return document?.widgets.some(isTrackerWidget) === true;
}

/** The block of the document that lists the tasks: the one the exports and Memory count from. */
export function trackerBlock(document: DashboardDocument): Widget | undefined {
  return (
    document.widgets.find((one) => one.kind === 'task_list') ??
    document.widgets.find((one) => one.kind === 'time_spent')
  );
}

/** The period of a block of the Time tracker: its own, else the one the Day / Week switch names. */
export function trackerPeriod(widget: Widget, view: TrackerView): Period {
  return widget.period ?? (view === 'day' ? 'today' : 'this_week');
}

/**
 * The time of each task in whole minutes, so that the rows add up to the total shown. The
 * agent's minutes are fractions; each task gets its whole minutes and the minutes left over to
 * make the total go to the tasks with the largest fractions.
 */
export function tasksOf(groups: readonly GroupMinutes[], total: number): Task[] {
  const tasks = groups.flatMap((group) =>
    group.task === undefined
      ? []
      : [{ ...group.task, key: group.key, minutes: group.minutes, sessions: group.sessions }],
  );
  const floors = tasks.map((task) => Math.floor(task.minutes));
  let left = Math.round(total) - floors.reduce((sum, minutes) => sum + minutes, 0);
  const order = tasks
    .map((task, index) => ({ index, fraction: task.minutes - Math.floor(task.minutes) }))
    .sort((a, b) => b.fraction - a.fraction || a.index - b.index);
  for (const { index } of order) {
    if (left <= 0) {
      break;
    }
    floors[index] = (floors[index] ?? 0) + 1;
    left -= 1;
  }
  return tasks
    .map((task, index) => ({ ...task, minutes: floors[index] ?? 0 }))
    .filter((task) => task.minutes > 0)
    .sort((a, b) => b.minutes - a.minutes || a.name.localeCompare(b.name));
}

function nameOf(task: Task, by: SpentBy): string {
  switch (by) {
    case 'task':
      // The agent's key of a task: its name, product and ticket.
      return `${task.name} · ${task.product === '' ? 'No product' : task.product} · ${task.ticket === '' ? noTicket : task.ticket}`;
    case 'incoming':
      return task.activity === incomingActivity ? task.name : unassigned;
    case 'meeting':
      return task.activity === meetingActivity ? task.name : unassigned;
    case 'epic':
      return task.epic === '' ? unassigned : task.epic;
    case 'story':
      return task.story === '' ? unassigned : task.story;
    case 'project':
      return task.project;
    case 'activity':
      return task.activity;
    case 'ticket':
      return task.ticket === '' ? noTicket : task.ticket;
  }
}

/** The key of the row that goes last for a grouping: the time with no ticket, or with no such thing. */
function lastRow(by: SpentBy): string | null {
  return by === 'ticket' ? noTicket : unassignedBy.includes(by) ? unassigned : null;
}

/**
 * The tasks added up by project, activity, ticket, task, incoming task, meeting, epic or story,
 * the longest first, and the time with no ticket or no such thing last. Every row is made of
 * tasks, so the rows add up to the total.
 */
export function spentRows(tasks: readonly Task[], by: SpentBy): SpentRow[] {
  const rows = new Map<
    string,
    { label: string; minutes: number; tasks: number; project: string; ticketUrl: string }
  >();
  const addresses = new Map<string, Set<string>>();
  for (const task of tasks) {
    const name = nameOf(task, by);
    const row = rows.get(name) ?? {
      label: by === 'task' ? task.name : name,
      minutes: 0,
      tasks: 0,
      project: task.project,
      ticketUrl: '',
    };
    if (by === 'ticket' && task.ticketUrl !== '') {
      addresses.set(name, (addresses.get(name) ?? new Set<string>()).add(task.ticketUrl));
    }
    row.minutes += task.minutes;
    row.tasks += 1;
    rows.set(name, row);
  }
  const last = lastRow(by);
  const sorted = [...rows]
    .map(([name, row]) => {
      const urls = [...(addresses.get(name) ?? [])];
      return { name, ...row, ticketUrl: urls.length === 1 ? (urls[0] ?? '') : '' };
    })
    .sort(
      (a, b) =>
        Number(a.name === last) - Number(b.name === last) ||
        b.minutes - a.minutes ||
        a.name.localeCompare(b.name),
    );
  const all = shares(sorted.map((row) => row.minutes));
  return sorted.map((row, index) => ({ ...row, share: all[index] ?? 0 }));
}

/**
 * The share of each part of a whole in whole percent, adding up to 100: each share is rounded
 * down, and the points left go to the parts that lost the most, as the phone counts them.
 */
export function shares(parts: readonly number[]): number[] {
  const whole = parts.reduce((sum, part) => sum + part, 0);
  if (whole <= 0) {
    return parts.map(() => 0);
  }
  const exact = parts.map((part) => (part / whole) * 100);
  const floors = exact.map((share) => Math.floor(share));
  let left = 100 - floors.reduce((sum, share) => sum + share, 0);
  const order = exact
    .map((share, index) => ({ index, fraction: share - Math.floor(share) }))
    .sort((a, b) => b.fraction - a.fraction || a.index - b.index);
  for (const { index } of order) {
    if (left <= 0) {
      break;
    }
    floors[index] = (floors[index] ?? 0) + 1;
    left -= 1;
  }
  return floors;
}

/** The colours of the bar of Time spent, from the kit's chart tokens, one for each row in turn. */
const segmentColours = [
  'var(--chart-category-blue)',
  'var(--chart-category-teal)',
  'var(--chart-4)',
  'var(--chart-category-purple)',
  'var(--chart-category-brown)',
  'var(--chart-1)',
  'var(--chart-2)',
] as const;

/**
 * The colour of the row at `index` of Time spent, in the bar and in the legend. The time that
 * belongs to no ticket, task or epic is no colour of the series: it is the neutral one.
 */
export function segmentColour(index: number, row: SpentRow, by: SpentBy): string {
  return row.name === lastRow(by)
    ? 'var(--border-strong)'
    : (segmentColours[index % segmentColours.length] ?? 'var(--border-strong)');
}

/** A share of the whole, in whole percent; none of nothing. */
export function percent(part: number, whole: number): number {
  return whole === 0 ? 0 : Math.round((part / whole) * 100);
}

/** `9 h 30 min`, `4 h`, `45 min`: time as the Time tracker shows it. */
export function trackerTime(minutes: number): string {
  if (minutes < 60) {
    return t('TimeTracker.Minutes', { minutes });
  }
  const rest = minutes % 60;
  return rest === 0
    ? t('TimeTracker.Hours', { hours: Math.floor(minutes / 60) })
    : t('TimeTracker.HoursMinutes', { hours: Math.floor(minutes / 60), minutes: rest });
}

/** `3 occurrences`, `1 occurrence`: how many sessions an activity was recorded from. */
export function occurrenceText(count: number): string {
  return t(
    count === 1
      ? 'TimeTracker.Activities.Occurrence.One'
      : 'TimeTracker.Activities.Occurrence.Many',
    { count },
  );
}

/** The tasks that pass the filters of the list; an empty filter lets all through. */
export function filterTasks(tasks: readonly Task[], project: string, activity: string): Task[] {
  return tasks.filter(
    (task) =>
      (project === '' || task.project === project) &&
      (activity === '' || task.activity === activity),
  );
}

/** The names a filter can pick, in alphabetical order. */
export function distinct(tasks: readonly Task[], by: 'project' | 'activity'): string[] {
  return [...new Set(tasks.map((task) => task[by]))].sort((a, b) => a.localeCompare(b));
}

/** The days the page names: one day, or a Monday to Sunday week, from the day it stands on. */
export function trackerRange(day: Date, view: TrackerView): readonly [Date, Date] {
  if (view === 'day') {
    return [day, day];
  }
  const monday = mondayOf(day);
  return [monday, addDays(monday, 6)];
}

const iso = (date: Date): string => format(date, 'yyyy-MM-dd');

/** `2026-11-23` for a day, `2026-11-23 to 2026-11-29` for a week. */
export function periodText(day: Date, view: TrackerView): string {
  const [from, to] = trackerRange(day, view);
  return view === 'day' ? iso(from) : `${iso(from)} to ${iso(to)}`;
}

/** The name of the file a period is exported to. */
export function csvName(day: Date, view: TrackerView): string {
  return `time-tracker-${view}-${iso(trackerRange(day, view)[0])}.csv`;
}

const hours = (minutes: number): string => (minutes / 60).toFixed(2);

/**
 * One cell of the file. A text that starts like a formula would run when the file is opened in a
 * spreadsheet, and the texts are those of tracked work, so it gets a quote in front.
 */
function cell(value: string): string {
  const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
  return /[",\n\r]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

/**
 * The period as a CSV file for a manager: one row for each task, the total, and the totals by
 * project and by activity type. The byte-order mark makes Excel read it as UTF-8.
 */
export function tasksCsv(tasks: readonly Task[], day: Date, view: TrackerView): string {
  const period = periodText(day, view);
  const total = tasks.reduce((sum, task) => sum + task.minutes, 0);
  const rows: string[][] = [
    ['Period', 'Project', 'Activity type', 'Task', 'Ticket', 'Hours'],
    ...tasks.map((task) => [
      period,
      task.project,
      task.activity,
      task.name,
      task.ticket,
      hours(task.minutes),
    ]),
    [],
    ['Total', '', '', '', '', hours(total)],
  ];
  for (const [title, by] of [
    ['By project', 'project'],
    ['By activity type', 'activity'],
  ] as const) {
    rows.push([], [title, '', '', '', '', 'Hours', 'Share']);
    for (const row of spentRows(tasks, by)) {
      rows.push([row.name, '', '', '', '', hours(row.minutes), `${row.share}%`]);
    }
  }
  return `\u{FEFF}${rows.map((row) => row.map(cell).join(',')).join('\r\n')}`;
}

/** How a period is named in the toolbar: `This week · Nov 23 – Nov 29`, `Yesterday · Tue, Nov 17`. */
export function trackerLabel(day: Date, view: TrackerView, today: Date): string {
  if (view === 'day') {
    const date = format(day, 'EEE, MMM d');
    const apart = differenceInCalendarDays(day, today);
    return apart === 0
      ? t('TimeTracker.Today', { date })
      : apart === -1
        ? t('TimeTracker.Yesterday', { date })
        : date;
  }
  const [from, to] = trackerRange(day, view);
  const range = `${format(from, 'MMM d')} – ${format(to, 'MMM d')}`;
  // Weeks run Monday to Sunday, as `mondayOf` has them.
  const weeks = Math.round(differenceInCalendarDays(mondayOf(day), mondayOf(today)) / 7);
  return weeks === 0
    ? t('TimeTracker.ThisWeek', { range })
    : weeks === -1
      ? t('TimeTracker.LastWeek', { range })
      : range;
}

/** Whether the period the page stands on is the one that has today in it, or is after it. */
export function reachesToday(day: Date, view: TrackerView, today: Date): boolean {
  return view === 'day' ? startOfDay(day) >= startOfDay(today) : mondayOf(day) >= mondayOf(today);
}

/** One activity of the common list with what was recorded for it in the period. */
export interface ActivityRow {
  readonly name: string;
  /** Whole minutes; zero when nothing was recorded. */
  readonly minutes: number;
  /** How many sessions the work came from: a session counts once for each of its tasks. */
  readonly occurrences: number;
  /** True when one of the occurrences is unclear and waits for a review. */
  readonly review: boolean;
  /** The distinct names of the tasks behind the time, the longest first. */
  readonly work: readonly string[];
}

/** The activities of one group of the common list, with the group's frequency. */
export interface ActivityGroup {
  readonly name: string;
  /** The target frequency of the group's work. */
  readonly frequency: string;
  readonly rows: readonly ActivityRow[];
}

/** The common list with the tasks matched to it, in the order of the list. */
export function activityGroups(
  tasks: readonly Task[],
  activities: readonly CommonActivity[],
): ActivityGroup[] {
  const groups = new Map<string, { head: CommonActivity; rows: ActivityRow[] }>();
  for (const activity of activities) {
    const own = tasks.filter((task) => task.activity === activity.name);
    const group = groups.get(activity.group) ?? { head: activity, rows: [] };
    group.rows.push({
      name: activity.name,
      minutes: own.reduce((sum, task) => sum + task.minutes, 0),
      occurrences: own.reduce((sum, task) => sum + task.sessions, 0),
      review: own.some((task) => task.unclear),
      work: [...new Set(own.map((task) => task.name))],
    });
    groups.set(activity.group, group);
  }
  return [...groups.values()].map(({ head, rows }) => ({
    name: head.group,
    frequency: head.frequency,
    rows,
  }));
}

/** The groups with only the activities that have time in the period; a group with none is left out. */
export function groupsWithTime(groups: readonly ActivityGroup[]): ActivityGroup[] {
  return groups
    .map((group) => ({
      ...group,
      rows: group.rows.filter((row) => row.occurrences > 0 || row.minutes > 0),
    }))
    .filter((group) => group.rows.length > 0);
}
