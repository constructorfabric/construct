import {
  Alert,
  Badge,
  Button,
  Heading,
  Text,
  ToggleGroup,
  ToggleGroupItem,
} from '@gears-frontx/ui-kit';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { addDays, startOfDay } from 'date-fns';
import { t } from '../translation';
import styles from './app.module.css';
import { dueLabel, goalsOf, sampleTasks, tasksIn } from './plan-sample';
import { trackerLabel, trackerRange } from './time-tracker';
import type { TrackerView } from './time-tracker';

/**
 * The Plan: the goals of the day or the week and the tasks due in it, with the Day / Week switch
 * and arrows of the Time tracker. Nothing serves goals yet, so it shows sample data and says so.
 */
export function PlanPage(): ReactNode {
  const [view, setView] = useState<TrackerView>('day');
  const [day, setDay] = useState(() => startOfDay(new Date()));
  const today = startOfDay(new Date());
  const step = view === 'day' ? 1 : 7;
  const atToday = trackerRange(day, view)[0].getTime() === trackerRange(today, view)[0].getTime();
  const goals = goalsOf(view);
  const tasks = tasksIn(sampleTasks, day, view, today);
  return (
    <>
      <div className={`${styles.toolbar} ${styles.trackerHead}`}>
        <Heading typography="display" render={<h1 />}>
          {t('Plan.Title')}
        </Heading>
        <ToggleGroup
          spacing={0}
          variant="outline"
          value={[view]}
          onValueChange={([next]) => {
            if (next === 'day' || next === 'week') {
              // A period of the other kind starts from today, as in the Time tracker.
              setView(next);
              setDay(today);
            }
          }}
          aria-label={t('TimeTracker.View')}
        >
          <ToggleGroupItem value="day" id="plan-view-day">
            {t('TimeTracker.View.day')}
          </ToggleGroupItem>
          <ToggleGroupItem value="week" id="plan-view-week">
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
            id="plan-previous"
            variant="outline"
            size="sm"
            aria-label={t(`TimeTracker.Previous.${view}`)}
            icon={<ChevronLeft />}
            onClick={() => {
              setDay(addDays(day, -step));
            }}
          />
          <span id="plan-period" className={styles.toolbarPeriod}>
            {trackerLabel(day, view, today)}
          </span>
          <Button
            id="plan-next"
            variant="outline"
            size="sm"
            aria-label={t(`TimeTracker.Next.${view}`)}
            icon={<ChevronRight />}
            onClick={() => {
              setDay(addDays(day, step));
            }}
          />
        </div>
        {atToday ? null : (
          <Button
            id="plan-today"
            variant="outline"
            size="sm"
            onClick={() => {
              setDay(today);
            }}
          >
            {t('Plan.Today')}
          </Button>
        )}
      </div>
      <Alert id="plan-sample" role="status">
        {t('Plan.Sample')}
      </Alert>
      <section aria-labelledby="plan-goals-title">
        <Heading id="plan-goals-title" typography="heading-1" render={<h2 />}>
          {t(`Plan.Goals.${view}`)}
        </Heading>
        <ul id="plan-goals" className={styles.planList}>
          {goals.map((goal) => (
            <li key={goal.id} className={styles.planRow}>
              <input type="checkbox" checked={goal.done} disabled aria-label={goal.text} />
              <span className={goal.done ? styles.planDone : undefined}>{goal.text}</span>
            </li>
          ))}
        </ul>
      </section>
      <section aria-labelledby="plan-tasks-title">
        <Heading id="plan-tasks-title" typography="heading-1" render={<h2 />}>
          {t('Plan.Tasks')}
        </Heading>
        {tasks.length === 0 ? (
          <Text id="plan-tasks-empty" tone="muted">
            {t('Plan.NoTasks')}
          </Text>
        ) : (
          <ul id="plan-tasks" className={styles.planList}>
            {tasks.map((task) => (
              <li key={task.id} className={styles.planRow}>
                <span className={styles.planTitle}>{task.title}</span>
                <Text tone="muted">{task.project}</Text>
                <Badge variant={task.dueIn < 0 ? 'destructive' : 'secondary'}>
                  {task.dueIn < 0
                    ? t('Plan.Late', { date: dueLabel(task, today) })
                    : t('Plan.Due', { date: dueLabel(task, today) })}
                </Badge>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
