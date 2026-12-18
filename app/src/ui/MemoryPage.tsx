import {
  Alert,
  Avatar,
  AvatarFallback,
  AvatarGroup,
  AvatarGroupCount,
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
  Tabs,
  TabsList,
  TabsTrigger,
  Text,
  ToggleGroup,
  ToggleGroupItem,
} from '@gears-frontx/ui-kit';
import { Activity, Building2, Folder, Handshake, Package, Target, User, Users } from 'lucide-react';
import { useContext, useEffect, useMemo, useRef, useState } from 'react';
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
import type { Book, Card as CardData, Space, Thing } from './memory-model';
import { tabLabel } from './memory-text';
import { MemoryTracked } from './MemoryTracked';
import { MemoryThing } from './MemoryThing';
import { ActiveVault } from './VaultSettings';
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

/** The colour of the icon of each kind, from the design's category colours. */
const kindTones: Readonly<Record<string, 'blue' | 'purple' | 'teal' | 'brown'>> = {
  project: 'blue',
  product: 'purple',
  activity: 'teal',
  team: 'brown',
  competitor: 'brown',
  person: 'teal',
  customer: 'purple',
  partner: 'blue',
};

/** The people a footer names before it counts the rest. */
const PEOPLE_SHOWN = 3;

function initials(name: string): string {
  return name
    .split(/\s+/)
    .map((word) => word.charAt(0))
    .slice(0, 2)
    .join('')
    .toLocaleUpperCase();
}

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
  return (
    <Card
      className={`${styles.thingCard} ${styles.thingCardOpen}`}
      data-kind={thing.kind}
      data-source={thing.unstored === true ? 'time-tracker' : undefined}
      // The title is the button for the keyboard; a click anywhere on the card opens the page too.
      onClick={() => {
        onOpen(thing.id);
      }}
    >
      <div ref={ref} className={styles.cardInner}>
        <CardHeader className={styles.cardHead}>
          <CardTitle render={<h3 />} className={styles.cardTitle}>
            <span
              className={styles.cardIcon}
              data-tone={kindTones[thing.kind] ?? 'blue'}
              aria-hidden
            >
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
          {thing.unstored !== true && (
            <CardAction>
              <Text typography="meta" tone="muted" render={<span />} className={styles.cardChanged}>
                {agoText(card.changed, now)}
              </Text>
            </CardAction>
          )}
        </CardHeader>
        <CardContent className={styles.cardBody}>
          {(thing.summary !== '' ||
            thing.status !== '' ||
            card.active ||
            card.counts.overdue > 0 ||
            card.counts.dueSoon > 0) && (
            <div className={styles.cardText}>
              {thing.summary !== '' && <p className={styles.cardAbout}>{thing.summary}</p>}
              {(thing.status !== '' ||
                card.active ||
                card.counts.overdue > 0 ||
                card.counts.dueSoon > 0) && (
                <p className={styles.cardTags}>
                  {thing.status !== '' && (
                    <Badge size="xs" variant={statusVariant(thing.status)} dot>
                      {thing.status}
                    </Badge>
                  )}
                  {card.active && thing.status.trim().toLocaleLowerCase() !== 'active' && (
                    <Badge size="xs" variant="success" dot>
                      {t('MemoryPage.Card.Active')}
                    </Badge>
                  )}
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
            </div>
          )}
          {card.lastWorked !== null && (
            <p className={styles.cardLast}>
              <Text typography="micro" tone="muted" render={<span />}>
                {t('MemoryPage.Card.LastWorked')}
              </Text>
              <span>{card.lastWorked}</span>
            </p>
          )}
          {thing.kind !== 'person' && more !== null && more.people.length > 0 && (
            <AvatarGroup
              className={styles.cardPeople}
              title={more.people.join(', ')}
              aria-label={t('MemoryPage.Card.PeopleLabel', { names: more.people.join(', ') })}
            >
              {more.people.slice(0, PEOPLE_SHOWN).map((name) => (
                <Avatar key={name} size="sm">
                  <AvatarFallback>{initials(name)}</AvatarFallback>
                </Avatar>
              ))}
              {more.people.length > PEOPLE_SHOWN && (
                <AvatarGroupCount>+{more.people.length - PEOPLE_SHOWN}</AvatarGroupCount>
              )}
            </AvatarGroup>
          )}
        </CardContent>
      </div>
    </Card>
  );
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
  /** What stands between the heading and the tabs: a notice. */
  readonly banner: ReactNode;
  readonly book: Book;
  readonly profile: unknown;
  readonly now: Date;
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
  readonly onOpen: (id: string) => void;
  readonly list: ListState;
}): ReactNode {
  const { space, setSpace, kind, setKind } = list;
  const tabs = tabsOf(book, space);
  const isAll = kind === allKind || !tabs.some((tab) => tab.kind === kind);
  const current = isAll ? undefined : tabs.find((tab) => tab.kind === kind);
  const things = current === undefined ? [] : thingsOf(book, space, current.kind, '');
  const sections = tabs.map((tab) => ({ tab, things: thingsOf(book, space, tab.kind, '') }));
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
          {current === undefined ? (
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
  const active = useContext(ActiveVault)?.space;
  const [space, setSpace] = useState<Space>(active ?? 'work');
  const [kind, setKind] = useState('');
  /** The pages opened one from another; the last one shows. */
  const [stack, setStack] = useState<readonly string[]>(thing === null ? [] : [thing]);
  const book = useMemo(() => {
    if (state.kind !== 'ready') return null;
    const current = buildBook(state.categories, state.tracked, state.matches);
    // For a mounted space the agent supplies exactly one isolated profile. Model guesses
    // about personal facts must never behave like a second, locally switchable space.
    return active === undefined
      ? current
      : { ...current, things: current.things.map((thing) => ({ ...thing, space: active })) };
  }, [state, active]);
  // The first look lands on the space that has things, when work has none.
  const landed = useRef(false);
  useEffect(() => {
    if (!active && book !== null && !landed.current) {
      landed.current = true;
      if (tabsOf(book, 'work').length === 0 && tabsOf(book, 'personal').length > 0) {
        setSpace('personal');
      }
    }
  }, [book, active]);
  const list: ListState = {
    space,
    setSpace: (next) => {
      if (!active) setSpace(next);
      else if (next !== active)
        void window.constructAgent.memoryVault({ action: 'unlock', space: next });
    },
    kind,
    setKind,
  };
  const open = stack.at(-1);
  const nameOf = (id: string | undefined): string =>
    book?.things.find((thing) => thing.id === id)?.name ?? '';
  const banner =
    state.kind === 'ready' ? (
      <>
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
