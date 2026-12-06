import { Alert, Badge, Button, Heading, Text } from '@gears-frontx/ui-kit';
import { ArrowLeft } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import type { TrackedLinks, TrackedPage, TrackedPart } from './memory-model';
import { kindNoun, weeksText } from './memory-text';
import { Panel, Rows } from './MemoryPanel';
import { trackerTime } from './time-tracker';

/** The title of the things of one kind a thing of the Time tracker links to. */
export function linkedTitle(kind: TrackedLinks['kind']): string {
  return kind === 'project'
    ? t('MemoryPage.Tracked.Projects')
    : kind === 'activity'
      ? t('MemoryPage.Tracked.Activities')
      : t('MemoryPage.Tracked.Products');
}

/** The tasks the Time tracker counted for a thing of `kind`, each with the other things it names. */
export function TrackedTasks({
  part,
  kind,
}: {
  readonly part: TrackedPart;
  readonly kind: string;
}): ReactNode {
  return (
    <Panel title={t('MemoryPage.Tracked.Tasks')}>
      <Rows
        items={part.tasks.map((task, index) => ({ ...task, id: String(index) }))}
        row={(task) => (
          <>
            <span>{task.name}</span>
            <Text typography="meta" tone="muted" render={<span />}>
              {[
                ...(['project', 'activity', 'product'] as const)
                  .filter((other) => other !== kind)
                  .map((other) => task[other]),
                task.ticket,
                trackerTime(task.minutes),
                task.unclear ? t('TimeTracker.Activities.Review') : '',
              ]
                .filter((piece) => piece !== '')
                .join(' · ')}
            </Text>
          </>
        )}
      />
    </Panel>
  );
}

/** The things the Time tracker links a thing to, a panel for each kind, each with its time. */
export function TrackedLinked({
  part,
  onOpen,
}: {
  readonly part: TrackedPart;
  readonly onOpen: (id: string) => void;
}): ReactNode {
  return part.linked.map(({ kind, links }) => (
    <Panel key={kind} title={linkedTitle(kind)}>
      <Rows
        items={links.map((link) => ({ id: link.name, link }))}
        row={({ link }) => (
          <>
            <span>
              {link.id === null ? (
                link.name
              ) : (
                <Button
                  variant="link"
                  size="sm"
                  onClick={() => {
                    if (link.id !== null) {
                      onOpen(link.id);
                    }
                  }}
                >
                  {link.name}
                </Button>
              )}
            </span>
            <Text typography="meta" tone="muted" render={<span />}>
              {trackerTime(link.minutes)}
            </Text>
          </>
        )}
      />
    </Panel>
  ));
}

/**
 * The page of a project, an activity or a product the Time tracker counted in its last days that
 * the profile does not hold: what those days counted for it, the things the schema links it to,
 * and its tasks.
 */
export function MemoryTracked({
  page,
  backLabel,
  onBack,
  onOpen,
}: {
  /** `null` when those days no longer count it. */
  readonly page: TrackedPage | null;
  readonly backLabel: string;
  readonly onBack: () => void;
  readonly onOpen: (id: string) => void;
}): ReactNode {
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
      {page === null ? (
        <Alert id="memory-tracked-gone">{t('MemoryPage.Tracked.Gone')}</Alert>
      ) : (
        <div id="memory-thing" data-source="time-tracker">
          <div className={styles.thingHeader}>
            <Heading typography="display" render={<h1 />}>
              {page.thing.name}
            </Heading>
          </div>
          <div className={styles.thingMeta}>
            <Badge size="xs" variant="secondary">
              {kindNoun(page.thing.kind, page.thing.space)}
            </Badge>
            <Text typography="meta" tone="muted" render={<span />}>
              {t('MemoryPage.Tracked.Recent', { weeks: weeksText(page.weeks) })}
            </Text>
          </div>
          <Text id="memory-tracked-note" typography="meta" tone="muted" render={<p />}>
            {t('MemoryPage.Tracked.Note')}
          </Text>
          <div className={styles.thingColumns}>
            <div className={styles.thingColumn}>
              <TrackedTasks part={page} kind={page.thing.kind} />
            </div>
            <div className={styles.thingColumn}>
              <TrackedLinked part={page} onOpen={onOpen} />
            </div>
          </div>
        </div>
      )}
    </>
  );
}
