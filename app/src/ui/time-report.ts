import type { CommonActivity } from '../dashboard-protocol';
import { activityGroups, percent, spentRows, trackerTime } from './time-tracker';
import type { ActivityGroup, SpentRow, Task } from './time-tracker';

/** The activity the agent gives the time of an urgent request. */
export const urgentActivity = 'Urgent request';
/** The activity of a meeting, or of an uploaded transcript. */
export const meetingsActivity = 'Meetings';

/** One line of the lists of a report: a piece of work and its time. */
export interface ReportLine {
  readonly name: string;
  readonly project: string;
  readonly activity: string;
  readonly minutes: number;
}

/** A part of the report that lists work: the time it adds up to and its lines. */
export interface ReportPart {
  readonly minutes: number;
  readonly lines: readonly ReportLine[];
}

/** What a PM sends the lead for a day or a week. */
export interface Report {
  /** `2026-11-23` for a day, `2026-11-23 to 2026-11-29` for several. */
  readonly period: string;
  readonly totalMinutes: number;
  readonly byActivity: readonly SpentRow[];
  readonly byProject: readonly SpentRow[];
  /** The work that is not an urgent request, longest first. */
  readonly tasks: ReportPart;
  readonly activities: readonly ActivityGroup[];
  readonly urgent: ReportPart;
  readonly meetings: ReportPart;
  /** All the work with no ticket, an urgent request or a meeting included, as the page counts it. */
  readonly unassigned: ReportPart;
}

/** What the PM chose to put in the report. */
export interface ReportOptions {
  /** Name each urgent request by its title; off, a request is "Urgent request 1" and so on. */
  readonly requestTitles: boolean;
}

const sum = (tasks: readonly Task[]): number =>
  tasks.reduce((total, task) => total + task.minutes, 0);

const part = (tasks: readonly Task[], name = (task: Task): string => task.name): ReportPart => ({
  minutes: sum(tasks),
  lines: tasks.map((task) => ({
    name: name(task),
    project: task.project,
    activity: task.activity,
    minutes: task.minutes,
  })),
});

/**
 * The report of the `days` (their labels, `2026-11-23`) from the tasks the page counted. It is
 * made of the tasks alone: each has a name, a project, an activity, a ticket and a time, and
 * nothing of the screen-time source (the apps and sites in use), so no personal activity reaches
 * it, and no code here copies message text into it. A task's name is a short label (cut to 80
 * characters) the setup assistant wrote from the work, a fixed name for an upload, or, for an
 * urgent request, the title given with the request (the chat's model fills it in, so it may echo
 * a message); the title goes in only when asked for.
 */
export function buildReport(
  tasks: readonly Task[],
  activities: readonly CommonActivity[],
  days: readonly string[],
  options: ReportOptions,
): Report {
  const urgent = tasks.filter((task) => task.activity === urgentActivity);
  // A request is named the same wherever it is listed, so its title can not leak by another part.
  const label = (task: Task): string => {
    const at = urgent.indexOf(task);
    return at < 0 || options.requestTitles ? task.name : `${urgentActivity} ${at + 1}`;
  };
  const first = days[0] ?? '';
  const last = days.at(-1) ?? first;
  return {
    period: first === last ? first : `${first} to ${last}`,
    totalMinutes: sum(tasks),
    byActivity: spentRows(tasks, 'activity'),
    byProject: spentRows(tasks, 'project'),
    tasks: part(
      tasks.filter((task) => task.activity !== urgentActivity),
      label,
    ),
    activities: activityGroups(tasks, activities),
    urgent: part(urgent, label),
    meetings: part(
      tasks.filter((task) => task.activity === meetingsActivity),
      label,
    ),
    unassigned: part(
      tasks.filter((task) => task.ticket === ''),
      label,
    ),
  };
}

/** The name of the file of a report. */
export function reportName(days: readonly string[]): string {
  const first = days[0] ?? '';
  const last = days.at(-1) ?? first;
  return `time-tracker-report-${first === last ? first : `${first}-to-${last}`}.md`;
}

/** The text as plain words in a Markdown line or table cell: nothing in it draws as markup. */
export function plain(text: string): string {
  return text
    .replace(/\s+/g, ' ')
    .replace(/[\\`*_[\]<>|~]/g, (mark) => `\\${mark}`)
    .trim();
}

const share = (minutes: number, total: number): string => `${percent(minutes, total)}%`;

function table(head: readonly string[], rows: readonly (readonly string[])[]): string[] {
  return [
    `| ${head.join(' | ')} |`,
    `| ${head.map(() => '---').join(' | ')} |`,
    ...rows.map((row) => `| ${row.map(plain).join(' | ')} |`),
    '',
  ];
}

function listing(title: string, listed: ReportPart): string[] {
  return [
    `## ${title}: ${trackerTime(listed.minutes)}`,
    '',
    ...(listed.lines.length === 0
      ? ['None.', '']
      : table(
          ['Work', 'Project', 'Activity', 'Time'],
          listed.lines.map((row) => [
            row.name,
            row.project,
            row.activity,
            trackerTime(row.minutes),
          ]),
        )),
  ];
}

/**
 * The report as a Markdown file. Every name in it is written as plain words (see {@link plain}):
 * no tags, images, links or markup syntax come out of a name, though a viewer that links bare
 * addresses may still link one. Like the CSV export, its
 * headings are in English whatever the app's language.
 */
export function reportMarkdown(report: Report): string {
  const { totalMinutes: total } = report;
  const by = (rows: readonly SpentRow[]): string[] =>
    table(
      ['Name', 'Time', 'Share'],
      rows.map((row) => [row.name, trackerTime(row.minutes), share(row.minutes, total)]),
    );
  return [
    `# Time report, ${report.period}`,
    '',
    `Total: ${trackerTime(total)}`,
    '',
    '## Time by activity',
    '',
    ...by(report.byActivity),
    '## Time by project',
    '',
    ...by(report.byProject),
    ...listing('Tasks', report.tasks),
    '## Activities',
    '',
    ...report.activities.flatMap((group) => [
      `### ${plain(group.name)} (target: ${plain(group.frequency)})`,
      '',
      ...table(
        ['Activity', 'Occurrences', 'Time'],
        group.rows.map((row) => [
          row.name,
          String(row.occurrences),
          row.occurrences === 0 ? 'Not recorded' : trackerTime(row.minutes),
        ]),
      ),
    ]),
    ...listing('Urgent requests', report.urgent),
    ...listing('Meetings', report.meetings),
    ...listing('Unassigned time (no ticket)', report.unassigned),
  ].join('\n');
}
