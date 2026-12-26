import { Alert, Text } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import type { Related, TrackedPage } from './memory-model';
import { MemoryHeader } from './MemoryHeader';
import { Panel, Rows } from './MemoryPanel';
import { MemoryRelated } from './MemoryRelated';
import { trackerTime } from './time-tracker';

/** The tasks the Time tracker counted for a thing, each with the other things it names. */
function TrackedTasks({ page }: { readonly page: TrackedPage }): ReactNode {
  return (
    <Panel title={t('MemoryPage.Tracked.Tasks')}>
      <Rows
        items={page.tasks.map((task, index) => ({ ...task, id: String(index) }))}
        row={(task) => (
          <>
            <span>{task.name}</span>
            <Text typography="meta" tone="muted" render={<span />}>
              {[
                ...(['project', 'activity', 'product'] as const)
                  .filter((other) => other !== page.thing.kind)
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

/**
 * The page of a project, an activity or a product the Time tracker counted in its last days that
 * the profile does not hold: its tasks of those days and the things they link it to.
 */
export function MemoryTracked({
  page,
  related,
  onBack,
  onOpen,
}: {
  /** `null` when those days no longer count it. */
  readonly page: TrackedPage | null;
  readonly related: readonly Related[];
  readonly onBack: () => void;
  readonly onOpen: (id: string) => void;
}): ReactNode {
  return (
    <>
      <MemoryHeader thing={page?.thing} title={page?.thing.name} onBack={onBack} />
      {page === null ? (
        <Alert id="memory-tracked-gone">{t('MemoryPage.Tracked.Gone')}</Alert>
      ) : (
        <div id="memory-thing" data-source="time-tracker">
          <Text
            id="memory-tracked-note"
            typography="meta"
            tone="muted"
            render={<p />}
            className={styles.trackedNote}
          >
            {t('MemoryPage.Tracked.Note')}
          </Text>
          <div className={styles.thingColumns}>
            <div className={styles.thingColumn}>
              <TrackedTasks page={page} />
            </div>
            <div className={styles.thingColumn}>
              <MemoryRelated items={related} onOpen={onOpen} />
            </div>
          </div>
        </div>
      )}
    </>
  );
}
