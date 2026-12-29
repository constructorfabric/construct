import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { GroupMinutes, Widget } from '../src/dashboard-protocol';
import type { SpentRow } from '../src/ui/time-tracker';
import {
  activityGroups,
  csvName,
  distinct,
  filterTasks,
  groupsWithTime,
  percent,
  reachesToday,
  segmentColour,
  spentByValues,
  shares,
  spentRows,
  spentTabs,
  splitAtRecommendations,
  taskPlaces,
  tasksCsv,
  tasksOf,
  trackerLabel,
  trackerTime,
} from '../src/ui/time-tracker';

/** The sample week: Monday 23 to Sunday 29 November 2026. */
const week = new Date(2026, 10, 25);

function row(
  name: string,
  project: string,
  activity: string,
  ticket: string,
  minutes: number,
  epic = '',
  story = '',
): GroupMinutes {
  return {
    key: `${name}|${project}|${activity}|${ticket}`,
    minutes,
    share: 0,
    sessions: 1,
    task: {
      name,
      product: '',
      project,
      activity,
      ticket,
      ticketUrl: '',
      epic,
      story,
      unclear: false,
    },
  };
}

/** The sample week's nine tasks, in minutes. */
const sample: GroupMinutes[] = [
  row('Fix iOS login bug', 'Mobile app', 'Development', 'MOB-214', 370, 'Mobile', 'Login'),
  row('Draft Q1 roadmap', 'Q1 planning', 'Planning', 'PLAN-31', 270),
  row('Write onboarding spec', 'Mobile app', 'Documentation', 'MOB-220', 200, 'Mobile'),
  row('Demo for Tuesday review', 'Website', 'Meetings', 'WEB-118', 165),
  row('Interview two designers', 'Team', 'Hiring', '', 120),
  row('Send Q1 budget to finance', 'Q1 planning', 'Planning', 'PLAN-29', 75),
  row('Pricing page copy review', 'Website', 'Documentation', '', 50),
  row('1:1 with Mark', 'Team', 'Meetings', '', 45),
  row('Reply to Anna on launch date', 'Website', 'Communication', 'WEB-121', 25),
];
const total = 1320;

describe('the tasks of the Time tracker', () => {
  it('keeps the minutes of a task and orders them, the longest first', () => {
    const tasks = tasksOf(sample, total);
    expect(tasks.map((task) => task.name)[0]).toBe('Fix iOS login bug');
    expect(tasks.reduce((sum, task) => sum + task.minutes, 0)).toBe(total);
  });

  it('makes the whole minutes of the tasks add up to the total', () => {
    const groups = [
      row('A', 'p', 'Development', '', 10.4),
      row('B', 'p', 'Development', '', 10.4),
      row('C', 'p', 'Development', '', 10.4),
    ];
    const tasks = tasksOf(groups, 31.2);
    expect(tasks.reduce((sum, task) => sum + task.minutes, 0)).toBe(31);
  });

  it('leaves out the rows of a table, which have no task', () => {
    const tasks = tasksOf([{ key: 'x', minutes: 5, share: 1, sessions: 1 }], 5);
    expect(tasks).toEqual([]);
  });

  it('adds the tasks up by project, activity type and ticket, each way to the total', () => {
    const tasks = tasksOf(sample, total);
    for (const by of ['project', 'activity', 'ticket'] as const) {
      const rows = spentRows(tasks, by);
      expect(rows.reduce((sum, one) => sum + one.minutes, 0)).toBe(total);
    }
    const byProject = spentRows(tasks, 'project');
    expect(byProject.map((one) => [one.name, one.minutes, one.tasks])).toEqual([
      ['Mobile app', 570, 2],
      ['Q1 planning', 345, 2],
      ['Website', 240, 3],
      ['Team', 165, 2],
    ]);
    expect(percent(570, total)).toBe(43);
    for (const by of ['project', 'activity', 'ticket'] as const) {
      expect(spentRows(tasks, by).reduce((sum, one) => sum + one.share, 0)).toBe(100);
    }
  });

  it('gives each part a whole share, the points left to the parts that lost the most', () => {
    // Rounded each on its own, three equal thirds would add up to 99.
    expect(shares([1, 1, 1])).toEqual([34, 33, 33]);
    expect(shares([0, 0])).toEqual([0, 0]);
  });

  it('adds each grouping up to the total, with the unassigned time as its own row', () => {
    const tasks = tasksOf(sample, total);
    for (const by of spentByValues) {
      const rows = spentRows(tasks, by);
      expect(rows.reduce((sum, one) => sum + one.minutes, 0)).toBe(total);
    }
    expect(spentRows(tasks, 'epic').map((one) => [one.name, one.minutes])).toEqual([
      ['Mobile', 570],
      ['Unassigned', 750],
    ]);
    expect(spentRows(tasks, 'story').map((one) => [one.name, one.minutes])).toEqual([
      ['Login', 370],
      ['Unassigned', 950],
    ]);
    const withRequest = tasksOf(
      [...sample, row('Pricing question from sales', 'Website', 'Urgent request', '', 40)],
      total + 40,
    );
    expect(spentRows(withRequest, 'incoming').map((one) => [one.name, one.minutes])).toEqual([
      ['Pricing question from sales', 40],
      ['Unassigned', 1320],
    ]);
    expect(spentRows(tasks, 'meeting').map((one) => [one.name, one.minutes])).toEqual([
      ['Demo for Tuesday review', 165],
      ['1:1 with Mark', 45],
      ['Unassigned', 1110],
    ]);
    const byTask = spentRows(tasks, 'task');
    expect(byTask[0]).toMatchObject({
      name: 'Fix iOS login bug · No product · MOB-214',
      label: 'Fix iOS login bug',
    });
  });

  it('puts the time with no ticket last', () => {
    const rows = spentRows(tasksOf(sample, total), 'ticket');
    expect(rows.at(-1)).toMatchObject({ name: 'No ticket', minutes: 215, tasks: 3 });
    expect(rows[0]).toMatchObject({ name: 'MOB-214', project: 'Mobile app' });
  });

  it('gives a ticket row the address its tasks share, and none when they have two', () => {
    const at = (name: string, ticket: string, ticketUrl: string, minutes: number): GroupMinutes => {
      const one = row(name, 'p', 'Development', ticket, minutes);
      return { ...one, task: one.task === undefined ? undefined : { ...one.task, ticketUrl } };
    };
    const groups = [
      at('A', 'WEB-1', 'https://a.example/issue/WEB-1', 30),
      at('B', 'WEB-1', '', 20),
      at('C', 'WEB-2', 'https://a.example/issue/WEB-2', 20),
      at('D', 'WEB-2', 'https://b.example/browse/WEB-2', 10),
      at('E', 'WEB-3', '', 10),
    ];
    const rows = spentRows(tasksOf(groups, 90), 'ticket');
    const urlOf = (name: string): string | undefined =>
      rows.find((one) => one.name === name)?.ticketUrl;
    // The tasks that know the address give it to the row, the tasks that do not leave it as it is.
    expect(urlOf('WEB-1')).toBe('https://a.example/issue/WEB-1');
    // Two addresses are two trackers' tickets in one row: it opens neither.
    expect(urlOf('WEB-2')).toBe('');
    expect(urlOf('WEB-3')).toBe('');
  });

  it('colours each row of the bar in turn, and the time that belongs to nothing in the neutral one', () => {
    const tasks = tasksOf(sample, total);
    const byProject = spentRows(tasks, 'project');
    const colours = byProject.map((one, index) => segmentColour(index, one, 'project'));
    // Four projects, four colours of the kit's chart series, none of them the neutral one.
    expect(new Set(colours).size).toBe(4);
    expect(colours.every((colour) => colour.startsWith('var(--chart-'))).toBe(true);
    // The row with no ticket, or no epic, is the neutral colour wherever it stands.
    const byTicket = spentRows(tasks, 'ticket');
    expect(segmentColour(byTicket.length - 1, byTicket.at(-1) as SpentRow, 'ticket')).toBe(
      'var(--border-strong)',
    );
    const byEpic = spentRows(tasks, 'epic');
    expect(segmentColour(1, byEpic[1] as SpentRow, 'epic')).toBe('var(--border-strong)');
    expect(segmentColour(0, byEpic[0] as SpentRow, 'epic')).toBe('var(--chart-category-blue)');
    // More rows than colours start over, and the same row has the same colour in the bar and the legend.
    const many = Array.from({ length: 20 }, (_, index) =>
      row(`Task ${index}`, `Project ${index}`, 'Development', '', 20 - index),
    );
    const rows = spentRows(tasksOf(many, 210), 'project');
    expect(segmentColour(0, rows[0] as SpentRow, 'project')).toBe(
      segmentColour(7, rows[7] as SpentRow, 'project'),
    );
  });

  it('filters the list by project and by activity and lists what a filter can pick', () => {
    const tasks = tasksOf(sample, total);
    expect(filterTasks(tasks, '', '')).toHaveLength(9);
    expect(filterTasks(tasks, 'Website', '').map((task) => task.name)).toEqual([
      'Demo for Tuesday review',
      'Pricing page copy review',
      'Reply to Anna on launch date',
    ]);
    expect(filterTasks(tasks, 'Website', 'Documentation')).toHaveLength(1);
    expect(distinct(tasks, 'project')).toEqual(['Mobile app', 'Q1 planning', 'Team', 'Website']);
  });

  it('writes whole hours without minutes', () => {
    expect(trackerTime(45)).toBe('45 min');
    expect(trackerTime(240)).toBe('4 h');
    expect(trackerTime(570)).toBe('9 h 30 min');
  });
});

describe('the CSV of a week', () => {
  const lines = tasksCsv(tasksOf(sample, total), week, 'week').split('\r\n');

  it('starts with the byte-order mark and the six columns', () => {
    expect(lines[0]).toBe('\u{FEFF}Period,Project,Activity type,Task,Ticket,Hours');
  });

  it('has one row for each task and then the total', () => {
    expect(lines[1]).toBe(
      '2026-11-23 to 2026-11-29,Mobile app,Development,Fix iOS login bug,MOB-214,6.17',
    );
    expect(lines[5]).toBe('2026-11-23 to 2026-11-29,Team,Hiring,Interview two designers,,2.00');
    expect(lines.slice(1, 10)).toHaveLength(9);
    expect(lines[10]).toBe('');
    expect(lines[11]).toBe('Total,,,,,22.00');
  });

  it('has the totals by project and by activity type with their shares', () => {
    const at = lines.indexOf('By project,,,,,Hours,Share');
    expect(lines.slice(at + 1, at + 5)).toEqual([
      'Mobile app,,,,,9.50,43%',
      'Q1 planning,,,,,5.75,26%',
      'Website,,,,,4.00,18%',
      'Team,,,,,2.75,13%',
    ]);
    const types = lines.indexOf('By activity type,,,,,Hours,Share');
    expect(lines.slice(types + 1, types + 3)).toEqual([
      'Development,,,,,6.17,28%',
      'Planning,,,,,5.75,26%',
    ]);
    expect(lines[types - 1]).toBe('');
  });

  it('quotes a cell that holds a comma, a quote or a line break', () => {
    const tasks = tasksOf([row('Say "hi", then go', 'p', 'Meetings', '', 60)], 60);
    expect(tasksCsv(tasks, week, 'day').split('\r\n')[1]).toBe(
      '2026-11-25,p,Meetings,"Say ""hi"", then go",,1.00',
    );
  });

  it.each(['=', '+', '-', '@', '\t', '\r'])(
    'does not let a task that starts with %j run as a formula',
    (lead) => {
      const tasks = tasksOf([row(`${lead}SUM(A1)`, `${lead}p`, 'Meetings', `${lead}T-1`, 60)], 60);
      const line = tasksCsv(tasks, week, 'day').split('\r\n')[1] ?? '';
      expect(line).toContain(`'${lead}SUM(A1)`);
      expect(line).toContain(`'${lead}p`);
      expect(line).toContain(`'${lead}T-1`);
      expect(line.endsWith(',1.00')).toBe(true);
    },
  );

  it('lists the longest first whatever the order of the agent', () => {
    const shuffled = [sample[8], sample[0], sample[4]].flatMap((one) => (one ? [one] : []));
    const tasks = tasksOf(shuffled, 515);
    expect(tasks.map((task) => task.minutes)).toEqual([370, 120, 25]);
    expect(spentRows(tasks, 'project').map((one) => one.minutes)).toEqual([370, 120, 25]);
  });

  it('names the file by the view and the first day', () => {
    expect(csvName(week, 'week')).toBe('time-tracker-week-2026-11-23.csv');
    expect(csvName(week, 'day')).toBe('time-tracker-day-2026-11-25.csv');
  });

  it('matches the tasks to the common list, with "not recorded" for an activity with no work', () => {
    const list = [
      {
        name: 'Market analysis',
        group: 'Identify the opportunity',
        frequency: 'Once',
      },
      {
        name: 'Trend identification',
        group: 'Identify the opportunity',
        frequency: 'Once',
      },
      {
        name: 'Segmentation',
        group: 'Define target customers',
        frequency: 'Annual',
      },
    ];
    const unclear = row('Look at the rivals', 'Learn', 'Market analysis', '', 30);
    const tasks = tasksOf(
      [
        row('Size the market', 'Learn', 'Market analysis', '', 90),
        { ...unclear, task: { ...unclear.task!, unclear: true } },
        row('Fix the login', 'App', 'Development', '', 60),
      ],
      180,
    );
    const groups = activityGroups(tasks, list);
    expect(groups.map((g) => [g.name, g.frequency])).toEqual([
      ['Identify the opportunity', 'Once'],
      ['Define target customers', 'Annual'],
    ]);
    expect(groups[0]?.rows[0]).toEqual({
      name: 'Market analysis',
      minutes: 120,
      occurrences: 2,
      review: true,
      work: ['Size the market', 'Look at the rivals'],
    });
    expect(groups[0]?.rows[1]).toMatchObject({
      minutes: 0,
      occurrences: 0,
      review: false,
      work: [],
    });
    expect(groups[1]?.rows[0]?.occurrences).toBe(0);
  });

  it('keeps only the activities with time and leaves out a group with none', () => {
    const list = [
      { name: 'Market analysis', group: 'Identify the opportunity', frequency: 'Once' },
      { name: 'Trend identification', group: 'Identify the opportunity', frequency: 'Once' },
      { name: 'Persona definition', group: 'Define target customers', frequency: 'Annual' },
      { name: 'Segmentation', group: 'Define target customers', frequency: 'Annual' },
    ];
    const tasks = tasksOf([row('Size the market', 'Learn', 'Market analysis', '', 60)], 60);
    const groups = groupsWithTime(activityGroups(tasks, list));
    expect(groups.map((g) => [g.name, g.rows.map((r) => r.name)])).toEqual([
      ['Identify the opportunity', ['Market analysis']],
    ]);
    expect(groupsWithTime(activityGroups([], list))).toEqual([]);
  });

  it('lists the work of an activity once and the longest first', () => {
    const list = [
      { name: 'Persona definition', group: 'Define target customers', frequency: 'Once' },
    ];
    const tasks = tasksOf(
      [
        row('Parents who buy it', 'Learn', 'Persona definition', '', 20),
        row('Teachers who use it', 'Learn', 'Persona definition', '', 60),
        row('Parents who buy it', 'Atlas', 'Persona definition', '', 10),
      ],
      90,
    );
    expect(activityGroups(tasks, list)[0]?.rows[0]).toMatchObject({
      minutes: 90,
      occurrences: 3,
      work: ['Teachers who use it', 'Parents who buy it'],
    });
  });
});

describe('the period of the toolbar', () => {
  const wednesday = new Date(2026, 10, 18);

  it('names a day as today, yesterday or by its date, across a month and a year', () => {
    expect(trackerLabel(wednesday, 'day', wednesday)).toBe('Today · Wed, Nov 18');
    expect(trackerLabel(new Date(2026, 10, 17), 'day', wednesday)).toBe('Yesterday · Tue, Nov 17');
    expect(trackerLabel(new Date(2026, 9, 31), 'day', wednesday)).toBe('Sat, Oct 31');
    expect(trackerLabel(new Date(2026, 0, 1), 'day', new Date(2026, 0, 2))).toBe(
      'Yesterday · Thu, Jan 1',
    );
    expect(trackerLabel(new Date(2025, 11, 31), 'day', new Date(2026, 0, 1))).toBe(
      'Yesterday · Wed, Dec 31',
    );
  });

  it('names a week from Monday to Sunday, with a Sunday in the week before', () => {
    const sunday = new Date(2026, 10, 22);
    const nextMonday = new Date(2026, 10, 23);
    expect(trackerLabel(wednesday, 'week', wednesday)).toBe('This week · Nov 16 – Nov 22');
    expect(trackerLabel(sunday, 'week', wednesday)).toBe('This week · Nov 16 – Nov 22');
    expect(trackerLabel(new Date(2026, 10, 15), 'week', wednesday)).toBe(
      'Last week · Nov 9 – Nov 15',
    );
    expect(trackerLabel(new Date(2026, 10, 9), 'week', wednesday)).toBe(
      'Last week · Nov 9 – Nov 15',
    );
    expect(trackerLabel(new Date(2026, 10, 8), 'week', wednesday)).toBe('Nov 2 – Nov 8');
    expect(trackerLabel(nextMonday, 'week', sunday)).toBe('Nov 23 – Nov 29');
  });

  it('says the period reaches today from the day or the week it stands on', () => {
    expect(reachesToday(wednesday, 'day', wednesday)).toBe(true);
    expect(reachesToday(new Date(2026, 10, 17), 'day', wednesday)).toBe(false);
    expect(reachesToday(new Date(2026, 10, 16), 'week', wednesday)).toBe(true);
    expect(reachesToday(new Date(2026, 10, 15), 'week', wednesday)).toBe(false);
    expect(reachesToday(new Date(2026, 10, 23), 'week', wednesday)).toBe(true);
  });
});

describe('the period of the toolbar where the clocks change', () => {
  const zone = process.env.TZ;
  beforeEach(() => {
    process.env.TZ = 'Europe/Berlin';
  });
  afterEach(() => {
    if (zone === undefined) {
      delete process.env.TZ;
    } else {
      process.env.TZ = zone;
    }
  });

  it('names the day before a change of the clocks as yesterday, in spring and in autumn', () => {
    // Sunday 29 March 2026 has 23 hours and Sunday 25 October 2026 has 25.
    expect(trackerLabel(new Date(2026, 2, 29), 'day', new Date(2026, 2, 30))).toBe(
      'Yesterday · Sun, Mar 29',
    );
    expect(trackerLabel(new Date(2026, 9, 25), 'day', new Date(2026, 9, 26))).toBe(
      'Yesterday · Sun, Oct 25',
    );
    expect(trackerLabel(new Date(2026, 2, 28), 'day', new Date(2026, 2, 30))).toBe('Sat, Mar 28');
  });

  it('names the week of a change of the clocks as last week, in spring and in autumn', () => {
    expect(trackerLabel(new Date(2026, 2, 25), 'week', new Date(2026, 2, 30))).toBe(
      'Last week · Mar 23 – Mar 29',
    );
    expect(trackerLabel(new Date(2026, 9, 21), 'week', new Date(2026, 9, 26))).toBe(
      'Last week · Oct 19 – Oct 25',
    );
    expect(trackerLabel(new Date(2026, 2, 29), 'week', new Date(2026, 2, 26))).toBe(
      'This week · Mar 23 – Mar 29',
    );
  });

  it('names a week across New Year', () => {
    expect(trackerLabel(new Date(2026, 11, 30), 'week', new Date(2026, 11, 30))).toBe(
      'This week · Dec 28 – Jan 3',
    );
    expect(trackerLabel(new Date(2027, 0, 1), 'week', new Date(2027, 0, 5))).toBe(
      'Last week · Dec 28 – Jan 3',
    );
  });

  it('says a week that holds the change of the clocks reaches today on its last day', () => {
    expect(reachesToday(new Date(2026, 2, 23), 'week', new Date(2026, 2, 29))).toBe(true);
    expect(reachesToday(new Date(2026, 2, 22), 'week', new Date(2026, 2, 29))).toBe(false);
    expect(reachesToday(new Date(2026, 9, 25), 'day', new Date(2026, 9, 25))).toBe(true);
  });
});

describe('spentTabs', () => {
  it("offers the design's three tabs when the block is grouped by one of them", () => {
    expect(spentTabs('project', 'project')).toEqual(['project', 'activity', 'ticket']);
    expect(spentTabs('ticket', 'activity')).toEqual(['project', 'activity', 'ticket']);
  });

  it('adds the grouping the block is written with, and keeps it when another tab is chosen', () => {
    // The block is grouped by task: the Tasks tab is there, and stays once Projects is chosen.
    expect(spentTabs('task', 'task')).toEqual(['project', 'activity', 'ticket', 'task']);
    expect(spentTabs('task', 'project')).toEqual(['project', 'activity', 'ticket', 'task']);
    expect(spentTabs('epic', 'ticket')).toEqual(['project', 'activity', 'ticket', 'epic']);
  });

  it('keeps the tab that is chosen, though the block is written with another', () => {
    expect(spentTabs('project', 'meeting')).toEqual(['project', 'activity', 'ticket', 'meeting']);
  });
});

describe('where the recommendations stand among the widgets', () => {
  function at(
    id: string,
    kind: Widget['kind'],
    [column, row, width, height]: [number, number, number, number],
  ): Widget {
    return { id, kind, position: { column, row, width, height } };
  }
  const ids = (widgets: readonly Widget[]): string[] => widgets.map(({ id }) => id);

  it('puts them between the time spent and the tasks of the Time tracker', () => {
    const { above, below } = splitAtRecommendations([
      at('time-spent', 'time_spent', [0, 0, 12, 6]),
      at('tasks', 'task_list', [0, 6, 12, 11]),
    ]);
    expect(ids(above)).toEqual(['time-spent']);
    expect(ids(below)).toEqual(['tasks']);
  });

  it('keeps them before the tasks when widgets are added around the two', () => {
    const { above, below } = splitAtRecommendations([
      at('by-activity', 'table', [0, 0, 6, 5]),
      at('per-day', 'bars_per_day', [6, 0, 6, 5]),
      at('time-spent', 'time_spent', [0, 5, 12, 6]),
      at('tasks', 'task_list', [0, 11, 12, 11]),
      at('end-of-day', 'day_summary', [0, 22, 12, 3]),
    ]);
    expect(ids(above)).toEqual(['by-activity', 'per-day', 'time-spent']);
    expect(ids(below)).toEqual(['tasks', 'end-of-day']);
  });

  it('moves the widgets under them up to the top of their own grid', () => {
    const { below } = splitAtRecommendations([
      at('time-spent', 'time_spent', [0, 0, 12, 6]),
      at('tasks', 'task_list', [0, 6, 12, 11]),
      at('per-day', 'bars_per_day', [0, 17, 12, 5]),
    ]);
    expect(below.map(({ id, position }) => [id, position.row])).toEqual([
      ['tasks', 0],
      ['per-day', 11],
    ]);
  });

  it('stands under the time spent when the tasks are taken off the page', () => {
    const { above, below } = splitAtRecommendations([
      at('per-day', 'bars_per_day', [0, 0, 12, 4]),
      at('time-spent', 'time_spent', [0, 4, 12, 6]),
      at('by-activity', 'table', [0, 10, 12, 5]),
    ]);
    expect(ids(above)).toEqual(['per-day', 'time-spent']);
    expect(ids(below)).toEqual(['by-activity']);
  });

  it('puts them on top when the page has no time spent and no tasks', () => {
    const { above, below } = splitAtRecommendations([at('per-day', 'bars_per_day', [0, 3, 12, 4])]);
    expect(above).toEqual([]);
    expect(ids(below)).toEqual(['per-day']);
  });

  it('has nothing to move for a page with no widgets', () => {
    expect(splitAtRecommendations([])).toEqual({ above: [], below: [] });
  });
});

describe('the places a task line names', () => {
  it.each([
    [{ product: 'Atlas', project: 'Mobile app' }, ['Atlas', 'Mobile app']],
    [{ product: '', project: 'Mobile app' }, ['Mobile app']],
    [{ product: 'Construct', project: 'Construct' }, ['Construct']],
    [{ product: ' construct ', project: 'Construct' }, ['Construct']],
  ])('%o names %o', (task, places) => {
    expect(taskPlaces(task)).toEqual(places);
  });
});
