import { Button, Heading, ToggleGroup, ToggleGroupItem } from '@gears-frontx/ui-kit';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { addDays, format, startOfDay } from 'date-fns';
import { t } from '../translation';
import styles from './app.module.css';
import { download } from './download';
import { ReportDialog } from './ReportDialog';
import type { TrackerExport } from './TimeTracker';
import { csvName, reachesToday, tasksCsv, trackerLabel } from './time-tracker';
import type { TrackerView } from './time-tracker';

/**
 * The head of the Time tracker: its name, with the time the numbers were counted and the exports of
 * the period at the other end, then the period with its arrows and the Day / Week switch.
 */
export function TrackerToolbar({
  view,
  day,
  exported,
  updatedAt,
  onView,
  onDay,
}: {
  readonly view: TrackerView;
  readonly day: Date;
  /** What the page lists, for the exports; none while it is not counted. */
  readonly exported: TrackerExport | null;
  readonly updatedAt: Date | null;
  readonly onView: (view: TrackerView) => void;
  readonly onDay: (day: Date) => void;
}): ReactNode {
  const [reporting, setReporting] = useState(false);
  // Kept here, so a report that closes while the numbers are counted again keeps the choice.
  const [requestTitles, setRequestTitles] = useState(false);
  const tasks = exported?.tasks ?? null;
  const today = startOfDay(new Date());
  const current = reachesToday(day, view, today);
  const step = view === 'day' ? 1 : 7;
  const move = (days: number): void => {
    onDay(addDays(day, days));
  };
  return (
    <>
      <div className={styles.toolbar}>
        <Heading typography="display" render={<h1 />}>
          {t('TimeTracker.Title')}
        </Heading>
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
                download(csvName(day, view), tasksCsv(tasks, day, view), 'text/csv;charset=utf-8');
              }
            }}
          >
            {t('TimeTracker.Export')}
          </Button>
          <Button
            id="tracker-report"
            variant="outline"
            size="sm"
            title={t('TimeTracker.Report.Hint')}
            disabled={tasks === null || tasks.length === 0}
            onClick={() => {
              setReporting(true);
            }}
          >
            {t('TimeTracker.Report')}
          </Button>
        </div>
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
        <ToggleGroup
          spacing={0}
          variant="default"
          size="sm"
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
      {reporting && exported !== null && (
        <ReportDialog
          exported={exported}
          requestTitles={requestTitles}
          onRequestTitles={setRequestTitles}
          onClose={() => {
            setReporting(false);
          }}
        />
      )}
    </>
  );
}
