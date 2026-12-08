import { Button, Heading, Tabs, TabsList, TabsTrigger } from '@gears-frontx/ui-kit';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { addDays, startOfDay } from 'date-fns';
import { t } from '../translation';
import styles from './app.module.css';
import { LogMyTime } from './LogMyTime';
import { reachesToday, trackerLabel } from './time-tracker';
import type { TrackerView } from './time-tracker';

/**
 * The head of My tracker: its name, then the period with its arrows and the Day / Week switch.
 */
export function TrackerToolbar({
  view,
  day,
  onView,
  onDay,
}: {
  readonly view: TrackerView;
  readonly day: Date;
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
      <Heading typography="display" render={<h1 />}>
        {t('TimeTracker.Title')}
      </Heading>
      <div className={`${styles.toolbar} ${styles.trackerBar}`}>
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
          <LogMyTime />
          <Tabs
            value={view}
            onValueChange={(next) => {
              if (next === 'day' || next === 'week') {
                onView(next);
              }
            }}
          >
            <TabsList className={styles.trackerTabs} aria-label={t('TimeTracker.View')}>
              <TabsTrigger value="day" id="tracker-view-day">
                {t('TimeTracker.View.day')}
              </TabsTrigger>
              <TabsTrigger value="week" id="tracker-view-week">
                {t('TimeTracker.View.week')}
              </TabsTrigger>
            </TabsList>
          </Tabs>
        </div>
      </div>
    </>
  );
}
