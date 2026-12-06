import {
  Alert,
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
  Badge,
  Button,
  Heading,
  StatusDot,
  Text,
  VisuallyHidden,
} from '@gears-frontx/ui-kit';
import { format } from 'date-fns';
import { ArrowLeft, Check, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { NodeResult } from '../memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { DelayedLoader } from './components/DelayedLoader';
import { isCollectedTool, learnedSourceName } from './connector-name';
import { agoText, dayText, dueMark, isThingKind, pageOf } from './memory-model';
import type {
  Commitment,
  Decision,
  DueMark,
  Metric,
  Question,
  ThingPage,
  TrackedPart,
} from './memory-model';
import { kindNoun, weeksText } from './memory-text';
import { Panel, Rows } from './MemoryPanel';
import { TrackedLinked, TrackedTasks } from './MemoryTracked';
import type { DeleteNotice } from './useMemory';

function Mark({ mark }: { readonly mark: DueMark }): ReactNode {
  return (
    <span className={styles[`mark_${mark.tone}`]} data-tone={mark.tone}>
      {mark.text}
    </span>
  );
}

function CommitmentRow({
  item,
  now,
}: {
  readonly item: Commitment;
  readonly now: Date;
}): ReactNode {
  const mark = dueMark(item, now);
  return (
    <>
      <span
        className={
          item.done ? styles.crossed : mark === null ? undefined : styles[`text_${mark.tone}`]
        }
      >
        {item.done && <Check aria-hidden className={styles.tick} />}
        {item.done && <VisuallyHidden>{t('MemoryPage.Done.Sr')}</VisuallyHidden>}
        {item.text}
      </span>
      {mark !== null && (
        <Text typography="meta" tone="muted" render={<span />}>
          <Mark mark={mark} />
        </Text>
      )}
    </>
  );
}

function DecisionRow({ item, now }: { readonly item: Decision; readonly now: Date }): ReactNode {
  return (
    <>
      <span>{item.text}</span>
      <Text typography="meta" tone="muted" render={<span />}>
        {dayText(item.date, now)}
      </Text>
    </>
  );
}

function QuestionRow({ item, now }: { readonly item: Question; readonly now: Date }): ReactNode {
  const answered = item.answer !== '';
  return (
    <>
      <span className={answered ? styles.crossed : undefined}>
        {answered && <Check aria-hidden className={styles.tick} />}
        {item.text}
      </span>
      <Text typography="meta" tone="muted" render={<span />}>
        {t('MemoryPage.Asked', {
          date: dayText(item.askedAt, now),
        })}
      </Text>
      {answered && <span>{t('MemoryPage.Answered', { answer: item.answer })}</span>}
    </>
  );
}

function MetricRow({ item }: { readonly item: Metric }): ReactNode {
  return (
    <>
      <span className={styles.metric}>
        <span>{item.label}</span>
        <strong>{item.value}</strong>
      </span>
      {item.note !== '' && (
        <Text typography="meta" tone="muted" render={<span />}>
          {item.note}
        </Text>
      )}
    </>
  );
}

function ThingBody({
  page,
  tracked,
  now,
  onOpen,
  onOpenSettings,
}: {
  readonly page: ThingPage;
  readonly tracked: TrackedPart | null;
  readonly now: Date;
  readonly onOpen: (id: string) => void;
  readonly onOpenSettings: () => void;
}): ReactNode {
  const { thing } = page;
  // A thing the Time tracker links this one to is listed there, with its time, not again here.
  const linked = new Set(
    tracked?.linked.flatMap((group) => group.links.map((link) => link.id)) ?? [],
  );
  const related = page.related.filter((item) => !linked.has(item.id));
  const commitments = (title: string, items: readonly Commitment[]): ReactNode =>
    items.length === 0 ? null : (
      <Panel title={title}>
        <Rows items={items} row={(item) => <CommitmentRow item={item} now={now} />} />
      </Panel>
    );
  const left = (
    <>
      {(thing.summary !== '' || page.rows.length > 0) && (
        <Panel title={t('MemoryPage.Section.Summary')}>
          {thing.summary !== '' && <p className={styles.thingSummary}>{thing.summary}</p>}
          {page.rows.length > 0 && (
            <dl className={styles.thingFields}>
              {page.rows.map((row) => (
                <div key={row.label} className={styles.thingField}>
                  <dt>{row.label}</dt>
                  <dd>{row.value}</dd>
                </div>
              ))}
            </dl>
          )}
        </Panel>
      )}
      {commitments(t('MemoryPage.Section.Actions'), page.actions)}
      {tracked !== null && <TrackedTasks part={tracked} kind={thing.kind} />}
      {page.metrics.length > 0 && (
        <Panel title={t('MemoryPage.Section.Metrics')}>
          <Rows items={page.metrics} row={(item) => <MetricRow item={item} />} />
        </Panel>
      )}
      {page.working.length > 0 && (
        <Panel title={t('MemoryPage.Section.Working')}>
          <Rows
            items={page.working}
            row={(item) => (
              <>
                <span>
                  <Button variant="link" size="sm" onClick={() => onOpen(item.id)}>
                    {item.name}
                  </Button>
                  {item.what !== '' && <span> — {item.what}</span>}
                </span>
                {item.since !== null && (
                  <Text typography="meta" tone="muted" render={<span />}>
                    {t('MemoryPage.Since', { date: format(item.since, 'd MMM') })}
                  </Text>
                )}
              </>
            )}
          />
        </Panel>
      )}
      {page.learnedFrom.length > 0 && (
        <Panel title={t('MemoryPage.Section.Learned')}>
          <ul className={styles.thingRows}>
            {page.learnedFrom.map((from) => (
              <li key={from.tool} className={styles.learnedRow}>
                {isCollectedTool(from.tool) ? (
                  <Button
                    variant="link"
                    size="sm"
                    aria-label={t('MemoryPage.Learned.Open', {
                      name: learnedSourceName(from.tool),
                    })}
                    onClick={onOpenSettings}
                  >
                    {learnedSourceName(from.tool)}
                  </Button>
                ) : (
                  <span>{learnedSourceName(from.tool)}</span>
                )}
                <Text typography="meta" tone="muted" render={<span />}>
                  {from.count === 1
                    ? t('MemoryPage.Learned.Once')
                    : t('MemoryPage.Learned.Times', { count: from.count })}
                </Text>
              </li>
            ))}
          </ul>
          <Text typography="meta" tone="muted" render={<p />}>
            <Button variant="link" size="sm" onClick={onOpenSettings}>
              {t('MemoryPage.Learned.Settings')}
            </Button>
          </Text>
        </Panel>
      )}
    </>
  );
  const right = (
    <>
      {page.decisions.length > 0 && (
        <Panel title={t('MemoryPage.Section.Decisions')}>
          <Rows items={page.decisions} row={(item) => <DecisionRow item={item} now={now} />} />
        </Panel>
      )}
      {commitments(t('MemoryPage.Section.Promises'), page.promises)}
      {commitments(t('MemoryPage.Section.FollowUps'), page.followUps)}
      {page.questions.length > 0 && (
        <Panel title={t('MemoryPage.Section.Questions')}>
          <Rows items={page.questions} row={(item) => <QuestionRow item={item} now={now} />} />
        </Panel>
      )}
      {tracked !== null && <TrackedLinked part={tracked} onOpen={onOpen} />}
      {related.length > 0 && (
        <Panel title={t('MemoryPage.Section.Related')}>
          <Rows
            items={related}
            row={(item) => (
              <>
                {isThingKind(item.kind) ? (
                  <Button variant="link" size="sm" onClick={() => onOpen(item.id)}>
                    {item.name}
                  </Button>
                ) : (
                  <span>{item.name}</span>
                )}
                <Text typography="meta" tone="muted" render={<span />}>
                  {item.summary === ''
                    ? kindNoun(item.kind, item.space)
                    : `${kindNoun(item.kind, item.space)} · ${item.summary}`}
                </Text>
              </>
            )}
          />
        </Panel>
      )}
    </>
  );
  return (
    <div className={styles.thingColumns}>
      <div className={styles.thingColumn}>{left}</div>
      <div className={styles.thingColumn}>{right}</div>
    </div>
  );
}

function Forget({
  name,
  disabled,
  onForget,
}: {
  readonly name: string;
  readonly disabled: boolean;
  readonly onForget: () => void;
}): ReactNode {
  return (
    <AlertDialog>
      <AlertDialogTrigger
        render={
          <Button
            id="memory-forget"
            variant="destructive"
            size="sm"
            disabled={disabled}
            aria-label={t('MemoryPage.Forget.Aria', { name })}
          >
            <Trash2 aria-hidden />
            {t('MemoryPage.Forget')}
          </Button>
        }
      />
      <AlertDialogContent size="sm">
        <AlertDialogHeader>
          <AlertDialogTitle>{t('MemoryPage.Forget.ConfirmTitle', { name })}</AlertDialogTitle>
          <AlertDialogDescription>
            {t('MemoryPage.Forget.ConfirmText', { name })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t('MemoryPage.Forget.No')}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={onForget}>
            {t('MemoryPage.Forget.Yes')}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

type Read =
  | { readonly kind: 'reading' }
  | { readonly kind: 'missing' }
  | { readonly kind: 'failed'; readonly reason: string }
  | { readonly kind: 'ready'; readonly page: ThingPage };

/** The page of one thing, from one node read; it is read again when the profile changes. */
export function MemoryThing({
  id,
  name,
  tracked,
  profile,
  backLabel,
  notice,
  deleting,
  readNode,
  onBack,
  onOpen,
  onForget,
  onOpenSettings,
}: {
  readonly id: string;
  /** The name the lists give the thing, the Time tracker's when it counted it; `''` for the profile's. */
  readonly name: string;
  /** What the Time tracker counted for the thing in its last days; `null` when it counted nothing. */
  readonly tracked: TrackedPart | null;
  /** The profile as it was read; a new read makes this page read its node again. */
  readonly profile: unknown;
  readonly backLabel: string;
  readonly notice: DeleteNotice | null;
  readonly deleting: boolean;
  readonly readNode: (factId: string, fresh?: boolean) => Promise<NodeResult>;
  readonly onBack: () => void;
  readonly onOpen: (id: string) => void;
  /** `activity` is true for an activity of the work space, which the Time tracker counts too. */
  readonly onForget: (id: string, name: string, activity: boolean) => void;
  readonly onOpenSettings: () => void;
}): ReactNode {
  const [read, setRead] = useState<Read>({ kind: 'reading' });
  useEffect(() => {
    let cancelled = false;
    void readNode(id, true).then((result) => {
      if (cancelled) {
        return;
      }
      setRead(
        result.ok
          ? { kind: 'ready', page: pageOf(result.node, new Date()) }
          : result.missing === true
            ? { kind: 'missing' }
            : { kind: 'failed', reason: result.error },
      );
    });
    return () => {
      cancelled = true;
    };
  }, [id, profile, readNode]);
  const now = new Date();
  const page = read.kind === 'ready' ? read.page : null;
  return (
    <>
      <Button
        id="memory-back"
        variant="link"
        size="sm"
        onClick={onBack}
        className={styles.backLink}
      >
        <ArrowLeft aria-hidden />
        {backLabel}
      </Button>
      {notice?.kind === 'failed' && notice.id === id && (
        <Alert id="memory-delete-failed" variant="destructive" role="alert">
          {t('MemoryPage.Forget.Failed', { name: notice.name, reason: notice.reason })}
        </Alert>
      )}
      {read.kind === 'missing' && (
        <Alert id="memory-missing">{t('MemoryPage.Thing.Missing')}</Alert>
      )}
      {read.kind === 'failed' && (
        <Alert id="memory-thing-failed" variant="destructive">
          {t('MemoryPage.Thing.Failed', { reason: read.reason })}
        </Alert>
      )}
      <DelayedLoader
        waiting={read.kind === 'reading'}
        id="memory-thing-reading"
        label={t('MemoryPage.Reading')}
      >
        {page !== null && (
          <div id="memory-thing">
            <div className={styles.thingHeader}>
              <Heading typography="display" render={<h1 />}>
                {name || page.thing.name}
              </Heading>
              <Forget
                name={name || page.thing.name}
                disabled={deleting}
                onForget={() => {
                  onForget(
                    id,
                    name || page.thing.name,
                    page.thing.kind === 'activity' && page.thing.space === 'work',
                  );
                }}
              />
            </div>
            <div className={styles.thingMeta}>
              <Badge size="xs" variant="secondary">
                {kindNoun(page.thing.kind, page.thing.space)}
              </Badge>
              {page.thing.status !== '' && (
                <Badge size="xs" variant="outline">
                  {page.thing.status}
                </Badge>
              )}
              <Text typography="meta" tone="muted" render={<span />}>
                {[
                  tracked === null
                    ? ''
                    : t('MemoryPage.Tracked.Recent', { weeks: weeksText(tracked.weeks) }),
                  agoText(page.changed, now),
                ]
                  .filter((part) => part !== '')
                  .join(' · ')}
              </Text>
            </div>
            {(page.counts.overdue > 0 || page.counts.dueSoon > 0) && (
              <p className={styles.thingCounts}>
                {page.counts.overdue > 0 && (
                  <StatusDot
                    tone="danger"
                    label={t('MemoryPage.Thing.Overdue', { count: page.counts.overdue })}
                  />
                )}
                {page.counts.dueSoon > 0 && (
                  <StatusDot
                    tone="warning"
                    label={t('MemoryPage.Thing.DueSoon', { count: page.counts.dueSoon })}
                  />
                )}
              </p>
            )}
            <ThingBody
              page={page}
              tracked={tracked}
              now={now}
              onOpen={onOpen}
              onOpenSettings={onOpenSettings}
            />
          </div>
        )}
      </DelayedLoader>
    </>
  );
}
