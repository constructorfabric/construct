import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TaskRow } from '../src/dashboard-protocol';
import type { ProfileCategory } from '../src/memory-protocol';
import { buildBook, tabsOf, thingsOf } from '../src/ui/memory-model';
import { readTracked, trackedOf } from '../src/ui/memory-tracker';

function task(project: string, activity: string): TaskRow {
  return {
    name: `${project} ${activity}`,
    product: '',
    project,
    activity,
    epic: '',
    story: '',
    ticket: '',
    ticketUrl: '',
    unclear: false,
  };
}

function node(id: string, kind: string, name: string, space?: string) {
  return {
    entity_kind: kind,
    fact_id: id,
    property: kind,
    value: space === undefined ? { name } : { name, space },
    origin: { kind: 'agent' },
    stored_at: '2026-11-26T10:00:00Z',
  } as ProfileCategory['facts'][number];
}

const categories: ProfileCategory[] = [
  {
    entity_kind: 'project',
    facts: [
      node('p1', 'project', 'Rolos'),
      node('p2', 'project', 'Old idea'),
      node('p3', 'project', 'Garden', 'personal'),
    ],
  },
  { entity_kind: 'activity', facts: [node('a1', 'activity', 'code review')] },
  { entity_kind: 'person', facts: [node('u1', 'person', 'Ana')] },
];

const week = trackedOf([
  task('rolos', 'Code review'),
  task('Billing', 'Planning'),
  task('Billing', 'Code review'),
  task('', ''),
]);

function names(kind: string, space: 'work' | 'personal' = 'work'): string[] {
  return thingsOf(buildBook(categories, week), space, kind, '').map((thing) => thing.name);
}

describe('Memory in line with the Time tracker', () => {
  it('lists each project and activity of the week once, under the tracker name', () => {
    expect(names('project')).toEqual(['Billing', 'rolos']);
    expect(names('activity')).toEqual(['Code review', 'Planning']);
  });

  it('lists no project the week did not count', () => {
    expect(names('project')).not.toContain('Old idea');
  });

  it('marks the ones the profile lacks as counted, with no page', () => {
    const things = thingsOf(buildBook(categories, week), 'work', 'project', '');
    expect(things.map((thing) => thing.unstored === true)).toEqual([true, false]);
  });

  it('lists the names of the Time tracker as it writes them, the placeholders too', () => {
    const tracked = trackedOf([
      task('Mobile app', 'Development'),
      task('mobile app', 'Development'),
      task('No project', 'Not classified'),
    ]);
    const book = buildBook([], tracked);
    expect(thingsOf(book, 'work', 'project', '').map((thing) => thing.name)).toEqual([
      'mobile app',
      'Mobile app',
      'No project',
    ]);
    expect(thingsOf(book, 'work', 'activity', '').map((thing) => thing.name)).toEqual([
      'Development',
      'Not classified',
    ]);
  });

  it('gives each profile entry to one name of the Time tracker only', () => {
    const book = buildBook(categories, trackedOf([task('rolos', 'x'), task('ROLOS', 'x')]));
    const things = thingsOf(book, 'work', 'project', '');
    expect(things.map((thing) => [thing.name, thing.id])).toEqual([
      ['rolos', 'p1'],
      ['ROLOS', 'time-tracker:project:ROLOS'],
    ]);
  });

  it('gives an exact match to its name before a folded one is looked at', () => {
    const book = buildBook(categories, trackedOf([task('rolos', 'x'), task('Rolos', 'x')]));
    expect(
      thingsOf(book, 'work', 'project', '').map((thing) => [thing.name, thing.unstored === true]),
    ).toEqual([
      ['rolos', true],
      ['Rolos', false],
    ]);
  });

  it('leaves the personal space and the other kinds alone', () => {
    expect(names('project', 'personal')).toEqual(['Garden']);
    expect(names('person')).toEqual(['Ana']);
  });

  it('keeps the profile as it is when the tracker cannot say', () => {
    const book = buildBook(categories, null);
    expect(thingsOf(book, 'work', 'project', '').map((thing) => thing.name)).toEqual([
      'Old idea',
      'Rolos',
    ]);
  });

  it('empties the work projects when the week counted none', () => {
    const book = buildBook(categories, trackedOf([]));
    expect(tabsOf(book, 'work').map((tab) => tab.kind)).toEqual(['person']);
  });
});

const document = {
  widgets: [
    { id: 'spent', kind: 'time_spent' },
    { id: 'tasks', kind: 'task_list' },
  ],
};

function agent(reply: { document?: unknown; numbers?: unknown; throws?: boolean }) {
  const getDashboardNumbers = vi.fn(() => Promise.resolve(reply.numbers));
  vi.stubGlobal('window', {
    constructAgent: {
      getDashboardDocument: () =>
        reply.throws === true
          ? Promise.reject(new Error('socket closed'))
          : Promise.resolve(reply.document),
      getDashboardNumbers,
    },
  });
  return getDashboardNumbers;
}

describe('reading what the Time tracker counted', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('asks the block of tasks for the seven days of the current week', async () => {
    const asked = agent({
      document: { ok: true, document },
      numbers: {
        ok: true,
        totalMinutes: 30,
        groups: [
          {
            key: 'a',
            minutes: 30,
            share: 1,
            sessions: 1,
            task: task('Billing', 'Planning'),
          },
        ],
      },
    });
    // Wednesday 26 Nov 2026: the week is Monday 23 to Sunday 29.
    const read = await readTracked(new Date(2026, 10, 26, 12));
    expect(read).toEqual({
      kind: 'tracked',
      tracked: { projects: ['Billing'], activities: ['Planning'] },
    });
    const [[input]] = asked.mock.calls as unknown as [
      [{ widget: string; days: { label: string }[] }],
    ];
    expect(input.widget).toBe('tasks');
    expect(input.days.map((day) => day.label)).toEqual([
      '2026-11-23',
      '2026-11-24',
      '2026-11-25',
      '2026-11-26',
      '2026-11-27',
      '2026-11-28',
      '2026-11-29',
    ]);
  });

  it('says there is nothing to count when the page has no block of tasks', async () => {
    agent({ document: { ok: true, document: { widgets: [{ id: 'x', kind: 'total' }] } } });
    expect(await readTracked(new Date())).toEqual({ kind: 'none' });
    agent({ document: { ok: true, document: null } });
    expect(await readTracked(new Date())).toEqual({ kind: 'none' });
  });

  it.each([
    ['the document is not read', { document: { ok: false, error: 'no agent' } }, 'no agent'],
    [
      'the numbers are not counted',
      { document: { ok: true, document }, numbers: { ok: false, error: 'still reading' } },
      'still reading',
    ],
    ['the agent fails', { throws: true }, 'socket closed'],
  ])('says it failed, not that nothing was counted, when %s', async (_name, reply, reason) => {
    agent(reply);
    expect(await readTracked(new Date())).toEqual({ kind: 'failed', reason });
  });
});
