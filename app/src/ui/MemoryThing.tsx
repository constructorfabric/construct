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
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Heading,
  Text,
  VisuallyHidden,
} from '@gears-frontx/ui-kit';
import { format } from 'date-fns';
import { ArrowLeft, Check } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { NodeResult } from '../memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { DelayedLoader } from './components/DelayedLoader';
import { agoText, dayText, dueMark, isThingKind, pageOf } from './memory-model';
import type { Commitment, Decision, DueMark, Metric, Question, ThingPage } from './memory-model';
import { kindNoun } from './memory-text';
import type { DeleteNotice } from './useMemory';

/** A list shows this many rows; the rest opens with "Show full history". */
const shownRows = 4;

function Panel({
  title,
  children,
}: {
  readonly title: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Card className={styles.thingPanel} data-section={title}>
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
      </CardHeader>
      <CardContent>{children}</CardContent>
    </Card>
  );
}

/** The first rows of a list, and a button that shows the others. */
function Rows<T extends { readonly id: string }>({
  items,
  row,
}: {
  readonly items: readonly T[];
  readonly row: (item: T) => ReactNode;
}): ReactNode {
  const [all, setAll] = useState(false);
  const hidden = items.length - shownRows;
  const shown = all || hidden <= 0 ? items : items.slice(0, shownRows);
  return (
    <>
      <ul className={styles.thingRows}>
        {shown.map((item) => (
          <li key={item.id} className={styles.thingRow}>
            {row(item)}
          </li>
        ))}
      </ul>
      {hidden > 0 && (
        <Button
          variant="link"
          size="sm"
          aria-expanded={all}
          onClick={() => {
            setAll(!all);
          }}
        >
          {all ? t('MemoryPage.ShowLess') : t('MemoryPage.ShowMore', { count: hidden })}
        </Button>
      )}
    </>
  );
}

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
  now,
  onOpen,
  onOpenSettings,
}: {
  readonly page: ThingPage;
  readonly now: Date;
  readonly onOpen: (id: string) => void;
  readonly onOpenSettings: () => void;
}): ReactNode {
  const { thing } = page;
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
                <span>{from.tool}</span>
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
      {page.related.length > 0 && (
        <Panel title={t('MemoryPage.Section.Related')}>
          <Rows
            items={page.related}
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
            variant="outline"
            disabled={disabled}
            aria-label={t('MemoryPage.Forget.Aria', { name })}
          >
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
              <div>
                <Heading typography="display" render={<h1 />}>
                  {page.thing.name}
                </Heading>
                <Text tone="muted" render={<p />}>
                  {[
                    kindNoun(page.thing.kind, page.thing.space),
                    page.thing.status,
                    agoText(page.changed, now),
                  ]
                    .filter((part) => part !== '')
                    .join(' · ')}
                </Text>
                {(page.counts.overdue > 0 || page.counts.dueSoon > 0) && (
                  <p className={styles.thingCounts}>
                    {page.counts.overdue > 0 && (
                      <span className={styles.mark_overdue}>
                        {t('MemoryPage.Thing.Overdue', { count: page.counts.overdue })}
                      </span>
                    )}
                    {page.counts.dueSoon > 0 && (
                      <span className={styles.mark_soon}>
                        {t('MemoryPage.Thing.DueSoon', { count: page.counts.dueSoon })}
                      </span>
                    )}
                  </p>
                )}
              </div>
              <Forget
                name={page.thing.name}
                disabled={deleting}
                onForget={() => {
                  onForget(
                    id,
                    page.thing.name,
                    page.thing.kind === 'activity' && page.thing.space === 'work',
                  );
                }}
              />
            </div>
            <ThingBody page={page} now={now} onOpen={onOpen} onOpenSettings={onOpenSettings} />
          </div>
        )}
      </DelayedLoader>
    </>
  );
}
