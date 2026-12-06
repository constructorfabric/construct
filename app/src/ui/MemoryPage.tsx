import {
  Alert,
  Badge,
  Button,
  Card,
  CardAction,
  CardContent,
  CardHeader,
  CardTitle,
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
  Heading,
  Input,
  Tabs,
  TabsList,
  TabsTrigger,
  Text,
  ToggleGroup,
  ToggleGroupItem,
} from '@gears-frontx/ui-kit';
import {
  Activity,
  Building2,
  Folder,
  Handshake,
  Package,
  Search,
  Target,
  User,
  Users,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { ComponentType } from 'react';
import type { ReactNode } from 'react';
import { reasonAgentNotRunning, reasonNotReady } from '../memory-protocol';
import type { NodeResult, ProfileNode } from '../memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { DelayedLoader } from './components/DelayedLoader';
import {
  agoText,
  buildBook,
  cardOf,
  isTrackedId,
  tabsOf,
  thingsOf,
  trackedPageOf,
  trackedPartOf,
} from './memory-model';
import type { Book, Card as CardData, PeekList, Space, Thing } from './memory-model';
import { kindNoun, tabLabel, weeksText } from './memory-text';
import { linkedTitle, MemoryTracked } from './MemoryTracked';
import { MemoryThing } from './MemoryThing';
import { trackerTime } from './time-tracker';
import { useMemory } from './useMemory';

function unavailableText(reason: string): string {
  if (reason === reasonAgentNotRunning) {
    return t('MemoryPage.Unavailable.Agent');
  }
  if (reason === reasonNotReady) {
    return t('MemoryPage.Unavailable.NotReady');
  }
  return t('MemoryPage.Unavailable.Other', { reason });
}

function CollectionLine({
  collecting,
  onOpenSettings,
}: {
  readonly collecting: boolean | null;
  readonly onOpenSettings: () => void;
}): ReactNode {
  return (
    <Alert id="memory-collection" data-collecting={String(collecting)}>
      <span className={styles.alertContent}>
        {collecting === null
          ? t('MemoryPage.Collection.Unknown')
          : collecting
            ? t('MemoryPage.Collection.On')
            : t('MemoryPage.Collection.Off')}
        <Button id="memory-open-settings" variant="outline" size="sm" onClick={onOpenSettings}>
          {t('MemoryPage.OpenSettings')}
        </Button>
      </span>
    </Alert>
  );
}

function ForgottenLine({ name }: { readonly name: string }): ReactNode {
  const done = useRef<HTMLDivElement>(null);
  // The forgotten thing's page is gone, so the focus goes to what was done instead of the page's top.
  useEffect(() => {
    done.current?.focus();
  }, [name]);
  return (
    <div id="memory-delete-done" ref={done} tabIndex={-1} className={styles.deleteDone}>
      <Alert role="status">{t('MemoryPage.Forget.Done', { name })}</Alert>
    </div>
  );
}

/** The first entries of a list, and "+N more" when the page has more. */
function peekText<T>(list: PeekList<T>, text: (item: T) => string): string {
  const shown = list.shown.map(text).join(', ');
  return list.more === 0 ? shown : `${shown}, ${t('MemoryPage.Card.More', { count: list.more })}`;
}

/** What a card says of the node read: the people around it. `null` while it is not read. */
interface CardMore {
  readonly people: readonly string[];
}

function moreOf(node: ProfileNode, self: string): CardMore {
  const names = new Set<string>();
  for (const group of node.neighbours) {
    for (const neighbour of group.neighbours) {
      const { value } = neighbour.node;
      const name = typeof value.name === 'string' ? value.name : '';
      if (neighbour.node.fact_id !== self && name !== '') {
        // A card of a person lists the things around them, any other card the people around it.
        if ((neighbour.node.entity_kind === 'person') !== (node.node.entity_kind === 'person')) {
          names.add(name);
        }
      }
    }
  }
  return { people: [...names] };
}

/** Whether the element has come into view; once it has, it stays so. */
function useSeen(): readonly [React.RefObject<HTMLDivElement | null>, boolean] {
  const ref = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    const element = ref.current;
    if (seen || element === null) {
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        setSeen(true);
        observer.disconnect();
      }
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [seen]);
  return [ref, seen] as const;
}

const kindIcons: Readonly<Record<string, ComponentType<{ readonly 'aria-hidden'?: boolean }>>> = {
  project: Folder,
  product: Package,
  activity: Activity,
  team: Users,
  competitor: Target,
  person: User,
  customer: Building2,
  partner: Handshake,
};

/** The colour of a status badge: green for what is going, amber for what was dropped, grey for the rest. */
function statusVariant(status: string): 'success' | 'warning' | 'info' | 'secondary' {
  const word = status.trim().toLocaleLowerCase();
  if (['active', 'live', 'ongoing'].includes(word)) {
    return 'success';
  }
  if (['abandoned', 'cancelled', 'canceled', 'blocked'].includes(word)) {
    return 'warning';
  }
  return word === 'paused' ? 'secondary' : 'info';
}

function KindIcon({ kind }: { readonly kind: string }): ReactNode {
  const Icon = kindIcons[kind] ?? Folder;
  return <Icon aria-hidden />;
}

function ThingCard({
  card,
  now,
  profile,
  readNode,
  onOpen,
}: {
  readonly card: CardData;
  readonly now: Date;
  readonly profile: unknown;
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
  readonly onOpen: (id: string) => void;
}): ReactNode {
  const { thing } = card;
  const [ref, seen] = useSeen();
  const [more, setMore] = useState<CardMore | null>(null);
  // The card shows at once from the profile read; its people and tools follow from one node read.
  useEffect(() => {
    if (!seen) {
      return;
    }
    let cancelled = false;
    if (thing.unstored === true) {
      return;
    }
    void readNode(thing.id).then((result) => {
      if (!cancelled && result.ok) {
        setMore(moreOf(result.node, thing.id));
      }
    });
    return () => {
      cancelled = true;
    };
  }, [seen, thing.id, profile, readNode]);
  const row = (label: string, value: ReactNode): ReactNode => (
    <div className={styles.cardRow}>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
  return (
    <Card
      className={`${styles.thingCard} ${styles.thingCardOpen}`}
      data-kind={thing.kind}
      // The title is the button for the keyboard; a click anywhere on the card opens the page too.
      onClick={() => {
        onOpen(thing.id);
      }}
    >
      <div ref={ref}>
        <CardHeader>
          <CardTitle render={<h3 />} className={styles.cardTitle}>
            <span className={styles.cardIcon} aria-hidden>
              <KindIcon kind={thing.kind} />
            </span>
            <Button
              variant="link"
              className={styles.cardOpen}
              onClick={() => {
                onOpen(thing.id);
              }}
            >
              {thing.name}
            </Button>
          </CardTitle>
          <CardAction>
            {thing.unstored === true ? (
              <Badge size="xs" variant="ghost" data-source="time-tracker">
                {t('MemoryPage.Card.TimeTracker')}
              </Badge>
            ) : (
              <Text typography="meta" tone="muted" render={<span />} className={styles.cardChanged}>
                {agoText(card.changed, now)}
              </Text>
            )}
          </CardAction>
        </CardHeader>
        <CardContent>
          {thing.summary !== '' && <p className={styles.cardSummary}>{thing.summary}</p>}
          <dl className={styles.cardRows}>
            {card.recent !== null && row(t('MemoryPage.Row.Recent'), weeksText(card.recent))}
            {card.peek !== null &&
              card.peek.tasks.shown.length > 0 &&
              row(
                t('MemoryPage.Row.Tasks'),
                peekText(card.peek.tasks, (name) => name),
              )}
            {card.peek?.linked.map(({ kind, links }) => (
              <div key={kind} className={styles.cardRow}>
                <dt>{linkedTitle(kind)}</dt>
                <dd>{peekText(links, (link) => `${link.name} ${trackerTime(link.minutes)}`)}</dd>
              </div>
            ))}
            {thing.status !== '' &&
              row(
                t('MemoryPage.Row.Status'),
                <Badge size="xs" variant={statusVariant(thing.status)} dot>
                  {thing.status}
                </Badge>,
              )}
            {card.next !== null &&
              row(
                t('MemoryPage.Row.Next'),
                <>
                  {card.next.text}
                  {card.next.mark !== null && (
                    <>
                      {' · '}
                      <span className={styles[`mark_${card.next.mark.tone}`]}>
                        {card.next.mark.text}
                      </span>
                    </>
                  )}
                </>,
              )}
            {card.decided !== null &&
              row(t('MemoryPage.Row.Decided'), `${card.decided.text} (${card.decided.day})`)}
            {more !== null &&
              more.people.length > 0 &&
              row(
                thing.kind === 'person' ? t('MemoryPage.Row.Related') : t('MemoryPage.Row.People'),
                more.people.join(', '),
              )}
          </dl>
          {(card.counts.overdue > 0 || card.counts.dueSoon > 0) && (
            <p className={styles.cardCounts}>
              {card.counts.overdue > 0 && (
                <span className={styles.mark_overdue}>
                  {t('MemoryPage.Card.Overdue', { count: card.counts.overdue })}
                </span>
              )}
              {card.counts.dueSoon > 0 && (
                <span className={styles.mark_soon}>
                  {t('MemoryPage.Card.DueSoon', { count: card.counts.dueSoon })}
                </span>
              )}
            </p>
          )}
        </CardContent>
      </div>
    </Card>
  );
}

/** "1 project", "3 projects" in lower case: the noun after the count. */
function foundNoun(kind: string, space: Space, count: number): string {
  return count === 1
    ? kindNoun(kind, space).toLocaleLowerCase()
    : tabLabel(kind, space).toLocaleLowerCase();
}

const spaces: readonly Space[] = ['work', 'personal'];

/** The tab that lists every kind, one section after another. */
const allKind = 'all';

function List({
  book,
  profile,
  now,
  readNode,
  onOpen,
  list,
  banner,
}: {
  /** What stands between the heading and the tabs: the collection line, a notice. */
  readonly banner: ReactNode;
  readonly book: Book;
  readonly profile: unknown;
  readonly now: Date;
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
  readonly onOpen: (id: string) => void;
  readonly list: ListState;
}): ReactNode {
  const { space, setSpace, kind, setKind, search, setSearch } = list;
  const tabs = tabsOf(book, space);
  const total = tabs.reduce((sum, tab) => sum + tab.count, 0);
  const isAll = kind === allKind || !tabs.some((tab) => tab.kind === kind);
  const current = isAll ? undefined : tabs.find((tab) => tab.kind === kind);
  const things = current === undefined ? [] : thingsOf(book, space, current.kind, search);
  const sections = tabs.map((tab) => ({ tab, things: thingsOf(book, space, tab.kind, search) }));
  const matched = sections.reduce((sum, section) => sum + section.things.length, 0);
  const plural =
    current === undefined
      ? t('MemoryPage.Things')
      : tabLabel(current.kind, space).toLocaleLowerCase();
  const countShown = current === undefined ? total : current.count;
  const cardOfThing = (thing: Thing): ReactNode => (
    <ThingCard
      key={thing.id}
      card={cardOf(thing, book, now)}
      now={now}
      profile={profile}
      readNode={readNode}
      onOpen={onOpen}
    />
  );
  return (
    <>
      <div className={styles.memoryHead}>
        <div className={styles.memoryTitle}>
          <Heading typography="display" render={<h1 />}>
            {t('MemoryPage.Title')}
          </Heading>
          <Text tone="muted" render={<p />}>
            {t('MemoryPage.Subtitle')}
          </Text>
        </div>
        <ToggleGroup
          aria-label={t('MemoryPage.Space')}
          value={[space]}
          onValueChange={(value) => {
            const [next] = value;
            if (next === 'work' || next === 'personal') {
              setSpace(next);
            }
          }}
          variant="outline"
          spacing={0}
        >
          {spaces.map((one) => (
            <ToggleGroupItem key={one} value={one}>
              {t(`MemoryPage.Space.${one}`)}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      </div>
      {banner}
      {tabs.length === 0 ? (
        <Empty id="memory-space-empty">
          <EmptyHeader>
            <EmptyTitle render={<h2 />}>
              {t('MemoryPage.NothingInSpace', { space: t(`MemoryPage.Space.${space}`) })}
            </EmptyTitle>
            <EmptyDescription>
              {t('MemoryPage.NothingInSpaceText', {
                space: t(`MemoryPage.Space.${space}`).toLocaleLowerCase(),
              })}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <Tabs
          value={current?.kind ?? allKind}
          onValueChange={(value) => {
            setKind(String(value));
          }}
        >
          <TabsList variant="line" aria-label={t('MemoryPage.Tabs')}>
            <TabsTrigger value={allKind}>{t('MemoryPage.Tab.all')}</TabsTrigger>
            {tabs.map((tab) => (
              <TabsTrigger key={tab.kind} value={tab.kind}>
                {tabLabel(tab.kind, space)}
                <Badge size="xs" variant={tab.kind === current?.kind ? 'info' : 'ghost'}>
                  {tab.count}
                </Badge>
              </TabsTrigger>
            ))}
          </TabsList>
          <div className={styles.memoryBar}>
            <Text id="memory-found" tone="muted" render={<p />} role="status">
              {search.trim() === ''
                ? t('MemoryPage.Found', {
                    count: countShown,
                    things:
                      current === undefined
                        ? t(countShown === 1 ? 'MemoryPage.Thing' : 'MemoryPage.Things')
                        : foundNoun(current.kind, space, current.count),
                  })
                : t('MemoryPage.FoundOf', {
                    count: current === undefined ? matched : things.length,
                    total: countShown,
                    things: plural,
                  })}
            </Text>
            <Input
              id="memory-search"
              type="search"
              icon={<Search aria-hidden />}
              aria-label={t('MemoryPage.Search', { things: plural })}
              placeholder={t('MemoryPage.SearchPlaceholder', { things: plural })}
              value={search}
              onValueChange={setSearch}
              className={styles.memorySearch}
            />
          </div>
          {(current === undefined ? matched : things.length) === 0 ? (
            <Text tone="muted" render={<p />} id="memory-no-match">
              {t('MemoryPage.NoMatch', { things: plural, search: search.trim() })}
            </Text>
          ) : current === undefined ? (
            <div id="memory-cards">
              {sections
                .filter((section) => section.things.length > 0)
                .map((section) => (
                  <section
                    key={section.tab.kind}
                    className={styles.memorySection}
                    aria-labelledby={`memory-section-${section.tab.kind}`}
                  >
                    <Heading
                      id={`memory-section-${section.tab.kind}`}
                      typography="heading-2"
                      render={<h2 />}
                      className={styles.memorySectionTitle}
                    >
                      {tabLabel(section.tab.kind, space)}
                      <Badge size="xs" variant="ghost">
                        {section.things.length}
                      </Badge>
                    </Heading>
                    <div className={styles.memoryCards}>{section.things.map(cardOfThing)}</div>
                  </section>
                ))}
            </div>
          ) : (
            <div id="memory-cards" className={styles.memoryCards}>
              {things.map(cardOfThing)}
            </div>
          )}
        </Tabs>
      )}
    </>
  );
}

interface ListState {
  readonly space: Space;
  readonly setSpace: (space: Space) => void;
  readonly kind: string;
  readonly setKind: (kind: string) => void;
  readonly search: string;
  readonly setSearch: (search: string) => void;
}

/** What the person's profile holds, as the things they work with: a list of cards and a page for each. */
export function MemoryPage({
  onOpenSettings,
  thing = null,
}: {
  readonly onOpenSettings: () => void;
  /** A thing to open at once, as a link of a suggestion does. */
  readonly thing?: string | null;
}): ReactNode {
  const { state, notice, deleting, remove, readNode } = useMemory();
  const [space, setSpace] = useState<Space>('work');
  const [kind, setKind] = useState('');
  const [search, setSearch] = useState('');
  /** The pages opened one from another; the last one shows. */
  const [stack, setStack] = useState<readonly string[]>(thing === null ? [] : [thing]);
  const book = useMemo(
    () =>
      state.kind === 'ready' ? buildBook(state.categories, state.tracked, state.matches) : null,
    [state],
  );
  // The first look lands on the space that has things, when work has none.
  const landed = useRef(false);
  useEffect(() => {
    if (book !== null && !landed.current) {
      landed.current = true;
      if (tabsOf(book, 'work').length === 0 && tabsOf(book, 'personal').length > 0) {
        setSpace('personal');
      }
    }
  }, [book]);
  const list: ListState = { space, setSpace, kind, setKind, search, setSearch };
  const open = stack.at(-1);
  const openedFrom = stack.at(-2);
  const nameOf = (id: string | undefined): string =>
    book?.things.find((thing) => thing.id === id)?.name ?? '';
  const tabs = book === null ? [] : tabsOf(book, space);
  const shownKind = tabs.find((tab) => tab.kind === kind)?.kind ?? allKind;
  const backLabel =
    openedFrom === undefined
      ? t('MemoryPage.Back.List', {
          space: t(`MemoryPage.Space.${space}`),
          things: shownKind === allKind ? t('MemoryPage.Tab.all') : tabLabel(shownKind, space),
        })
      : t('MemoryPage.Back.Thing', { name: nameOf(openedFrom) });
  const banner =
    state.kind === 'ready' ? (
      <>
        <CollectionLine collecting={state.collecting} onOpenSettings={onOpenSettings} />
        {state.matching === 'unavailable' && (
          <Alert id="memory-matching" role="status">
            {t('MemoryPage.Tracked.Unmatched')}
          </Alert>
        )}
        {notice?.kind === 'deleted' && <ForgottenLine name={notice.name} />}
      </>
    ) : null;
  if (state.kind === 'failed') {
    return (
      <>
        <Heading typography="display" render={<h1 />}>
          {t('MemoryPage.Title')}
        </Heading>
        <Alert id="memory-failed" variant="destructive">
          {unavailableText(state.reason)}
        </Alert>
      </>
    );
  }
  return (
    <>
      {state.kind === 'reading' && (
        <Heading typography="display" render={<h1 />}>
          {t('MemoryPage.Title')}
        </Heading>
      )}
      <DelayedLoader
        waiting={state.kind === 'reading'}
        id="memory-reading"
        label={t('MemoryPage.Reading')}
      >
        {state.kind === 'ready' && book !== null && (
          <>
            {open === undefined ? (
              book.things.length === 0 ? (
                <>
                  <Heading typography="display" render={<h1 />}>
                    {t('MemoryPage.Title')}
                  </Heading>
                  {banner}
                  <Empty id="memory-empty">
                    <EmptyHeader>
                      <EmptyTitle render={<h2 />}>{t('MemoryPage.Empty.Title')}</EmptyTitle>
                      <EmptyDescription>
                        {state.collecting === false
                          ? t('MemoryPage.Empty.Off')
                          : state.collecting === true
                            ? t('MemoryPage.Empty.On')
                            : t('MemoryPage.Empty.Unknown')}
                      </EmptyDescription>
                    </EmptyHeader>
                  </Empty>
                </>
              ) : (
                <List
                  banner={banner}
                  book={book}
                  profile={state}
                  now={new Date()}
                  readNode={readNode}
                  list={list}
                  onOpen={(id) => {
                    setStack([id]);
                  }}
                />
              )
            ) : isTrackedId(open) ? (
              <MemoryTracked
                key={open}
                page={trackedPageOf(book, open)}
                backLabel={backLabel}
                onBack={() => {
                  setStack(stack.slice(0, -1));
                }}
                onOpen={(id) => {
                  setStack([...stack, id]);
                }}
              />
            ) : (
              <MemoryThing
                key={open}
                id={open}
                name={nameOf(open)}
                tracked={trackedPartOf(book, open)}
                profile={state}
                backLabel={backLabel}
                notice={notice}
                deleting={deleting}
                readNode={readNode}
                onBack={() => {
                  setStack(stack.slice(0, -1));
                }}
                onOpen={(id) => {
                  setStack([...stack, id]);
                }}
                onForget={(id, name, activity) => {
                  void remove(id, name, activity).then((gone) => {
                    if (gone) {
                      setStack([]);
                    }
                  });
                }}
                onOpenSettings={onOpenSettings}
              />
            )}
          </>
        )}
      </DelayedLoader>
    </>
  );
}
