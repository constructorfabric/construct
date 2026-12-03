import { describe, expect, it } from 'vitest';
import type {
  CommonActivity,
  DashboardDocument,
  GroupMinutes,
  Period,
  Widget,
} from '../src/dashboard-protocol';
import { buildReport, plain, reportMarkdown, reportName } from '../src/ui/time-report';
import { blockDays, tasksOf } from '../src/ui/time-tracker';

const week = [
  '2026-11-23',
  '2026-11-24',
  '2026-11-25',
  '2026-11-26',
  '2026-11-27',
  '2026-11-28',
  '2026-11-29',
];
const noTitles = { requestTitles: false };

function row(
  name: string,
  project: string,
  activity: string,
  ticket: string,
  minutes: number,
  sessions = 1,
): GroupMinutes {
  return {
    key: `${name}|${project}|${activity}|${ticket}`,
    minutes,
    share: 0,
    sessions,
    task: {
      name,
      product: '',
      project,
      activity,
      ticket,
      ticketUrl: '',
      epic: '',
      story: '',
      unclear: false,
    },
  };
}

const groups: GroupMinutes[] = [
  row('Fix login bug', 'Mobile app', 'Development', 'MOB-1', 300),
  row('Weekly sync', 'Team', 'Meetings', '', 60, 2),
  row('Ship the hotfix for Acme', 'Mobile app', 'Urgent request', 'MOB-1', 90),
  row('Call the printer back', 'Team', 'Urgent request', '', 30),
  row('Size the market', 'Strategy', 'Market analysis', 'STR-4', 45, 3),
];
const total = 525;
const activities: CommonActivity[] = [
  { name: 'Market analysis', group: 'Identify the opportunity', frequency: 'Once' },
  { name: 'Segmentation', group: 'Define target customers', frequency: 'Quarterly' },
];
const tasks = tasksOf(groups, total);
const text = (options = noTitles, from = tasks, days = week): string =>
  reportMarkdown(buildReport(from, activities, days, options));

describe('the report for the lead', () => {
  it('has every part, with the numbers of the page', () => {
    const report = buildReport(tasks, activities, week, noTitles);
    expect(report.period).toBe('2026-11-23 to 2026-11-29');
    expect(report.totalMinutes).toBe(total);
    expect(report.byActivity.map((r) => r.name)).toEqual([
      'Development',
      'Urgent request',
      'Meetings',
      'Market analysis',
    ]);
    expect(report.byProject.map((r) => r.name)).toEqual(['Mobile app', 'Team', 'Strategy']);
    expect(report.tasks.lines.map((r) => r.name)).toEqual([
      'Fix login bug',
      'Weekly sync',
      'Size the market',
    ]);
    expect(report.urgent.minutes).toBe(120);
    expect(report.meetings.minutes).toBe(60);
    // Every task with no ticket, an urgent request included, as the page's "No ticket" row has it.
    expect(report.unassigned.minutes).toBe(90);
    expect(report.unassigned.lines.map((r) => r.name)).toEqual(['Weekly sync', 'Urgent request 2']);
  });

  it('writes every section of the file', () => {
    const file = text();
    for (const heading of [
      '# Time report, 2026-11-23 to 2026-11-29',
      'Total: 8 h 45 min',
      '## Time by activity',
      '## Time by project',
      '## Tasks: 6 h 45 min',
      '## Activities',
      '## Urgent requests: 2 h',
      '## Meetings: 1 h',
      '## Unassigned time (no ticket): 1 h 30 min',
    ]) {
      expect(file).toContain(heading);
    }
    expect(file).toContain('| Mobile app | 6 h 30 min | 74% |');
  });

  it('gives a recorded activity its target and occurrences, and says when nothing was recorded', () => {
    const file = text();
    expect(file).toContain('### Identify the opportunity (target: Once)');
    expect(file).toContain('| Market analysis | 3 | 45 min |');
    expect(file).toContain('### Define target customers (target: Quarterly)');
    expect(file).toContain('| Segmentation | 0 | Not recorded |');
  });

  it('leaves out the titles of urgent requests unless asked', () => {
    const plainFile = text();
    expect(plainFile).not.toContain('Acme');
    expect(plainFile).not.toContain('printer');
    expect(plainFile).toContain('| Urgent request 1 | Mobile app | Urgent request | 1 h 30 min |');
    expect(text({ requestTitles: true })).toContain('Ship the hotfix for Acme');
  });

  it('names a day and a file by its days', () => {
    expect(text(noTitles, tasks, ['2026-11-25'])).toContain('# Time report, 2026-11-25\n');
    expect(reportName(['2026-11-25'])).toBe('time-tracker-report-2026-11-25.md');
    expect(reportName(week)).toBe('time-tracker-report-2026-11-23-to-2026-11-29.md');
  });

  it('says none for a part with no work', () => {
    const file = text(
      noTitles,
      tasksOf([row('Fix login bug', 'App', 'Development', 'A-1', 60)], 60),
    );
    expect(file).toContain('## Urgent requests: 0 min\n\nNone.');
    expect(file).toContain('## Meetings: 0 min\n\nNone.');
    expect(file).toContain('## Unassigned time (no ticket): 0 min\n\nNone.');
  });

  it('writes a name as plain words, so nothing in it draws as markup or breaks a table', () => {
    const odd = tasksOf(
      [row('a | b ![x](http://e) <i>*c*</i>\n`d`', 'P', 'Development', 'A-1', 60)],
      60,
    );
    const file = text(noTitles, odd);
    expect(file).toContain('| a \\| b !\\[x\\](http://e) \\<i\\>\\*c\\*\\</i\\> \\`d\\` |');
    expect(plain('back\\slash')).toBe('back\\\\slash');
  });
});

describe('the days a report names', () => {
  const block = (period?: Period): { document: DashboardDocument; widget: Widget } => {
    const widget = { id: 'w', kind: 'time_spent', ...(period === undefined ? {} : { period }) };
    return {
      document: { period: 'this_week', widgets: [widget] } as unknown as DashboardDocument,
      widget: widget as unknown as Widget,
    };
  };
  const wednesday = new Date(2026, 10, 25);

  it('are the days of the week for a block on the Week view', () => {
    const { document, widget } = block();
    expect(blockDays(document, widget, wednesday, 'week')).toEqual(week);
  });

  it('are one day on the Day view', () => {
    const { document, widget } = block();
    expect(blockDays(document, widget, wednesday, 'day')).toEqual(['2026-11-25']);
  });

  it('are the days the block counted when it has a period of its own', () => {
    // On a page that counts weeks the seven days end on the Sunday, not on the chosen day.
    const seven = block('last_7_days');
    expect(blockDays(seven.document, seven.widget, wednesday, 'week')).toEqual(week);
    const today = block('today');
    expect(blockDays(today.document, today.widget, wednesday, 'week')).toEqual(['2026-11-25']);
  });
});
