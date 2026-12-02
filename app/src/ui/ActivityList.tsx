import type { ReactNode } from 'react';
import type { CommonActivity } from '../dashboard-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { activityGroups, groupsWithTime, occurrenceText, trackerTime } from './time-tracker';
import type { Task } from './time-tracker';

/**
 * The activities of the common list that have time in the period, with the time, the occurrences,
 * the target frequency and the work behind each; an unclear occurrence is marked for review. A
 * group with no such activity is left out, and a period with none says so.
 */
export function ActivityList({
  tasks,
  catalog,
}: {
  readonly tasks: readonly Task[];
  readonly catalog: readonly CommonActivity[];
}): ReactNode {
  // An agent that sends no list while it has tasks is an older one: there is nothing to match. With
  // no tasks the list is empty too, and the section says so.
  if (catalog.length === 0 && tasks.length > 0) {
    return null;
  }
  const groups = groupsWithTime(activityGroups(tasks, catalog));
  return (
    <section className={styles.activities} aria-label={t('TimeTracker.Activities')}>
      <h3 className={styles.activitiesTitle}>{t('TimeTracker.Activities')}</h3>
      {groups.length === 0 && (
        <p className={styles.taskMeta}>{t('TimeTracker.Activities.Empty')}</p>
      )}
      {groups.map((group) => (
        <div key={group.name} className={styles.activityGroup}>
          <div className={styles.activityGroupHead}>
            <span className={styles.activityGroupName}>{group.name}</span>
            <span className={styles.activityFrequency}>
              {t('TimeTracker.Activities.Target', { frequency: group.frequency })}
            </span>
          </div>
          <ul className={styles.activityRows}>
            {group.rows.map((row) => (
              <li key={row.name} className={styles.activityRow}>
                <span className={styles.activityBody}>
                  <span className={styles.activityName}>
                    {row.name}
                    {row.review && (
                      <span className={styles.activityReview}>
                        {t('TimeTracker.Activities.Review')}
                      </span>
                    )}
                  </span>
                  <span className={styles.taskMeta}>
                    {`${occurrenceText(row.occurrences)} · ${row.work.join(', ')}`}
                  </span>
                </span>
                <span className={styles.taskTime}>{trackerTime(row.minutes)}</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </section>
  );
}
