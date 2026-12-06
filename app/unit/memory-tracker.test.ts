import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TaskRow } from '../src/dashboard-protocol';
import type { ProfileCategory } from '../src/memory-protocol';
import {
  buildBook,
  cardOf,
  matchRequestOf,
  recentMinutes,
  tabsOf,
  thingsOf,
  trackedPageOf,
  trackedPartOf,
} from '../src/ui/memory-model';
import { readTracked, trackedOf } from '../src/ui/memory-tracker';

function task(
  project: string,
  activity: string,
  minutes = 0,
  product = '',
): TaskRow & { minutes: number } {
  return {
    minutes,
    name: `${project} ${activity}`,
    product,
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
  task('rolos', 'Code review', 30),
  task('Billing', 'Planning', 90),
  task('Billing', 'Code review', 45),
  task('', ''),
]);

function names(kind: string, space: 'work' | 'personal' = 'work'): string[] {
  return thingsOf(buildBook(categories, week), space, kind, '').map((thing) => thing.name);
}

describe('Memory in line with the Time tracker', () => {
  it('lists only the projects and activities the Time tracker counted, under its names', () => {
    expect(names('project')).toEqual(['Billing', 'rolos']);
    expect(names('activity')).toEqual(['Code review', 'Planning']);
  });

  it('hides a profile project the Time tracker did not count, and keeps it for its page', () => {
    const book = buildBook(categories, week);
    expect(tabsOf(book, 'work')).toContainEqual({ kind: 'project', count: 2 });
    const old = book.things.find((thing) => thing.name === 'Old idea');
    expect(old?.id).toBe('p2');
    expect(old?.hidden).toBe(true);
    expect(old?.counted).toBeUndefined();
  });

  it('marks the ones the week counted, and the ones the profile lacks as from the Time tracker', () => {
    const things = thingsOf(buildBook(categories, week), 'work', 'project', '');
    expect(things.map((thing) => [thing.counted === true, thing.unstored === true])).toEqual([
      [true, true],
      [true, false],
    ]);
  });

  it('lists the names of the Time tracker as it writes them, "No project" too but not "Not classified"', () => {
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

  it('lists the products the Time tracker counted, under its names, and hides the others', () => {
    const book = buildBook(
      [
        {
          entity_kind: 'product',
          facts: [node('d1', 'product', 'construct'), node('d2', 'product', 'TestFlight')],
        },
      ],
      trackedOf([task('rolos', 'x', 30, 'Construct'), task('rolos', 'y', 10, 'Browser')]),
    );
    const things = thingsOf(book, 'work', 'product', '');
    expect(things.map((thing) => [thing.name, thing.id])).toEqual([
      ['Browser', 'time-tracker:product:Browser'],
      ['Construct', 'd1'],
    ]);
    const [, construct] = things;
    expect(construct === undefined ? null : recentMinutes(book, construct)).toEqual({
      thisWeek: 0,
      lastWeek: 30,
    });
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

  it('lists no work projects or activities when the Time tracker counted none', () => {
    const book = buildBook(categories, trackedOf([]));
    expect(tabsOf(book, 'work').map((tab) => tab.kind)).toEqual(['person']);
  });

  it('gives a counted thing its time of each week', () => {
    const book = buildBook(
      categories,
      trackedOf([
        { ...task('Billing', 'Planning', 90), thisWeek: 60 },
        task('Billing', 'Code review', 45),
        { ...task('rolos', 'Code review', 30), thisWeek: 30 },
      ]),
    );
    const time = (name: string) => {
      const thing = book.things.find((one) => one.name === name && one.kind === 'project');
      return thing === undefined ? null : recentMinutes(book, thing);
    };
    expect(time('Billing')).toEqual({ thisWeek: 60, lastWeek: 75 });
    expect(time('rolos')).toEqual({ thisWeek: 30, lastWeek: 0 });
    expect(time('Old idea')).toBeNull();
  });
});

describe('the names the agent matches', () => {
  const tracked = trackedOf([task('construct', 'Code review', 60), task('Billing', 'x', 10)]);
  const profile: ProfileCategory[] = [
    {
      entity_kind: 'project',
      facts: [
        node('p1', 'project', 'Construct Browser onboarding'),
        node('p2', 'project', 'Billing'),
      ],
    },
  ];

  it('asks only for the names and entries left by their letters', () => {
    expect(matchRequestOf(buildBook(profile, tracked))).toEqual({
      kinds: [
        {
          kind: 'project',
          names: ['construct'],
          candidates: [{ id: 'p1', name: 'Construct Browser onboarding', summary: '' }],
        },
      ],
    });
    // Nothing left on one side: nothing to ask.
    expect(matchRequestOf(buildBook([], tracked)).kinds).toEqual([]);
  });

  it('gives a matched name the profile entry, under the Time tracker name', () => {
    const book = buildBook(profile, tracked, [{ kind: 'project', name: 'construct', id: 'p1' }]);
    expect(thingsOf(book, 'work', 'project', '').map((thing) => [thing.name, thing.id])).toEqual([
      ['Billing', 'p2'],
      ['construct', 'p1'],
    ]);
    expect(trackedPartOf(book, 'p1')?.minutes).toBe(60);
  });

  it('never lets a match take an entry a name has by its letters, nor one of another kind', () => {
    const book = buildBook(profile, tracked, [
      { kind: 'project', name: 'construct', id: 'p2' },
      { kind: 'product', name: 'construct', id: 'p1' },
    ]);
    expect(thingsOf(book, 'work', 'project', '').map((thing) => [thing.name, thing.id])).toEqual([
      ['Billing', 'p2'],
      ['construct', 'time-tracker:project:construct'],
    ]);
  });
});

describe('the page of a thing only the Time tracker counted', () => {
  it('lists the tasks and the activities of a project, the longest first', () => {
    const book = buildBook(categories, week);
    const page = trackedPageOf(book, 'time-tracker:project:Billing');
    expect(page?.minutes).toBe(135);
    expect(page?.tasks.map((task) => task.name)).toEqual([
      'Billing Planning',
      'Billing Code review',
    ]);
    expect(page?.linked).toEqual([
      {
        kind: 'activity',
        links: [
          { name: 'Planning', minutes: 90, id: 'time-tracker:activity:Planning' },
          { name: 'Code review', minutes: 45, id: 'a1' },
        ],
      },
    ]);
  });

  it('lists the projects of an activity, and names unclassified work', () => {
    const tracked = trackedOf([
      task('Billing', 'Planning', 20),
      task('Mobile', 'Planning', 50),
      task('Mobile', 'Not classified', 10),
    ]);
    const book = buildBook([], tracked);
    expect(trackedPageOf(book, 'time-tracker:activity:Planning')?.linked).toEqual([
      {
        kind: 'project',
        links: [
          { name: 'Mobile', minutes: 50, id: 'time-tracker:project:Mobile' },
          { name: 'Billing', minutes: 20, id: 'time-tracker:project:Billing' },
        ],
      },
    ]);
    expect(trackedPageOf(book, 'time-tracker:project:Mobile')?.linked).toEqual([
      {
        kind: 'activity',
        links: [
          { name: 'Planning', minutes: 50, id: 'time-tracker:activity:Planning' },
          { name: 'Not classified', minutes: 10, id: null },
        ],
      },
    ]);
  });

  it('links a product to its projects and a project to its products, never a product to an activity', () => {
    const tracked = trackedOf([
      task('Billing', 'Planning', 20, 'Construct'),
      task('Mobile', 'Development', 50, 'Construct'),
      task('Mobile', 'Planning', 10),
    ]);
    const book = buildBook(
      [{ entity_kind: 'product', facts: [node('d1', 'product', 'construct')] }],
      tracked,
    );
    expect(trackedPageOf(book, 'time-tracker:project:Mobile')?.linked).toEqual([
      {
        kind: 'activity',
        links: [
          { name: 'Development', minutes: 50, id: 'time-tracker:activity:Development' },
          { name: 'Planning', minutes: 10, id: 'time-tracker:activity:Planning' },
        ],
      },
      { kind: 'product', links: [{ name: 'Construct', minutes: 50, id: 'd1' }] },
    ]);
    expect(
      trackedPageOf(book, 'time-tracker:activity:Planning')?.linked.map((group) => group.kind),
    ).toEqual(['project']);
    // The profile holds the product: its own page opens, not one of the Time tracker.
    expect(trackedPageOf(book, 'd1')).toBeNull();
  });

  it('gives a product only the Time tracker knows a page of its projects', () => {
    const book = buildBook(
      [],
      trackedOf([
        task('Billing', 'Planning', 20, 'Atlas'),
        task('Mobile', 'Planning', 40, 'Atlas'),
      ]),
    );
    const page = trackedPageOf(book, 'time-tracker:product:Atlas');
    expect(page?.minutes).toBe(60);
    expect(page?.linked).toEqual([
      {
        kind: 'project',
        links: [
          { name: 'Mobile', minutes: 40, id: 'time-tracker:project:Mobile' },
          { name: 'Billing', minutes: 20, id: 'time-tracker:project:Billing' },
        ],
      },
    ]);
  });

  it('gives a counted profile thing the time, tasks and links of the Time tracker', () => {
    const book = buildBook(categories, week);
    const part = trackedPartOf(book, 'p1');
    expect(part?.minutes).toBe(30);
    expect(part?.tasks.map((task) => task.name)).toEqual(['rolos Code review']);
    expect(part?.linked).toEqual([
      { kind: 'activity', links: [{ name: 'Code review', minutes: 30, id: 'a1' }] },
    ]);
    // Not counted, or only the Time tracker's: no part for a profile page.
    expect(trackedPartOf(book, 'p2')).toBeNull();
    expect(trackedPartOf(book, 'time-tracker:project:Billing')).toBeNull();
  });

  it('is no page for a profile thing or one the week no longer counts', () => {
    const book = buildBook(categories, week);
    expect(trackedPageOf(book, 'p1')).toBeNull();
    expect(trackedPageOf(book, 'time-tracker:project:Gone')).toBeNull();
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

  it('asks the block of tasks for last week and this week, and counts a task of both once', async () => {
    const counted = (minutes: number, ...rows: TaskRow[]) => ({
      ok: true,
      totalMinutes: minutes * rows.length,
      groups: rows.map((row) => ({ key: row.name, minutes, share: 1, sessions: 1, task: row })),
    });
    const asked = agent({ document: { ok: true, document } });
    asked
      .mockResolvedValueOnce(counted(30, task('Billing', 'Planning'), task('Mobile', 'Testing')))
      .mockResolvedValueOnce(counted(20, task('Billing', 'Planning')));
    // Thursday 26 Nov 2026: last week is Monday 16 to Sunday 22, this week Monday 23 to Sunday 29.
    const read = await readTracked(new Date(2026, 10, 26, 12));
    const row = (project: string, activity: string, minutes: number, thisWeek: number) => ({
      name: `${project} ${activity}`,
      project,
      activity,
      product: '',
      ticket: '',
      ticketUrl: '',
      minutes,
      thisWeek,
      unclear: false,
    });
    expect(read).toEqual({
      kind: 'tracked',
      tracked: {
        projects: ['Billing', 'Mobile'],
        activities: ['Planning', 'Testing'],
        products: [],
        tasks: [row('Billing', 'Planning', 50, 20), row('Mobile', 'Testing', 30, 0)],
      },
    });
    const weeks = (
      asked.mock.calls as unknown as [{ widget: string; days: { label: string }[] }][]
    ).map(([input]) => {
      expect(input.widget).toBe('tasks');
      return [input.days[0]?.label, input.days.at(-1)?.label, input.days.length];
    });
    expect(weeks).toEqual([
      ['2026-11-16', '2026-11-22', 7],
      ['2026-11-23', '2026-11-29', 7],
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

describe('the card of a thing only the Time tracker counted', () => {
  const now = new Date('2026-12-05T12:00:00');
  const tracked = trackedOf([
    task('Mobile', 'Planning', 50),
    task('Mobile', 'Code review', 40, 'Atlas'),
    task('Mobile', 'Testing', 30),
    task('Mobile', 'Writing', 20),
    { ...task('Mobile', 'Planning', 10), ticket: 'MOB-1' },
    task('Billing', 'Planning', 5),
  ]);
  const cardFor = (id: string, profile: ProfileCategory[] = []) => {
    const book = buildBook(profile, tracked);
    const thing = book.things.find((one) => one.id === id);
    return thing === undefined ? null : cardOf(thing, book, now);
  };

  it('shows its three longest tasks, each name once, and three links of each kind, with how many more', () => {
    expect(cardFor('time-tracker:project:Mobile')?.peek).toEqual({
      tasks: { shown: ['Mobile Planning', 'Mobile Code review', 'Mobile Testing'], more: 1 },
      linked: [
        {
          kind: 'activity',
          links: {
            shown: [
              { name: 'Planning', minutes: 60, id: 'time-tracker:activity:Planning' },
              { name: 'Code review', minutes: 40, id: 'time-tracker:activity:Code review' },
              { name: 'Testing', minutes: 30, id: 'time-tracker:activity:Testing' },
            ],
            more: 1,
          },
        },
        {
          kind: 'product',
          links: {
            shown: [{ name: 'Atlas', minutes: 40, id: 'time-tracker:product:Atlas' }],
            more: 0,
          },
        },
      ],
    });
  });

  it('shows nothing of the Time tracker on the card of a profile entry', () => {
    const profile: ProfileCategory[] = [
      { entity_kind: 'project', facts: [node('p1', 'project', 'Billing')] },
    ];
    expect(cardFor('p1', profile)?.peek).toBeNull();
  });
});
