import {
  Alert,
  NativeSelect,
  NativeSelectOption,
  Progress,
  ToggleGroup,
  ToggleGroupItem,
} from '@gears-frontx/ui-kit';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { CommonActivity, DashboardDocument, GroupBy, Widget } from '../dashboard-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { periodDays, rangeLabel } from './dashboard-period';
import { SessionsDialog } from './SessionsDialog';
import { ActivityList } from './ActivityList';
import { WidgetCard } from './WidgetCard';
import type { WidgetNumbers } from './useDashboard';
import type { SessionsSource } from './useSessions';
import {
  blockDays,
  distinct,
  filterTasks,
  noTicket,
  percent,
  shownBy,
  spentByValues,
  spentRows,
  tasksOf,
  trackerBlock,
  trackerPeriod,
  trackerTime,
  unassigned,
  unassignedBy,
} from './time-tracker';
import type { SpentBy, Task, TrackerView } from './time-tracker';

/** The tasks a block of the Time tracker was counted as, with the total they add up to. */
function tasksFrom(
  numbers: WidgetNumbers,
): { tasks: Task[]; total: number; activities: readonly CommonActivity[] } | null {
  if (!numbers.ok || !('numbers' in numbers)) {
    return null;
  }
  const { totalMinutes, groups, activities } = numbers.numbers;
  const tasks = tasksOf(groups, totalMinutes);
  return { tasks, total: tasks.reduce((sum, task) => sum + task.minutes, 0), activities };
}

/** What the exports of the page are made from: the block that lists the tasks, as it counted. */
export interface TrackerExport {
  readonly tasks: Task[];
  readonly activities: readonly CommonActivity[];
  /** The labels of the days the block counted, as it counted them. */
  readonly days: readonly string[];
}

/** The tasks of the block of the page that lists them, for the exports; none while not counted. */
export function exportBlock(
  document: DashboardDocument,
  numbers: ReadonlyMap<string, WidgetNumbers>,
  view: TrackerView,
  day: Date,
): TrackerExport | null {
  const widget = trackerBlock(document);
  const counted = widget === undefined ? undefined : numbers.get(widget.id);
  const from = counted === undefined ? null : tasksFrom(counted);
  return widget === undefined || from === null
    ? null
    : {
        tasks: from.tasks,
        activities: from.activities,
        days: blockDays(document, widget, day, view),
      };
}

function CardBody({
  numbers,
  children,
}: {
  readonly numbers: WidgetNumbers | undefined;
  readonly children: (counted: {
    tasks: Task[];
    total: number;
    activities: readonly CommonActivity[];
  }) => ReactNode;
}): ReactNode {
  if (numbers === undefined) {
    return null;
  }
  if (!numbers.ok) {
    return (
      <Alert variant="destructive">
        {t('DashboardPage.Unavailable', { reason: numbers.error })}
      </Alert>
    );
  }
  const counted = tasksFrom(numbers);
  return counted === null ? null : children(counted);
}

interface TrackerProps {
  readonly document: DashboardDocument;
  readonly widget: Widget;
  readonly numbers: WidgetNumbers | undefined;
  readonly day: Date;
  readonly view: TrackerView;
}

function description(props: TrackerProps): string {
  const period = trackerPeriod(props.widget, props.view);
  return `${t(`DashboardPage.Period.${period}`)} · ${rangeLabel(periodDays(period, props.day))}`;
}

function spentGroup(widget: Widget): SpentBy {
  const by = widget.groupBy;
  return spentByValues.find((one) => one === by) ?? 'project';
}

/** "Time spent": the total of the period, and the time by project, activity type, ticket, task, incoming task, meeting, epic or story. */
export function TimeSpentCard(props: TrackerProps): ReactNode {
  const { widget, numbers, view } = props;
  const [by, setBy] = useState<SpentBy>(spentGroup(widget));
  // A grouping the document changes (the chat regroups the block) shows at once; the person's own
  // choice stands until it does.
  const named = spentGroup(widget);
  const [seen, setSeen] = useState(named);
  if (seen !== named) {
    setSeen(named);
    setBy(named);
  }
  const [drill, setDrill] = useState<SessionsSource | null>(null);
  const days = periodDays(trackerPeriod(widget, view), props.day);
  const sessions = widget.sessions ?? props.document.sessions;
  const open = (group: string): void => {
    const groupBy: GroupBy = by;
    setDrill({
      days,
      group,
      sessions,
      groupBy,
      ...(widget.filter === undefined ? {} : { filter: widget.filter }),
    });
  };
  return (
    <WidgetCard title={t('TimeTracker.Spent')} period={description(props)}>
      <CardBody numbers={numbers}>
        {({ tasks, total }) => {
          const rows = spentRows(tasks, by);
          const widest = Math.max(1, ...rows.map((row) => row.minutes));
          return (
            <div className={styles.spent} id={`spent-${widget.id}`}>
              <div className={styles.spentHead}>
                <p className={styles.spentTotal} id={`value-${widget.id}`}>
                  {trackerTime(total)}
                </p>
                <ToggleGroup
                  spacing={0}
                  variant="outline"
                  size="sm"
                  value={[by]}
                  onValueChange={([next]) => {
                    if (spentByValues.some((one) => one === next)) {
                      setBy(next as SpentBy);
                    }
                  }}
                  aria-label={t('TimeTracker.SpentBy')}
                >
                  {spentByValues
                    .filter((one) => shownBy.includes(one) || one === by)
                    .map((one) => (
                      <ToggleGroupItem key={one} value={one} id={`spent-by-${one}`}>
                        {t(`TimeTracker.By.${one}`)}
                      </ToggleGroupItem>
                    ))}
                </ToggleGroup>
              </div>
              {rows.length === 0 ? (
                <p className={styles.tableEmpty}>{t(`TimeTracker.Spent.Empty.${view}`)}</p>
              ) : (
                <ul className={styles.spentRows}>
                  {rows.map((row) => {
                    // The time with no ticket is named in the page's language; its key opens the group.
                    const shown =
                      by === 'ticket' && row.name === noTicket
                        ? t('TimeTracker.NoTicket')
                        : row.name === unassigned && unassignedBy.includes(by)
                          ? t('TimeTracker.Unassigned')
                          : row.label;
                    return (
                      <li key={row.name} className={styles.spentRow}>
                        <span className={styles.spentName}>
                          <button
                            type="button"
                            className={by === 'ticket' ? styles.ticketLink : styles.openName}
                            aria-label={
                              row.ticketUrl === ''
                                ? t('TimeTracker.Ticket.Open', { name: shown })
                                : t('TimeTracker.Ticket.OpenInTracker', { name: shown })
                            }
                            onClick={() => {
                              // A ticket with a link opens in its tracker; the rest open their sessions.
                              if (row.ticketUrl === '') {
                                open(row.name);
                              } else {
                                void window.constructAgent.openLink(row.ticketUrl);
                              }
                            }}
                          >
                            {shown}
                          </button>
                          <span className={styles.spentSub}>
                            {by === 'ticket'
                              ? row.project
                              : t(
                                  row.tasks === 1
                                    ? 'TimeTracker.Tasks.One'
                                    : 'TimeTracker.Tasks.Many',
                                  { count: row.tasks },
                                )}
                          </span>
                        </span>
                        <Progress
                          className={styles.spentBar}
                          value={percent(row.minutes, widest)}
                          aria-label={t('DashboardPage.Share.Of', { name: shown })}
                        />
                        <span className={styles.spentNumber}>
                          {trackerTime(row.minutes)} · {percent(row.minutes, total)}%
                        </span>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          );
        }}
      </CardBody>
      {drill !== null && (
        <SessionsDialog
          source={drill}
          screen={false}
          onClose={() => {
            setDrill(null);
          }}
        />
      )}
    </WidgetCard>
  );
}

/** "Tasks": each task with its project, activity, ticket and time, and filters. */
export function TaskListCard(props: TrackerProps): ReactNode {
  const { widget, numbers, view } = props;
  const [project, setProject] = useState('');
  const [activity, setActivity] = useState('');
  const [drill, setDrill] = useState<{ source: SessionsSource; label: string } | null>(null);
  const days = periodDays(trackerPeriod(widget, view), props.day);
  const open = (task: Task): void => {
    // The key of a task is the agent's own; the title names the task.
    setDrill({ source: { days, group: task.key, widget: widget.id }, label: task.name });
  };
  return (
    <WidgetCard title={t('TimeTracker.Tasks')} period={description(props)}>
      <CardBody numbers={numbers}>
        {({ tasks, activities: catalog }) => {
          // A filter whose choice is not in this period's tasks shows all of them.
          const projects = distinct(tasks, 'project');
          const activities = distinct(tasks, 'activity');
          const useProject = projects.includes(project) ? project : '';
          const useActivity = activities.includes(activity) ? activity : '';
          const shown = filterTasks(tasks, useProject, useActivity);
          return (
            <div className={styles.taskList}>
              <div className={styles.taskList} id={`tasks-${widget.id}`}>
                <div className={styles.taskFilters}>
                  <label className={styles.taskFilter}>
                    <span>{t('TimeTracker.Filter.Project')}</span>
                    <NativeSelect
                      size="sm"
                      aria-label={t('TimeTracker.Filter.Project')}
                      value={useProject}
                      onChange={(event) => {
                        setProject(event.target.value);
                      }}
                    >
                      <NativeSelectOption value="">
                        {t('TimeTracker.Filter.AllProjects')}
                      </NativeSelectOption>
                      {projects.map((name) => (
                        <NativeSelectOption key={name} value={name}>
                          {name}
                        </NativeSelectOption>
                      ))}
                    </NativeSelect>
                  </label>
                  <label className={styles.taskFilter}>
                    <span>{t('TimeTracker.Filter.Activity')}</span>
                    <NativeSelect
                      size="sm"
                      aria-label={t('TimeTracker.Filter.Activity')}
                      value={useActivity}
                      onChange={(event) => {
                        setActivity(event.target.value);
                      }}
                    >
                      <NativeSelectOption value="">
                        {t('TimeTracker.Filter.AllActivities')}
                      </NativeSelectOption>
                      {activities.map((name) => (
                        <NativeSelectOption key={name} value={name}>
                          {name}
                        </NativeSelectOption>
                      ))}
                    </NativeSelect>
                  </label>
                </div>
                {shown.length === 0 ? (
                  <p className={styles.tableEmpty}>
                    {t(
                      tasks.length === 0 ? 'TimeTracker.Tasks.Empty' : 'TimeTracker.Tasks.NoMatch',
                    )}
                  </p>
                ) : (
                  <ul className={styles.taskRows}>
                    <li className={`${styles.taskRow} ${styles.taskHead}`} aria-hidden="true">
                      <span>{t('TimeTracker.Tasks.Column.Task')}</span>
                      <span>{t('TimeTracker.Tasks.Column.Time')}</span>
                    </li>
                    {shown.map((task) => (
                      <li key={task.key} className={styles.taskRow}>
                        <span className={styles.taskBody}>
                          <span className={styles.taskName}>
                            <button
                              type="button"
                              className={styles.openName}
                              aria-label={t('TimeTracker.Ticket.Open', { name: task.name })}
                              onClick={() => {
                                open(task);
                              }}
                            >
                              {task.name}
                            </button>
                            {task.unclear && (
                              <span className={styles.activityReview}>
                                {t('TimeTracker.Activities.Review')}
                              </span>
                            )}
                          </span>
                          <span className={styles.taskMeta}>
                            {task.product === '' ? '' : `${task.product} · `}
                            {task.project} · {task.activity} ·{' '}
                            {task.ticket === '' ? (
                              t('TimeTracker.NoTicket')
                            ) : task.ticketUrl === '' ? (
                              task.ticket
                            ) : (
                              <button
                                type="button"
                                className={styles.ticketLink}
                                aria-label={t('TimeTracker.Ticket.OpenInTracker', {
                                  name: task.ticket,
                                })}
                                onClick={() => {
                                  void window.constructAgent.openLink(task.ticketUrl);
                                }}
                              >
                                {task.ticket}
                              </button>
                            )}
                          </span>
                        </span>
                        <span className={styles.taskTime}>{trackerTime(task.minutes)}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              <ActivityList tasks={tasks} catalog={catalog} />
            </div>
          );
        }}
      </CardBody>
      {drill !== null && (
        <SessionsDialog
          source={drill.source}
          label={drill.label}
          screen={false}
          onClose={() => {
            setDrill(null);
          }}
        />
      )}
    </WidgetCard>
  );
}
