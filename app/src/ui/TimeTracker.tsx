import {
  Alert,
  Button,
  NativeSelect,
  NativeSelectOption,
  ToggleGroup,
  ToggleGroupItem,
} from '@gears-frontx/ui-kit';
import { Clock, Download, ListChecks } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import type { CommonActivity, DashboardDocument, GroupBy, Widget } from '../dashboard-protocol';
import { trackedTotal } from '../today-tracked';
import { t } from '../translation';
import styles from './app.module.css';
import { periodDays } from './dashboard-period';
import { download } from './download';
import { SessionsDialog } from './SessionsDialog';
import { ActivityList } from './ActivityList';
import { WidgetCard } from './WidgetCard';
import type { WidgetNumbers } from './useDashboard';
import type { SessionsSource } from './useSessions';
import {
  csvName,
  distinct,
  filterTasks,
  noTicket,
  segmentColour,
  spentByValues,
  spentRows,
  spentTabs,
  tasksCsv,
  tasksOf,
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
  return { tasks, total: trackedTotal(groups, totalMinutes), activities };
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
  /** Opens a ticket's address beside the chat, in the browser window of the app. */
  readonly onOpenLink: (address: string) => void;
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
    <WidgetCard
      title={t('TimeTracker.Spent')}
      icon={<Clock />}
      action={
        <ToggleGroup
          spacing={0}
          variant="default"
          size="sm"
          value={[by]}
          onValueChange={([next]) => {
            if (spentByValues.some((one) => one === next)) {
              setBy(next as SpentBy);
            }
          }}
          aria-label={t('TimeTracker.SpentBy')}
        >
          {spentTabs(named, by).map((one) => (
            <ToggleGroupItem key={one} value={one} id={`spent-by-${one}`}>
              {t(`TimeTracker.By.${one}`)}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      }
    >
      <CardBody numbers={numbers}>
        {({ tasks, total }) => {
          const rows = spentRows(tasks, by);
          return (
            <div className={styles.spent} id={`spent-${widget.id}`}>
              <p className={styles.spentHead}>
                <span className={styles.spentTotal} id={`value-${widget.id}`}>
                  {trackerTime(total)}
                </span>
                <span className={styles.spentNote}>{t(`TimeTracker.Spent.Total.${view}`)}</span>
              </p>
              {rows.length === 0 ? (
                <p className={styles.tableEmpty}>{t(`TimeTracker.Spent.Empty.${view}`)}</p>
              ) : (
                <>
                  {/* One bar, each row as wide as its time: the widths add up to the whole bar. */}
                  <div
                    className={styles.stack}
                    id={`spent-bar-${widget.id}`}
                    role="img"
                    aria-label={t('TimeTracker.Spent.Bar', {
                      total: trackerTime(total),
                      by: t(`TimeTracker.By.${by}`).toLowerCase(),
                    })}
                  >
                    {rows.map((row, index) => (
                      <span
                        key={row.name}
                        className={styles.stackSegment}
                        style={{ flexGrow: row.minutes, background: segmentColour(index, row, by) }}
                      />
                    ))}
                  </div>
                  <ul className={styles.spentRows}>
                    {rows.map((row, index) => {
                      // The time with no ticket is named in the page's language; its key opens the group.
                      const shown =
                        by === 'ticket' && row.name === noTicket
                          ? t('TimeTracker.NoTicket')
                          : row.name === unassigned && unassignedBy.includes(by)
                            ? t('TimeTracker.Unassigned')
                            : row.label;
                      const linked = by === 'ticket' && row.ticketUrl !== '';
                      // An id with no address opens the sessions and says so with a dotted line, as in
                      // the Tasks list; the time with no ticket is not an id.
                      const plainTicket = by === 'ticket' && !linked && row.name !== noTicket;
                      // Under the name: the project of a ticket, or how many tasks the row adds up.
                      const note =
                        by === 'ticket'
                          ? row.project
                          : t(
                              row.tasks === 1 ? 'TimeTracker.Tasks.One' : 'TimeTracker.Tasks.Many',
                              {
                                count: row.tasks,
                              },
                            );
                      return (
                        <li key={row.name} className={styles.spentRow}>
                          <span
                            className={styles.spentSwatch}
                            style={{ backgroundColor: segmentColour(index, row, by) }}
                            aria-hidden="true"
                          />
                          <span className={styles.spentName}>
                            <button
                              type="button"
                              className={
                                linked
                                  ? styles.ticketLink
                                  : plainTicket
                                    ? styles.ticketText
                                    : styles.rowName
                              }
                              title={shown}
                              aria-label={
                                linked
                                  ? t('TimeTracker.Ticket.OpenInTracker', { name: shown })
                                  : t('TimeTracker.Ticket.Open', { name: shown })
                              }
                              onClick={() => {
                                // A ticket with a link opens beside the chat; the rest open their sessions.
                                if (linked) {
                                  props.onOpenLink(row.ticketUrl);
                                } else {
                                  open(row.name);
                                }
                              }}
                            >
                              {shown}
                            </button>
                            <span className={styles.spentSub} title={note}>
                              {note}
                            </span>
                          </span>
                          <span className={styles.spentNumber}>
                            {trackerTime(row.minutes)} · {row.share}%
                          </span>
                        </li>
                      );
                    })}
                  </ul>
                </>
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
          // The list gives way to the ticket's window; the block under it stays as it is.
          onOpenLink={(address) => {
            setDrill(null);
            props.onOpenLink(address);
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
  const sessions = widget.sessions ?? props.document.sessions;
  const open = (task: Task): void => {
    // The key of a task is the agent's own; the title names the task.
    setDrill({ source: { days, group: task.key, widget: widget.id }, label: task.name });
  };
  // A ticket with no known address opens its sessions, as it does in the rows of Time spent.
  const openTicket = (task: Task): void => {
    const groupBy: GroupBy = 'ticket';
    setDrill({
      source: {
        days,
        group: task.ticket,
        sessions,
        groupBy,
        ...(widget.filter === undefined ? {} : { filter: widget.filter }),
      },
      label: task.ticket,
    });
  };
  return (
    <WidgetCard title={t('TimeTracker.Tasks')} icon={<ListChecks />}>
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
                <div className={styles.taskTools}>
                  <div className={styles.taskFilters}>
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
                  </div>
                  <div className={styles.taskActions}>
                    <Button
                      id="tracker-export"
                      variant="outline"
                      icon={<Download />}
                      title={t('TimeTracker.Export.Hint')}
                      disabled={tasks.length === 0}
                      onClick={() => {
                        download(
                          csvName(props.day, view),
                          tasksCsv(tasks, props.day, view),
                          'text/csv;charset=utf-8',
                        );
                      }}
                    >
                      {t('TimeTracker.Export')}
                    </Button>
                  </div>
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
                              className={styles.rowName}
                              aria-label={t('TimeTracker.Ticket.Open', { name: task.name })}
                              onClick={() => {
                                open(task);
                              }}
                            >
                              {task.name}
                            </button>
                          </span>
                          <span className={styles.taskMeta}>
                            {task.product === '' ? '' : `${task.product} · `}
                            {task.project} · {task.activity} ·{' '}
                            {task.ticket === '' ? (
                              t('TimeTracker.NoTicket')
                            ) : (
                              // The id is a control of its own, apart from the name of the task: it
                              // opens the ticket's page beside the tracker, or, with no address, its sessions.
                              <button
                                type="button"
                                className={
                                  task.ticketUrl === '' ? styles.ticketText : styles.ticketLink
                                }
                                title={task.ticket}
                                aria-label={
                                  task.ticketUrl === ''
                                    ? t('TimeTracker.Ticket.Open', { name: task.ticket })
                                    : t('TimeTracker.Ticket.OpenInTracker', { name: task.ticket })
                                }
                                onClick={() => {
                                  if (task.ticketUrl === '') {
                                    openTicket(task);
                                  } else {
                                    props.onOpenLink(task.ticketUrl);
                                  }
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
          onOpenLink={(address) => {
            setDrill(null);
            props.onOpenLink(address);
          }}
        />
      )}
    </WidgetCard>
  );
}
