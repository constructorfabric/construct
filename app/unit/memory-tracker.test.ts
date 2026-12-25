import { createRendererClient } from '../src/ui/queries/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TaskRow } from '../src/dashboard-protocol';
import type { ProfileCategory } from '../src/memory-protocol';
import {
  buildBook,
  cardOf,
  matchRequestOf,
  recentMinutes,
  relatedOf,
  tabsOf,
  thingsOf,
  trackedPageOf,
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
      facts: [node('p1', 'project', 'Construct onboarding'), node('p2', 'project', 'Billing')],
    },
  ];

  it('asks only for the names and entries left by their letters', () => {
    expect(matchRequestOf(buildBook(profile, tracked))).toEqual({
      kinds: [
        {
          kind: 'project',
          names: ['construct'],
          candidates: [{ id: 'p1', name: 'Construct onboarding', summary: '' }],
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
    // A list of related things calls it what the profile does: the other name may be a folder's.
    expect(relatedOf(book, 'time-tracker:activity:Code review', []).map((one) => one.name)).toEqual(
      ['Construct onboarding'],
    );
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
  it('lists its tasks, the longest first', () => {
    const page = trackedPageOf(buildBook(categories, week), 'time-tracker:project:Billing');
    expect(page?.thing.name).toBe('Billing');
    expect(page?.tasks.map((task) => [task.name, task.minutes])).toEqual([
      ['Billing Planning', 90],
      ['Billing Code review', 45],
    ]);
  });

  it('is no page for a profile thing or one the week no longer counts', () => {
    const book = buildBook(categories, week);
    expect(trackedPageOf(book, 'p1')).toBeNull();
    expect(trackedPageOf(book, 'time-tracker:project:Gone')).toBeNull();
  });
});

describe('the things related to a thing', () => {
  const names = (book: Parameters<typeof relatedOf>[0], id: string) =>
    relatedOf(book, id, []).map((one) => [one.kind, one.name, one.id]);

  it('are those the Time tracker links it to, by name, with what the profile says of them', () => {
    const book = buildBook(
      [
        {
          entity_kind: 'project',
          facts: [
            {
              ...node('p1', 'project', 'Mobile'),
              value: { name: 'Mobile', summary: 'The phone app.' },
            },
            node('p2', 'project', 'Billing'),
          ],
        },
        { entity_kind: 'product', facts: [node('d1', 'product', 'construct')] },
      ],
      trackedOf([
        task('Mobile', 'Development', 50, 'Construct'),
        task('Billing', 'Planning', 20, 'Construct'),
      ]),
    );
    // A product has no link to an activity.
    expect(relatedOf(book, 'd1', [])).toEqual([
      { id: 'p2', kind: 'project', space: 'work', name: 'Billing', summary: '' },
      { id: 'p1', kind: 'project', space: 'work', name: 'Mobile', summary: 'The phone app.' },
    ]);
    expect(names(book, 'p1')).toEqual([
      ['product', 'Construct', 'd1'],
      ['activity', 'Development', 'time-tracker:activity:Development'],
    ]);
  });

  it('leave out a project the profile does not hold: it may be a folder', () => {
    const book = buildBook(
      [
        { entity_kind: 'project', facts: [node('p1', 'project', 'Mobile')] },
        { entity_kind: 'product', facts: [node('d1', 'product', 'Construct')] },
      ],
      trackedOf([
        task('knowledge-twin-pm', 'Planning', 90, 'Construct'),
        task('Mobile', 'Planning', 20, 'Construct'),
      ]),
    );
    expect(names(book, 'd1')).toEqual([['project', 'Mobile', 'p1']]);
    expect(names(book, 'time-tracker:activity:Planning')).toEqual([['project', 'Mobile', 'p1']]);
  });

  it('leave out work under no activity', () => {
    const book = buildBook(categories, trackedOf([task('Rolos', 'Not classified', 10)]));
    expect(names(book, 'p1')).toEqual([]);
  });

  it('join those of the profile, each once', () => {
    const book = buildBook(categories, week);
    const own = [
      { id: 'a1', kind: 'activity', space: 'work', name: 'code review', summary: '' },
      { id: 'u1', kind: 'person', space: 'work', name: 'Ana', summary: '' },
    ] as const;
    expect(relatedOf(book, 'p1', own).map((one) => [one.name, one.id])).toEqual([
      ['Ana', 'u1'],
      ['Code review', 'a1'],
    ]);
    // One the Time tracker did not count has the profile's alone.
    expect(relatedOf(book, 'p2', own).map((one) => one.id)).toEqual(['u1', 'a1']);
    expect(relatedOf(buildBook(categories), 'p1', own).map((one) => one.id)).toEqual(['u1', 'a1']);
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
    const read = await readTracked(new Date(2026, 10, 26, 12), createRendererClient());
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
    expect(await readTracked(new Date(), createRendererClient())).toEqual({ kind: 'none' });
    agent({ document: { ok: true, document: null } });
    expect(await readTracked(new Date(), createRendererClient())).toEqual({ kind: 'none' });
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
    expect(await readTracked(new Date(), createRendererClient())).toEqual({
      kind: 'failed',
      reason,
    });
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

  it('is active when the Time tracker counted it this week, from Monday to Saturday', () => {
    const counted = trackedOf([{ ...task('Mobile', 'Planning', 50), thisWeek: 50 }]);
    const activeOn = (day: Date) => {
      const book = buildBook([], counted);
      const thing = book.things.find((one) => one.id === 'time-tracker:project:Mobile');
      return cardOf(thing as NonNullable<typeof thing>, book, day).active;
    };
    expect(activeOn(new Date('2026-12-05T12:00:00'))).toBe(true);
    // On Sunday the week's first day is six days back: it may be older than five days.
    expect(activeOn(new Date('2026-12-06T12:00:00'))).toBe(false);
  });

  it('is not active when it was counted last week only, and shows no date nor finished step', () => {
    const card = cardFor('time-tracker:project:Mobile');
    expect(card?.active).toBe(false);
    expect(card?.lastWorked).toBeNull();
  });
});
