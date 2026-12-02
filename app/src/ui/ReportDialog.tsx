import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { SwitchRow } from './components/SwitchRow';
import { download } from './download';
import { buildReport, reportMarkdown, reportName } from './time-report';
import type { ReportLine } from './time-report';
import type { TrackerExport } from './TimeTracker';
import { occurrenceText, percent, trackerTime } from './time-tracker';
import type { SpentRow } from './time-tracker';

function Rows({
  title,
  total,
  rows,
}: {
  readonly title: string;
  readonly total: number;
  readonly rows: readonly SpentRow[];
}): ReactNode {
  return (
    <section className={styles.reportSection}>
      <h3 className={styles.activitiesTitle}>{title}</h3>
      <ul className={styles.spentRows}>
        {rows.map((row) => (
          <li key={row.name} className={styles.taskRow}>
            <span>{row.name}</span>
            <span className={styles.taskTime}>
              {trackerTime(row.minutes)} · {percent(row.minutes, total)}%
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Lines({
  id,
  title,
  minutes,
  rows,
}: {
  readonly id: string;
  readonly title: string;
  readonly minutes: number;
  readonly rows: readonly ReportLine[];
}): ReactNode {
  return (
    <section className={styles.reportSection} id={id}>
      <h3 className={styles.activitiesTitle}>
        {title} · {trackerTime(minutes)}
      </h3>
      {rows.length === 0 ? (
        <p className={styles.tableEmpty}>{t('TimeTracker.Report.None')}</p>
      ) : (
        <ul className={styles.spentRows}>
          {rows.map((row, index) => (
            <li key={`${row.name}-${index}`} className={styles.taskRow}>
              <span className={styles.taskBody}>
                <span className={styles.taskName}>{row.name}</span>
                <span className={styles.taskMeta}>
                  {row.project} · {row.activity}
                </span>
              </span>
              <span className={styles.taskTime}>{trackerTime(row.minutes)}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/**
 * The report for the lead, as it will be written to the file: the time by activity and by
 * project, the activities with their target and occurrences, the urgent requests, the meetings
 * and the time no ticket accounts for. Titles of urgent requests are off until the PM asks.
 */
export function ReportDialog({
  exported,
  requestTitles,
  onRequestTitles,
  onClose,
}: {
  readonly exported: TrackerExport;
  readonly requestTitles: boolean;
  readonly onRequestTitles: (on: boolean) => void;
  readonly onClose: () => void;
}): ReactNode {
  const { tasks, activities, days } = exported;
  const report = buildReport(tasks, activities, days, { requestTitles });
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent className={styles.reportContent} closeLabel={t('TimeTracker.Report.Close')}>
        <DialogHeader>
          <DialogTitle>{t('TimeTracker.Report.Title', { period: report.period })}</DialogTitle>
          <DialogDescription id="report-total">
            {t(requestTitles ? 'TimeTracker.Report.Total.Titles' : 'TimeTracker.Report.Total', {
              time: trackerTime(report.totalMinutes),
            })}
          </DialogDescription>
        </DialogHeader>
        <SwitchRow
          id="report-titles"
          label={t('TimeTracker.Report.Titles')}
          description={t('TimeTracker.Report.Titles.Hint')}
          checked={requestTitles}
          onChange={onRequestTitles}
        />
        <div className={styles.reportBody} id="report-body">
          <Rows
            title={t('TimeTracker.Report.ByActivity')}
            total={report.totalMinutes}
            rows={report.byActivity}
          />
          <Rows
            title={t('TimeTracker.Report.ByProject')}
            total={report.totalMinutes}
            rows={report.byProject}
          />
          <Lines
            id="report-tasks"
            title={t('TimeTracker.Tasks')}
            minutes={report.tasks.minutes}
            rows={report.tasks.lines}
          />
          {/* Not the page's list: no review badge and no work names, which may carry a title. */}
          <section className={styles.reportSection} id="report-activities">
            <h3 className={styles.activitiesTitle}>{t('TimeTracker.Activities')}</h3>
            {report.activities.map((group) => (
              <div key={group.name}>
                <div className={styles.activityGroupHead}>
                  <span className={styles.activityGroupName}>{group.name}</span>
                  <span className={styles.activityFrequency}>
                    {t('TimeTracker.Activities.Target', { frequency: group.frequency })}
                  </span>
                </div>
                <ul className={styles.spentRows}>
                  {group.rows.map((row) => (
                    <li key={row.name} className={styles.taskRow}>
                      <span>{row.name}</span>
                      <span className={styles.taskTime}>
                        {row.occurrences === 0
                          ? t('TimeTracker.Activities.NotRecorded')
                          : `${occurrenceText(row.occurrences)} · ${trackerTime(row.minutes)}`}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </section>
          <Lines
            id="report-urgent"
            title={t('TimeTracker.Report.Urgent')}
            minutes={report.urgent.minutes}
            rows={report.urgent.lines}
          />
          <Lines
            id="report-meetings"
            title={t('TimeTracker.Report.Meetings')}
            minutes={report.meetings.minutes}
            rows={report.meetings.lines}
          />
          <Lines
            id="report-unassigned"
            title={t('TimeTracker.Report.Unassigned')}
            minutes={report.unassigned.minutes}
            rows={report.unassigned.lines}
          />
        </div>
        <DialogFooter>
          <Button
            id="report-download"
            onClick={() => {
              download(reportName(days), reportMarkdown(report), 'text/markdown;charset=utf-8');
            }}
          >
            {t('TimeTracker.Report.Download')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
