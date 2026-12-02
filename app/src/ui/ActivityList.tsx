import type { ReactNode } from 'react';
import type { CommonActivity } from '../dashboard-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { activityGroups, trackerTime } from './time-tracker';
import type { Task } from './time-tracker';

/**
 * The common list of activities with the time, the occurrences, the target frequency and the work
 * behind each; an activity with no work is "Not recorded", and an unclear occurrence is marked
 * for review. It is the same for everyone.
 */
export function ActivityList({
  tasks,
  catalog,
}: {
  readonly tasks: readonly Task[];
  readonly catalog: readonly CommonActivity[];
}): ReactNode {
  if (catalog.length === 0) {
    return null;
  }
  return (
    <section className={styles.activities} aria-label={t('TimeTracker.Activities')}>
      <h3 className={styles.activitiesTitle}>{t('TimeTracker.Activities')}</h3>
      {activityGroups(tasks, catalog).map((group) => (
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
                    {row.occurrences === 0
                      ? t('TimeTracker.Activities.NotRecorded')
                      : `${t(
                          row.occurrences === 1
                            ? 'TimeTracker.Activities.Occurrence.One'
                            : 'TimeTracker.Activities.Occurrence.Many',
                          { count: row.occurrences },
                        )} · ${row.work.join(', ')}`}
                  </span>
                </span>
                <span className={styles.taskTime}>
                  {row.occurrences === 0 ? '–' : trackerTime(row.minutes)}
                </span>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </section>
  );
}
