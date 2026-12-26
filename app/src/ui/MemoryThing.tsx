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
  Separator,
  StatusDot,
  Text,
  VisuallyHidden,
} from '@gears-frontx/ui-kit';
import { format } from 'date-fns';
import { Check, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import type { NodeResult } from '../memory-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { DelayedLoader } from './components/DelayedLoader';
import { learnedSourceName } from './connector-name';
import { dayText, dueMark, pageOf, relatedOf } from './memory-model';
import type {
  Book,
  Commitment,
  Decision,
  DueMark,
  Metric,
  Question,
  Related,
  ThingPage,
} from './memory-model';
import { MemoryHeader } from './MemoryHeader';
import { Panel, Rows } from './MemoryPanel';
import { MemoryRelated, TextLink } from './MemoryRelated';
import { ToolMark } from './ToolMark';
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
  related,
  now,
  onOpen,
  onOpenSettings,
}: {
  readonly page: ThingPage;
  readonly related: readonly Related[];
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
          {thing.summary !== '' && page.rows.length > 0 && (
            <Separator className={styles.thingSeparator} />
          )}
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
                  <TextLink
                    onClick={() => {
                      onOpen(item.id);
                    }}
                  >
                    {item.name}
                  </TextLink>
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
          <ul className={styles.learnedRows}>
            {page.learnedFrom.map((from) => (
              <li key={from.tool} className={styles.learnedRow}>
                <ToolMark tool={from.tool} />
                <span className={styles.learnedName}>{learnedSourceName(from.tool)}</span>
                <Text typography="meta" tone="muted" render={<span />}>
                  {from.count === 1
                    ? t('MemoryPage.Learned.Once')
                    : t('MemoryPage.Learned.Times', { count: from.count })}
                </Text>
              </li>
            ))}
          </ul>
          <Text typography="meta" tone="muted" render={<p />} className={styles.learnedNote}>
            {t('MemoryPage.Learned.Note')}{' '}
            <TextLink onClick={onOpenSettings}>{t('MemoryPage.Learned.Settings')}</TextLink>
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
      <MemoryRelated items={related} onOpen={onOpen} />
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
            icon={<Trash2 aria-hidden />}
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
  book,
  profile,
  notice,
  deleting,
  readNode,
  onBack,
  onOpen,
  onForget,
  onOpenSettings,
}: {
  readonly id: string;
  /** The lists' own things: they name this one, by the Time tracker's name when it counted it. */
  readonly book: Book;
  /** The profile as it was read; a new read makes this page read its node again. */
  readonly profile: unknown;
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
  // The lists know the thing before its read is back, so its name is there from the first moment.
  const thing = book.things.find((one) => one.id === id) ?? page?.thing;
  return (
    <>
      <MemoryHeader
        thing={thing}
        title={thing?.name}
        actions={
          page !== null &&
          thing !== undefined && (
            <Forget
              name={thing.name}
              disabled={deleting}
              onForget={() => {
                onForget(id, thing.name, thing.kind === 'activity' && thing.space === 'work');
              }}
            />
          )
        }
        onBack={onBack}
      />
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
              related={relatedOf(book, id, page.related)}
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
