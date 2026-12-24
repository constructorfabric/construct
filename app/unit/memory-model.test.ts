import { describe, expect, it } from 'vitest';
import type { ProfileCategory, ProfileNode, ProfileNodeFact } from '../src/memory-protocol';
import {
  agoText,
  buildBook,
  cardOf,
  countDue,
  commitmentOf,
  dueMark,
  isThingKind,
  parseDay,
  pageOf,
  tabsOf,
  thingsOf,
  withOwned,
} from '../src/ui/memory-model';
import type { Thing } from '../src/ui/memory-model';

/** Noon on Wednesday 26 Nov 2026, local time. */
const now = new Date(2026, 10, 26, 12, 0, 0);

function fact(
  id: string,
  kind: string,
  value: Record<string, string | boolean>,
  owner?: string,
  storedAt = '2026-11-26T10:00:00Z',
): ProfileNodeFact {
  return {
    entity_kind: kind,
    fact_id: id,
    property: kind,
    value,
    ...(owner === undefined ? {} : { owner }),
    stored_at: storedAt,
  };
}

function categories(...facts: ProfileNodeFact[]): ProfileCategory[] {
  const kinds = [...new Set(facts.map((one) => one.entity_kind))];
  return kinds.map((kind) => ({
    entity_kind: kind,
    facts: facts.filter((one) => one.entity_kind === kind),
  }));
}

const project = fact('p', 'project', { name: 'Construct onboarding', status: 'Active' });
const priya = fact('priya', 'person', { name: 'Priya Shah', space: 'work' });

describe('the rows of a thing page', () => {
  const rowsOf = (kind: string, value: Record<string, string>) =>
    pageOf({ node: fact('x', kind, value), owned: [], neighbours: [], learned_from: [] }, now).rows;

  it('drops the field that named the thing, and keeps a field that only repeats the name', () => {
    expect(rowsOf('preference', { text: 'Small pull requests', size: '3' })).toEqual([
      { label: 'Size', value: '3' },
    ]);
    expect(rowsOf('project', { name: 'Hike', location: 'Hike' })).toEqual([
      { label: 'Location', value: 'Hike' },
    ]);
  });
});

describe('a kind a read added, besides the tabs', () => {
  it('names a node by its title, label or text when it has no name', () => {
    const book = buildBook(
      categories(
        fact('t', 'preference', { text: 'Prefers small pull requests' }),
        fact('l', 'habit', { label: 'Morning review', space: 'personal' }),
      ),
    );
    expect(book.things.map((thing) => thing.name).sort()).toEqual([
      'Morning review',
      'Prefers small pull requests',
    ]);
  });

  it('keeps a node an unlisted kind owns as an entry of its owner, not as a thing', () => {
    const book = buildBook(
      categories(project, fact('n', 'note', { name: 'Remember' }, 'p', '2026-11-27T10:00:00Z')),
    );
    expect(book.things).toHaveLength(1);
    expect(book.entries.get('p')?.map((one) => one.fact_id)).toEqual(['n']);
    expect(cardOf(book.things[0] as Thing, book, now).changed).toEqual(
      new Date('2026-11-27T10:00:00Z'),
    );
  });

  it('gives the work kinds a tab in Personal after the personal ones', () => {
    const book = buildBook(
      categories(
        fact('h', 'project', { name: 'Hike', space: 'personal' }),
        fact('t', 'team', { name: 'Band', space: 'personal' }),
        fact('c', 'club', { name: 'Chess', space: 'personal' }),
      ),
    );
    expect(tabsOf(book, 'personal').map((tab) => tab.kind)).toEqual(['project', 'club', 'team']);
  });

  it('lists a related thing of an added kind on the page of a thing', () => {
    const node: ProfileNode = {
      node: project,
      owned: [],
      neighbours: [
        {
          link: 'prefers',
          neighbours: [
            {
              direction: 'out',
              fields: {},
              node: fact('b', 'preference', { name: 'Small pull requests' }),
            },
          ],
        },
      ],
      learned_from: [],
    };
    expect(pageOf(node, now).related.map((one) => one.name)).toEqual(['Small pull requests']);
  });
});

describe('a kind a read added', () => {
  const book = buildBook(
    categories(
      project,
      fact('b', 'preference', { name: 'Small pull requests', summary: 'Keep each one reviewable' }),
      fact('a', 'habit', { name: 'Morning review', space: 'personal' }),
      fact('z', 'ritual', { name: 'Friday demo' }),
      fact('n', 'note', { size: '3' }),
      fact('c', 'commitment', { text: 'Send it' }, 'p'),
    ),
  );

  it('gets a tab after the known kinds, the added kinds by name', () => {
    expect(tabsOf(book, 'work')).toEqual([
      { kind: 'project', count: 1 },
      { kind: 'preference', count: 1 },
      { kind: 'ritual', count: 1 },
    ]);
    expect(tabsOf(book, 'personal')).toEqual([{ kind: 'habit', count: 1 }]);
    expect(thingsOf(book, 'work', 'preference', '').map((thing) => thing.name)).toEqual([
      'Small pull requests',
    ]);
  });

  it('never lists an entry, a source or a node with no name as a thing', () => {
    expect(isThingKind('preference')).toBe(true);
    expect(isThingKind('commitment')).toBe(false);
    expect(isThingKind('me')).toBe(false);
    expect(book.things).toHaveLength(4);
  });
});

describe('the tabs and the things', () => {
  const book = buildBook(
    categories(
      project,
      priya,
      fact('mia', 'person', { name: 'Mia', space: 'personal' }),
      fact('team', 'team', { name: 'Design' }),
      fact('hike', 'project', { name: 'Hike', space: 'personal' }),
      fact('c', 'commitment', { text: 'Send it', kind: 'promise' }, 'p'),
      fact('src', 'source', { tool: 'Zulip', label: 'x' }),
    ),
  );

  it('counts the kinds each space has, in the order of the page, and only the ones with things', () => {
    expect(tabsOf(book, 'work')).toEqual([
      { kind: 'project', count: 1 },
      { kind: 'team', count: 1 },
      { kind: 'person', count: 1 },
    ]);
    expect(tabsOf(book, 'personal')).toEqual([
      { kind: 'person', count: 1 },
      { kind: 'project', count: 1 },
    ]);
  });

  it('counts a thing without a space as work, and never lists an entry or a source as a thing', () => {
    expect(book.things.map((thing) => thing.name).sort()).toEqual([
      'Construct onboarding',
      'Design',
      'Hike',
      'Mia',
      'Priya Shah',
    ]);
  });

  it('searches by name, ignoring case', () => {
    expect(thingsOf(book, 'work', 'person', 'PRI').map((thing) => thing.name)).toEqual([
      'Priya Shah',
    ]);
    expect(thingsOf(book, 'work', 'person', 'zzz')).toEqual([]);
    expect(thingsOf(book, 'work', 'person', '  ')).toHaveLength(1);
  });
});

describe('the due marks', () => {
  const commitment = (due: string, done = false) =>
    commitmentOf(fact('c', 'commitment', { text: 'T', kind: 'action', due, done })) as NonNullable<
      ReturnType<typeof commitmentOf>
    >;

  it.each([
    ['2026-11-23', 'overdue', 'Overdue · was due 23 Nov'],
    ['2026-11-26', 'soon', 'Due today'],
    ['2026-11-27', 'soon', 'Due tomorrow'],
    ['2026-11-28', 'soon', 'Due in 2 days · 28 Nov'],
    ['2026-12-10', 'later', 'Due 10 Dec'],
  ])('marks %s', (due, tone, text) => {
    expect(dueMark(commitment(due), now)).toEqual({ tone, text });
  });

  it('marks a done commitment as done, whatever its day', () => {
    expect(dueMark(commitment('2026-11-01', true), now)).toEqual({ tone: 'done', text: 'Done' });
  });

  it('counts the open ones overdue and due in the next two days', () => {
    expect(
      countDue(
        [
          commitment('2026-11-01'),
          commitment('2026-11-01', true),
          commitment('2026-11-26'),
          commitment('2026-11-28'),
          commitment('2026-11-29'),
        ],
        now,
      ),
    ).toEqual({ overdue: 1, dueSoon: 2 });
  });
});

describe('the card of a thing', () => {
  it('shows the next open commitment, the latest decision, the counts and the last change', () => {
    const book = buildBook(
      categories(
        project,
        fact('c1', 'commitment', { text: 'Later', kind: 'action', due: '2026-12-10' }, 'p'),
        fact(
          'c2',
          'commitment',
          { text: 'Send the interview script', kind: 'promise', due: '2026-11-28' },
          'p',
        ),
        fact(
          'c3',
          'commitment',
          { text: 'Old', kind: 'action', due: '2026-11-01' },
          'p',
          '2026-11-20T10:00:00Z',
        ),
        fact('c4', 'commitment', { text: 'Finished', kind: 'action', done: true }, 'p'),
        fact('d1', 'decision', { text: 'Old decision', date: '2026-11-01' }, 'p'),
        fact('d2', 'decision', { text: 'New decision', date: '2026-11-23' }, 'p'),
        fact('q', 'question', { text: 'Why?' }, 'p', '2026-11-26T11:30:00Z'),
      ),
    );
    const [thing] = book.things;
    const card = cardOf(thing as NonNullable<typeof thing>, book, now);
    // The earliest open one that is fresh: "Old" is overdue by more than two weeks, so it is left
    // to the page and the counts.
    expect(card.next).toEqual({
      text: 'Send the interview script',
      mark: { tone: 'soon', text: 'Due in 2 days · 28 Nov' },
    });
    expect(card.lastWorked).toBe('Finished');
    expect(card.counts).toEqual({ overdue: 1, dueSoon: 1 });
    expect(card.changed.toISOString()).toBe('2026-11-26T11:30:00.000Z');
  });

  it('takes as next one overdue by up to two weeks, or the newest without a day stored in them', () => {
    const next = (...facts: ProfileNodeFact[]) => {
      const book = buildBook(categories(project, ...facts));
      return cardOf(book.things[0] as NonNullable<(typeof book.things)[0]>, book, now).next?.text;
    };
    const undated = (id: string, text: string, stored: string) =>
      fact(id, 'commitment', { text, kind: 'action' }, 'p', stored);
    expect(
      next(
        fact(
          'c1',
          'commitment',
          { text: 'Two weeks late', kind: 'action', due: '2026-11-12' },
          'p',
        ),
      ),
    ).toBe('Two weeks late');
    expect(
      next(
        undated('c1', 'Older', '2026-11-20T10:00:00Z'),
        undated('c2', 'Newer', '2026-11-25T10:00:00Z'),
        undated('c3', 'Stale', '2026-11-01T10:00:00Z'),
      ),
    ).toBe('Newer');
    expect(
      next(
        undated('c1', 'Stale', '2026-11-01T10:00:00Z'),
        fact('c2', 'commitment', { text: 'Long late', kind: 'action', due: '2026-11-11' }, 'p'),
      ),
    ).toBeUndefined();
  });

  it('has no next and no finished step for a thing that owns nothing', () => {
    const book = buildBook(categories(project));
    const card = cardOf(book.things[0] as NonNullable<(typeof book.things)[0]>, book, now);
    expect(card.next).toBeNull();
    expect(card.lastWorked).toBeNull();
    expect(card.counts).toEqual({ overdue: 0, dueSoon: 0 });
  });
});

describe('how long ago', () => {
  it.each([
    [0, 'Just now'],
    [5 * 60_000, '5 min ago'],
    [2 * 3_600_000, '2 h ago'],
    [30 * 3_600_000, 'Yesterday'],
    [3 * 86_400_000, '3 days ago'],
    [9 * 86_400_000, 'Last week'],
    [21 * 86_400_000, '3 weeks ago'],
  ])('says %i ms as %s', (ago, text) => {
    expect(agoText(new Date(now.getTime() - ago), now)).toBe(text);
  });
});

describe('the page of a thing', () => {
  const node: ProfileNode = {
    node: project,
    owned: [
      fact(
        'c1',
        'commitment',
        { text: 'Review the loader', kind: 'action', due: '2026-11-27' },
        'p',
      ),
      fact(
        'c2',
        'commitment',
        { text: 'Send the interview script', kind: 'promise', due: '2026-11-28' },
        'p',
      ),
      fact('c3', 'commitment', { text: 'Thank Lena', kind: 'follow-up', done: true }, 'p'),
      // The answered one comes first in the gear's list, so the sort has work to do.
      fact('q2', 'question', { text: 'Closed?', answer: 'Yes' }, 'p'),
      fact('q1', 'question', { text: 'Open?' }, 'p'),
      fact('m', 'metric', { label: 'Time to first answer', value: '7 min' }, 'p'),
    ],
    neighbours: [
      {
        link: 'works_on',
        neighbours: [
          { direction: 'in', fields: { task: 'Loader screens', since: '2026-11-22' }, node: priya },
        ],
      },
      {
        link: 'about',
        neighbours: [
          {
            direction: 'out',
            fields: {},
            node: fact('prod', 'product', { name: 'Construct' }),
          },
          {
            direction: 'out',
            fields: {},
            node: fact('src', 'source', { tool: 'Zulip', label: 'x' }),
          },
        ],
      },
    ],
    learned_from: [{ tool: 'Claude Code', count: 18 }],
  };

  it('puts the commitments in their sections, the people who work on it apart, and the rest as related', () => {
    const page = pageOf(node, now);
    expect(page.actions.map((one) => one.text)).toEqual(['Review the loader']);
    expect(page.promises.map((one) => one.text)).toEqual(['Send the interview script']);
    expect(page.followUps.map((one) => one.done)).toEqual([true]);
    expect(page.working).toEqual([
      { id: 'priya', name: 'Priya Shah', what: 'Loader screens', since: new Date(2026, 10, 22) },
    ]);
    // A source is not a thing: no page of its own, so not listed.
    expect(page.related.map((one) => one.name)).toEqual(['Construct']);
    expect(page.metrics.map((one) => one.value)).toEqual(['7 min']);
    expect(page.counts).toEqual({ overdue: 0, dueSoon: 2 });
    expect(page.learnedFrom).toEqual([{ tool: 'Claude Code', count: 18 }]);
  });

  it('lists the open questions before the answered ones', () => {
    expect(pageOf(node, now).questions.map((one) => one.text)).toEqual(['Open?', 'Closed?']);
  });

  it('gives a person their team and their projects as rows, and the project as related', () => {
    const page = pageOf(
      {
        node: priya,
        owned: [],
        neighbours: [
          { link: 'works_on', neighbours: [{ direction: 'out', fields: {}, node: project }] },
          {
            link: 'member_of',
            neighbours: [
              { direction: 'out', fields: {}, node: fact('t', 'team', { name: 'Design' }) },
            ],
          },
        ],
        learned_from: [],
      },
      now,
    );
    expect(page.rows).toEqual([
      { label: 'Team', value: 'Design' },
      { label: 'Works on', value: 'Construct onboarding' },
    ]);
    expect(page.related.map((one) => one.name)).toEqual(['Construct onboarding', 'Design']);
    expect(page.working).toEqual([]);
  });
});

describe('what goes with a forgotten thing', () => {
  const cats = categories(
    project,
    priya,
    fact('c1', 'commitment', { text: 'A' }, 'p'),
    fact('t1', 'ticket', { id: 'X-1' }, 'c1'),
    fact('d1', 'decision', { text: 'B' }, 'priya'),
  );

  it('takes what it owns, however deep, and nothing else', () => {
    expect([...withOwned(cats, 'p')].sort()).toEqual(['c1', 'p', 't1']);
  });

  it('takes only itself when it owns nothing', () => {
    expect([...withOwned(cats, 'd1')]).toEqual(['d1']);
  });
});

describe('days', () => {
  it('reads a day that exists', () => {
    expect(parseDay('2026-11-30')).toEqual(new Date(2026, 10, 30));
    expect(parseDay('2028-02-29')).toEqual(new Date(2028, 1, 29));
  });

  it.each([
    '2026-11-31',
    '2026-02-29',
    '2026-02-31',
    '2026-13-01',
    '2026-00-10',
    '2026-11-00',
    'soon',
    '',
  ])('reads %s as no day, not as another day', (text) => {
    expect(parseDay(text)).toBeNull();
  });
});

describe('the label of a kind the page has no name for', () => {
  it('is the kind with a capital, and a plural on the tab', async () => {
    const { kindNoun, tabLabel } = await import('../src/ui/memory-text');
    expect(kindNoun('ritual', 'work')).toBe('Ritual');
    expect(tabLabel('ritual', 'work')).toBe('Rituals');
    expect(tabLabel('news', 'work')).toBe('News');
    expect(tabLabel('preference', 'work')).toBe('Preferences');
  });
});

describe('which projects are active', () => {
  const noStatus = (name: string, status: string, storedAt: string) =>
    fact('p', 'project', status === '' ? { name } : { name, status }, undefined, storedAt);
  const activeAt = (stored: string, status = '', ...owned: ProfileNodeFact[]) => {
    const book = buildBook(categories(noStatus('Mobile', status, stored), ...owned));
    return cardOf(book.things[0] as Thing, book, now).active;
  };

  it('is a project worked on in the last five calendar days', () => {
    expect(activeAt('2026-11-21T08:00:00')).toBe(true);
    expect(activeAt('2026-11-20T23:00:00')).toBe(false);
  });

  it('is a project with a planned next action, however long ago it was worked on', () => {
    const next = fact(
      'c',
      'commitment',
      { text: 'Ship it', kind: 'action', due: '2026-11-28' },
      'p',
    );
    expect(activeAt('2026-10-01T08:00:00', '', next)).toBe(true);
  });

  it('is not a paused or blocked project', () => {
    expect(activeAt('2026-11-26T08:00:00', 'Paused')).toBe(false);
    expect(activeAt('2026-11-26T08:00:00', ' blocked ')).toBe(false);
  });

  it('is only ever a project', () => {
    const book = buildBook(categories(priya));
    expect(cardOf(book.things[0] as Thing, book, now).active).toBe(false);
  });
});

describe('a personal fact under its key', () => {
  it('lists in Personal under its key with the fact as its line, though the person owns it', () => {
    const book = buildBook(
      categories(
        fact('m', 'me', { name: 'Dana' }),
        fact('f', 'fact', { label: 'Home City', value: 'Berlin' }, 'm'),
      ),
    );
    expect(tabsOf(book, 'personal')).toEqual([{ kind: 'fact', count: 1 }]);
    expect(tabsOf(book, 'work')).toEqual([]);
    expect(
      thingsOf(book, 'personal', 'fact', '').map((thing) => [thing.name, thing.summary]),
    ).toEqual([['Home City', 'Berlin']]);
  });
});
