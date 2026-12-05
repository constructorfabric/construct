import { differenceInCalendarDays, format, startOfDay } from 'date-fns';
import type {
  JsonValue,
  NodeFields,
  ProfileCategory,
  ProfileNode,
  ProfileNodeFact,
} from '../memory-protocol';
import { t } from '../translation';
import { sameName } from './memory-tracker';
import type { Tracked } from './memory-tracker';

/** A sorted copy. */
function sorted<T>(items: readonly T[], compare: (first: T, second: T) => number): T[] {
  return [...items].sort(compare);
}

export type Space = 'work' | 'personal';

/** The kinds the page knows, in the order it shows their tabs; a kind a read adds comes after. */
export const tabKinds: Readonly<Record<Space, readonly string[]>> = {
  work: ['project', 'product', 'activity', 'team', 'competitor', 'person', 'customer', 'partner'],
  personal: ['person', 'project', 'activity'],
};

/** The kinds of the entries a thing owns, and of the sources, which show on its page, not as things. */
const entryKinds: ReadonlySet<string> = new Set([
  'commitment',
  'decision',
  'question',
  'metric',
  'source',
]);

/** The kinds of the things the person works with, which a page of their own opens: all but the entries and `me`. */
export function isThingKind(kind: string): boolean {
  return kind !== 'me' && !entryKinds.has(kind);
}

const knownKinds: ReadonlySet<string> = new Set([...tabKinds.work, ...tabKinds.personal]);

/** The fields a node of a kind the page does not know may name itself by, in order. */
const nameFields = ['name', 'title', 'label', 'text'] as const;

/** The field a node is named by: `name`, else the first other field of a name's kind that has text. */
function nameKey(fields: NodeFields): string | null {
  return nameFields.find((key) => textOf(fields, key) !== '') ?? null;
}

/** The name of a node, `''` when it has none. */
function nameOf(fields: NodeFields): string {
  const key = nameKey(fields);
  return key === null ? '' : textOf(fields, key);
}

/** A node of a kind the page does not know and that no thing owns lists as a thing when it has a name. */
function isListed(fact: ProfileNodeFact): boolean {
  return (
    isThingKind(fact.entity_kind) &&
    (knownKinds.has(fact.entity_kind) || (fact.owner === undefined && nameOf(fact.value) !== ''))
  );
}

/** What the text of a field says: its text, or `''` when it holds no text or number. */
export function textOf(fields: NodeFields, key: string): string {
  const value = fields[key];
  return typeof value === 'string' ? value : typeof value === 'number' ? String(value) : '';
}

/** The plain name of a key: the key with spaces and a capital. */
export function fieldName(key: string): string {
  const spaced = key.replaceAll(/[_-]+/g, ' ').trim();
  return spaced === '' ? key : spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

/** A thing with no `space` counts as work. */
export function spaceOf(node: ProfileNodeFact): Space {
  return node.value.space === 'personal' ? 'personal' : 'work';
}

/** What the page shows of one thing: its name and what the profile read gives with it. */
export interface Thing {
  readonly id: string;
  readonly kind: string;
  readonly name: string;
  readonly space: Space;
  readonly status: string;
  readonly summary: string;
  readonly storedAt: Date;
  /** From the Time tracker alone, with no node of the profile behind it, so it has no page. */
  readonly unstored?: boolean;
}

export function thingOf(node: ProfileNodeFact): Thing {
  const { value } = node;
  return {
    id: node.fact_id,
    kind: node.entity_kind,
    name: nameOf(value),
    space: spaceOf(node),
    // A person has no status: what they do is the line under their name.
    status: textOf(value, 'status') || textOf(value, 'profession'),
    summary: textOf(value, 'summary') || textOf(value, 'description'),
    storedAt: new Date(node.stored_at),
  };
}

export type CommitmentKind = 'action' | 'promise' | 'follow-up';

export interface Commitment {
  readonly id: string;
  readonly kind: CommitmentKind;
  readonly text: string;
  /** The due day, as a local date. */
  readonly due: Date | null;
  readonly done: boolean;
  readonly storedAt: Date;
}

export interface Decision {
  readonly id: string;
  readonly text: string;
  /** When it was decided; the day it was stored when the gear has no date. */
  readonly date: Date;
}

export interface Question {
  readonly id: string;
  readonly text: string;
  readonly askedAt: Date;
  readonly answer: string;
}

export interface Metric {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly note: string;
}

/** A day written `YYYY-MM-DD`, as a local date; `null` for anything else. */
export function parseDay(text: string): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (match === null) {
    return null;
  }
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(year, month - 1, day);
  // A day that does not exist (31 Nov, month 13) would roll over into another one: it is no day.
  date.setFullYear(year);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day
    ? date
    : null;
}

function commitmentKind(value: string): CommitmentKind {
  return value === 'promise' || value === 'follow-up' ? value : 'action';
}

export function commitmentOf(node: ProfileNodeFact): Commitment | null {
  const text = textOf(node.value, 'text');
  return text === ''
    ? null
    : {
        id: node.fact_id,
        kind: commitmentKind(textOf(node.value, 'kind')),
        text,
        due: parseDay(textOf(node.value, 'due')),
        done: node.value.done === true,
        storedAt: new Date(node.stored_at),
      };
}

export function decisionOf(node: ProfileNodeFact): Decision | null {
  const text = textOf(node.value, 'text');
  return text === ''
    ? null
    : {
        id: node.fact_id,
        text,
        date: parseDay(textOf(node.value, 'date')) ?? startOfDay(new Date(node.stored_at)),
      };
}

export function questionOf(node: ProfileNodeFact): Question | null {
  const text = textOf(node.value, 'text');
  return text === ''
    ? null
    : {
        id: node.fact_id,
        text,
        askedAt: parseDay(textOf(node.value, 'asked_at')) ?? startOfDay(new Date(node.stored_at)),
        answer: textOf(node.value, 'answer'),
      };
}

export function metricOf(node: ProfileNodeFact): Metric | null {
  const label = textOf(node.value, 'label');
  return label === ''
    ? null
    : {
        id: node.fact_id,
        label,
        value: textOf(node.value, 'value'),
        note: textOf(node.value, 'note'),
      };
}

/** A day is due soon when it falls today or in the next two days. */
export const dueSoonDays = 2;

export type DueTone = 'overdue' | 'soon' | 'later' | 'done';

export interface DueMark {
  readonly tone: DueTone;
  readonly text: string;
}

/** A day as the page writes it: "23 Nov", with the year when it is not this year's. */
export function dayText(day: Date, today: Date): string {
  return format(day, day.getFullYear() === today.getFullYear() ? 'd MMM' : 'd MMM yyyy');
}

/** The mark of a commitment: how its due day stands against today. `null` for a done one with no day. */
export function dueMark(commitment: Commitment, now: Date): DueMark | null {
  if (commitment.done) {
    return { tone: 'done', text: t('MemoryPage.Due.Done') };
  }
  if (commitment.due === null) {
    return null;
  }
  const today = startOfDay(now);
  const days = differenceInCalendarDays(commitment.due, today);
  const date = dayText(commitment.due, today);
  if (days < 0) {
    return { tone: 'overdue', text: t('MemoryPage.Due.Overdue', { date }) };
  }
  if (days === 0) {
    return { tone: 'soon', text: t('MemoryPage.Due.Today') };
  }
  if (days === 1) {
    return { tone: 'soon', text: t('MemoryPage.Due.Tomorrow') };
  }
  if (days <= dueSoonDays) {
    return { tone: 'soon', text: t('MemoryPage.Due.InDays', { days, date }) };
  }
  return { tone: 'later', text: t('MemoryPage.Due.Later', { date }) };
}

export interface Counts {
  readonly overdue: number;
  readonly dueSoon: number;
}

/** The open commitments that are overdue, and those due today or in the next two days. */
export function countDue(commitments: readonly Commitment[], now: Date): Counts {
  let overdue = 0;
  let dueSoon = 0;
  const today = startOfDay(now);
  for (const commitment of commitments) {
    if (commitment.done || commitment.due === null) {
      continue;
    }
    const days = differenceInCalendarDays(commitment.due, today);
    if (days < 0) {
      overdue += 1;
    } else if (days <= dueSoonDays) {
      dueSoon += 1;
    }
  }
  return { overdue, dueSoon };
}

/** Open ones first, the earliest due day first, then the done ones, the newest first. */
export function byUrgency(commitments: readonly Commitment[]): Commitment[] {
  return sorted(commitments, (first, second) => {
    if (first.done !== second.done) {
      return first.done ? 1 : -1;
    }
    if (first.done) {
      return second.storedAt.getTime() - first.storedAt.getTime();
    }
    if (first.due !== null && second.due !== null) {
      return first.due.getTime() - second.due.getTime();
    }
    return first.due === null ? (second.due === null ? 0 : 1) : -1;
  });
}

/** The newest first. */
export function newestDecisions(decisions: readonly Decision[]): Decision[] {
  return sorted(decisions, (first, second) => second.date.getTime() - first.date.getTime());
}

/** The profile as the page reads it: the things, and the entries each one owns. */
export interface Book {
  readonly things: readonly Thing[];
  readonly entries: ReadonlyMap<string, readonly ProfileNodeFact[]>;
}

/** The kinds whose things are the ones the Time tracker counts, under its names. */
const countedKinds = ['project', 'activity'] as const;

/**
 * The work things of the kinds the Time tracker counts, made to tell its story: those the week did
 * not count leave, those it counted that the profile lacks come in as things with no page, and each
 * one that stays takes the name the Time tracker gives it.
 */
function inLineWith(things: readonly Thing[], tracked: Tracked): Thing[] {
  const rest = things.filter(
    (thing) => thing.space !== 'work' || !countedKinds.some((kind) => kind === thing.kind),
  );
  for (const kind of countedKinds) {
    const names = kind === 'project' ? tracked.projects : tracked.activities;
    const profile = things.filter((thing) => thing.kind === kind && thing.space === 'work');
    // A name of the Time tracker takes the entry of the profile that has it exactly; the names
    // left take, by the letters in any case, an entry no name has taken. Each entry serves one name.
    const taken = new Map<string, Thing>();
    const used = new Set<Thing>();
    const take = (matches: (thing: Thing, name: string) => boolean): void => {
      for (const name of names) {
        const found = taken.has(name)
          ? undefined
          : profile.find((thing) => !used.has(thing) && matches(thing, name));
        if (found !== undefined) {
          taken.set(name, found);
          used.add(found);
        }
      }
    };
    take((thing, name) => thing.name === name);
    take((thing, name) => sameName(thing.name) === sameName(name));
    for (const name of names) {
      const known = taken.get(name);
      rest.push(
        known === undefined
          ? {
              id: `time-tracker:${kind}:${name}`,
              kind,
              name,
              space: 'work',
              status: '',
              summary: '',
              // Nothing was stored; the card shows no time of change.
              storedAt: new Date(0),
              unstored: true,
            }
          : { ...known, name },
      );
    }
  }
  return rest;
}

/**
 * `tracked` is what the Time tracker counted in its week, or `null` when it cannot say; the
 * projects and activities of the work space are then the ones it counted, under its names.
 */
export function buildBook(
  categories: readonly ProfileCategory[],
  tracked: Tracked | null = null,
): Book {
  const things: Thing[] = [];
  const entries = new Map<string, ProfileNodeFact[]>();
  for (const category of categories) {
    for (const fact of category.facts) {
      if (isListed(fact)) {
        things.push(thingOf(fact));
      } else if (fact.owner !== undefined) {
        const list = entries.get(fact.owner) ?? [];
        list.push(fact);
        entries.set(fact.owner, list);
      }
    }
  }
  return { things: tracked === null ? things : inLineWith(things, tracked), entries };
}

/** The tabs of a space: the kinds it has things of, with counts; known kinds first, then the others by name. */
export function tabsOf(
  book: Book,
  space: Space,
): { readonly kind: string; readonly count: number }[] {
  const counts = new Map<string, number>();
  for (const thing of book.things) {
    if (thing.space === space) {
      counts.set(thing.kind, (counts.get(thing.kind) ?? 0) + 1);
    }
  }
  const known = tabKinds[space];
  const kinds = [
    ...known.filter((kind) => counts.has(kind)),
    ...[...counts.keys()]
      .filter((kind) => !known.includes(kind))
      .sort((a, b) => a.localeCompare(b)),
  ];
  return kinds.map((kind) => ({ kind, count: counts.get(kind) ?? 0 }));
}

/** The things of one tab whose name holds the search text, in the order of their names. */
export function thingsOf(book: Book, space: Space, kind: string, search: string): Thing[] {
  const wanted = search.trim().toLocaleLowerCase();
  return sorted(
    book.things.filter(
      (thing) =>
        thing.kind === kind &&
        thing.space === space &&
        (wanted === '' || sameName(thing.name).includes(wanted)),
    ),
    (first, second) => first.name.localeCompare(second.name),
  );
}

export interface Card {
  readonly thing: Thing;
  readonly next: { readonly text: string; readonly mark: DueMark | null } | null;
  readonly decided: { readonly text: string; readonly day: string } | null;
  readonly counts: Counts;
  /** The latest time the thing or one of its entries changed. */
  readonly changed: Date;
}

/** What the card of a thing shows, from the profile read alone. */
export function cardOf(thing: Thing, book: Book, now: Date): Card {
  const owned = book.entries.get(thing.id) ?? [];
  const commitments = owned.flatMap((node) => {
    const commitment = node.entity_kind === 'commitment' ? commitmentOf(node) : null;
    return commitment === null ? [] : [commitment];
  });
  const decisions = owned.flatMap((node) => {
    const decision = node.entity_kind === 'decision' ? decisionOf(node) : null;
    return decision === null ? [] : [decision];
  });
  const [next] = byUrgency(commitments.filter((commitment) => !commitment.done));
  const [decision] = newestDecisions(decisions);
  const changed = owned.reduce(
    (latest, node) => Math.max(latest, Date.parse(node.stored_at)),
    thing.storedAt.getTime(),
  );
  return {
    thing,
    next: next === undefined ? null : { text: next.text, mark: dueMark(next, now) },
    decided:
      decision === undefined
        ? null
        : { text: decision.text, day: dayText(decision.date, startOfDay(now)) },
    counts: countDue(commitments, now),
    changed: new Date(changed),
  };
}

/** How long ago a time was, in short words: "2 h ago", "Yesterday", "Last week". */
export function agoText(time: Date, now: Date): string {
  const minutes = Math.max(0, Math.floor((now.getTime() - time.getTime()) / 60_000));
  if (minutes < 1) {
    return t('MemoryPage.Ago.Now');
  }
  if (minutes < 60) {
    return t('MemoryPage.Ago.Minutes', { count: minutes });
  }
  if (minutes < 24 * 60) {
    return t('MemoryPage.Ago.Hours', { count: Math.floor(minutes / 60) });
  }
  const days = differenceInCalendarDays(now, time);
  if (days <= 1) {
    return t('MemoryPage.Ago.Yesterday');
  }
  if (days < 7) {
    return t('MemoryPage.Ago.Days', { count: days });
  }
  if (days < 14) {
    return t('MemoryPage.Ago.LastWeek');
  }
  if (days < 60) {
    return t('MemoryPage.Ago.Weeks', { count: Math.floor(days / 7) });
  }
  return format(time, 'd MMM yyyy');
}

/** What a thing's page shows, from one node read. */
export interface ThingPage {
  readonly thing: Thing;
  readonly counts: Counts;
  /** The latest time the thing or one of its entries changed. */
  readonly changed: Date;
  /** The fields besides the name, the status and the summary, and what the links add, as rows. */
  readonly rows: readonly { readonly label: string; readonly value: string }[];
  readonly actions: readonly Commitment[];
  readonly promises: readonly Commitment[];
  readonly followUps: readonly Commitment[];
  readonly decisions: readonly Decision[];
  readonly questions: readonly Question[];
  readonly metrics: readonly Metric[];
  /** The people who work on the thing, with the role and the task of each. */
  readonly working: readonly Working[];
  /** The things linked to this one that a page of their own opens, but for those listed above. */
  readonly related: readonly Related[];
  readonly learnedFrom: readonly { readonly tool: string; readonly count: number }[];
}

export interface Working {
  readonly id: string;
  readonly name: string;
  /** What the person does on it: the task, else the role. */
  readonly what: string;
  readonly since: Date | null;
}

export interface Related {
  readonly id: string;
  readonly kind: string;
  readonly space: Space;
  readonly name: string;
  readonly summary: string;
}

const shownFields = new Set(['name', 'status', 'summary', 'description', 'space']);

function scalarText(value: JsonValue | undefined): string {
  return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
}

/** The link kind whose people the page lists under "Who is working on what", not under "Related". */
const worksOn = 'works_on';

function ownedOf<T>(
  node: ProfileNode,
  kind: string,
  read: (fact: ProfileNodeFact) => T | null,
): T[] {
  return node.owned.flatMap((fact) => {
    const one = fact.entity_kind === kind ? read(fact) : null;
    return one === null ? [] : [one];
  });
}

export function pageOf(node: ProfileNode, now: Date): ThingPage {
  const thing = thingOf(node.node);
  const commitments = ownedOf(node, 'commitment', commitmentOf);
  const urgent = byUrgency(commitments);
  const working: Working[] = [];
  const related = new Map<string, Related>();
  const named = (link: string, direction: string): string =>
    node.neighbours
      .filter((group) => group.link === link)
      .flatMap((group) => group.neighbours)
      .filter((neighbour) => neighbour.direction === direction)
      .map((neighbour) => textOf(neighbour.node.value, 'name'))
      .filter((name) => name !== '')
      .join(', ');
  for (const group of node.neighbours) {
    for (const neighbour of group.neighbours) {
      const other = neighbour.node;
      if (other.fact_id === thing.id) {
        continue;
      }
      const otherThing = thingOf(other);
      if (
        group.link === worksOn &&
        neighbour.direction === 'in' &&
        other.entity_kind === 'person'
      ) {
        working.push({
          id: other.fact_id,
          name: otherThing.name,
          what: scalarText(neighbour.fields.task) || scalarText(neighbour.fields.role),
          since: parseDay(scalarText(neighbour.fields.since)),
        });
      } else if (isListed(other) || other.entity_kind === 'me') {
        related.set(other.fact_id, {
          id: other.fact_id,
          kind: other.entity_kind,
          space: otherThing.space,
          name: otherThing.name,
          summary: otherThing.summary,
        });
      }
    }
  }
  // The field that gave the thing its name shows as the name, so it is no row.
  const namedBy = nameKey(node.node.value);
  const rows: { label: string; value: string }[] = Object.entries(node.node.value).flatMap(
    ([key, value]) => {
      const text = shownFields.has(key) || key === namedBy ? '' : scalarText(value);
      return text === '' ? [] : [{ label: fieldName(key), value: text }];
    },
  );
  if (thing.kind === 'person') {
    for (const [label, value] of [
      [t('MemoryPage.Row.Team'), named('member_of', 'out')],
      [t('MemoryPage.Row.WorksOn'), named(worksOn, 'out')],
    ] as const) {
      if (value !== '') {
        rows.push({ label, value });
      }
    }
  }
  return {
    thing,
    counts: countDue(commitments, now),
    changed: new Date(
      node.owned.reduce(
        (latest, fact) => Math.max(latest, Date.parse(fact.stored_at)),
        thing.storedAt.getTime(),
      ),
    ),
    rows,
    actions: urgent.filter((commitment) => commitment.kind === 'action'),
    promises: urgent.filter((commitment) => commitment.kind === 'promise'),
    followUps: urgent.filter((commitment) => commitment.kind === 'follow-up'),
    decisions: newestDecisions(ownedOf(node, 'decision', decisionOf)),
    questions: sorted(
      ownedOf(node, 'question', questionOf),
      (first, second) =>
        Number(first.answer !== '') - Number(second.answer !== '') ||
        second.askedAt.getTime() - first.askedAt.getTime(),
    ),
    metrics: ownedOf(node, 'metric', metricOf),
    working: sorted(working, (first, second) => first.name.localeCompare(second.name)),
    related: sorted([...related.values()], (first, second) =>
      first.name.localeCompare(second.name),
    ),
    learnedFrom: node.learned_from,
  };
}

/** A node and the nodes that go with it when it is forgotten: what it owns, however deep. */
export function withOwned(
  categories: readonly ProfileCategory[],
  factId: string,
): ReadonlySet<string> {
  const gone = new Set([factId]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const category of categories) {
      for (const fact of category.facts) {
        if (fact.owner !== undefined && gone.has(fact.owner) && !gone.has(fact.fact_id)) {
          gone.add(fact.fact_id);
          grew = true;
        }
      }
    }
  }
  return gone;
}
