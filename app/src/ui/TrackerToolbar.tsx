import { Button, Heading, ToggleGroup, ToggleGroupItem } from '@gears-frontx/ui-kit';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { addDays, format, startOfDay } from 'date-fns';
import { t } from '../translation';
import styles from './app.module.css';
import { csvName, reachesToday, tasksCsv, trackerLabel } from './time-tracker';
import type { Task, TrackerView } from './time-tracker';

/** Hands the text to the person as a file, the way a link to a download does. */
function download(name: string, text: string): void {
  const link = window.document.createElement('a');
  link.href = URL.createObjectURL(new Blob([text], { type: 'text/csv;charset=utf-8' }));
  link.download = name;
  window.document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => {
    URL.revokeObjectURL(link.href);
  }, 1000);
}

/**
 * The head of the Time tracker: its name with the Day / Week switch, the period with its arrows,
 * the export of the period and the time the numbers were counted.
 */
export function TrackerToolbar({
  view,
  day,
  tasks,
  updatedAt,
  onView,
  onDay,
}: {
  readonly view: TrackerView;
  readonly day: Date;
  /** What the page lists, for the export; none while it is not counted. */
  readonly tasks: readonly Task[] | null;
  readonly updatedAt: Date | null;
  readonly onView: (view: TrackerView) => void;
  readonly onDay: (day: Date) => void;
}): ReactNode {
  const today = startOfDay(new Date());
  const current = reachesToday(day, view, today);
  const step = view === 'day' ? 1 : 7;
  const move = (days: number): void => {
    onDay(addDays(day, days));
  };
  return (
    <>
      <div className={`${styles.toolbar} ${styles.trackerHead}`}>
        <Heading typography="display" render={<h1 />}>
          {t('TimeTracker.Title')}
        </Heading>
        <ToggleGroup
          spacing={0}
          variant="outline"
          value={[view]}
          onValueChange={([next]) => {
            if (next === 'day' || next === 'week') {
              onView(next);
            }
          }}
          aria-label={t('TimeTracker.View')}
        >
          <ToggleGroupItem value="day" id="tracker-view-day">
            {t('TimeTracker.View.day')}
          </ToggleGroupItem>
          <ToggleGroupItem value="week" id="tracker-view-week">
            {t('TimeTracker.View.week')}
          </ToggleGroupItem>
        </ToggleGroup>
      </div>
      <div className={styles.toolbar}>
        <div
          className={styles.toolbarGroup}
          role="group"
          aria-label={t('DashboardPage.Navigation')}
        >
          <Button
            id="tracker-previous"
            variant="outline"
            size="sm"
            aria-label={t(`TimeTracker.Previous.${view}`)}
            icon={<ChevronLeft />}
            onClick={() => {
              move(-step);
            }}
          />
          <span id="dashboard-period" className={styles.toolbarPeriod}>
            {trackerLabel(day, view, today)}
          </span>
          <Button
            id="tracker-next"
            variant="outline"
            size="sm"
            aria-label={t(`TimeTracker.Next.${view}`)}
            title={current ? t('TimeTracker.NextNone') : t(`TimeTracker.Next.${view}`)}
            icon={<ChevronRight />}
            disabled={current}
            onClick={() => {
              move(step);
            }}
          />
        </div>
        <div className={styles.toolbarGroup}>
          {updatedAt !== null && (
            <span id="tracker-updated" className={styles.toolbarPeriod}>
              {t('TimeTracker.Updated', { time: format(updatedAt, 'HH:mm') })}
            </span>
          )}
          <Button
            id="tracker-export"
            variant="outline"
            size="sm"
            title={t('TimeTracker.Export.Hint')}
            disabled={tasks === null || tasks.length === 0}
            onClick={() => {
              if (tasks !== null) {
                download(csvName(day, view), tasksCsv(tasks, day, view));
              }
            }}
          >
            {t('TimeTracker.Export')}
          </Button>
        </div>
      </div>
    </>
  );
}
