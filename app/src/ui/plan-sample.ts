import { addDays, format, startOfDay } from 'date-fns';
import { mondayOf } from './dashboard-period';
import type { TrackerView } from './time-tracker';

/** A goal of a day or of a week. */
export interface Goal {
  readonly id: string;
  readonly text: string;
  readonly done: boolean;
}

/** A task with the day it is due, counted from today. */
export interface PlanTask {
  readonly id: string;
  readonly title: string;
  readonly project: string;
  /** Days from today: negative is late. */
  readonly dueIn: number;
}

/** A project of the placeholder page. */
export interface SampleProject {
  readonly id: string;
  readonly name: string;
  readonly summary: string;
}

// Nothing serves goals, tasks or projects yet: these are sample data, shown as such.
const dayGoals: readonly Goal[] = [
  { id: 'd1', text: 'Review the open pull requests', done: true },
  { id: 'd2', text: 'Write the release notes', done: false },
  { id: 'd3', text: 'Reply to the partner questions', done: false },
];

const weekGoals: readonly Goal[] = [
  { id: 'w1', text: 'Ship the new desktop design', done: false },
  { id: 'w2', text: 'Close the open onboarding bugs', done: true },
  { id: 'w3', text: 'Plan the next sprint', done: false },
];

export const sampleTasks: readonly PlanTask[] = [
  { id: 't1', title: 'Fix the sidebar rail focus ring', project: 'Construct Browser', dueIn: -1 },
  { id: 't2', title: 'Write the release notes', project: 'Construct Browser', dueIn: 0 },
  { id: 't3', title: 'Check the phone pairing on Android', project: 'Construct Mobile', dueIn: 1 },
  { id: 't4', title: 'Draft the sprint plan', project: 'Planning', dueIn: 3 },
  { id: 't5', title: 'Review the agent socket change', project: 'Construct Agent', dueIn: 6 },
];

export const sampleProjects: readonly SampleProject[] = [
  { id: 'p1', name: 'Construct Browser', summary: 'The app on the computer' },
  { id: 'p2', name: 'Construct Mobile', summary: 'The app on the phone' },
  { id: 'p3', name: 'Construct Agent', summary: 'The agent that collects and answers' },
];

export function goalsOf(view: TrackerView): readonly Goal[] {
  return view === 'day' ? dayGoals : weekGoals;
}

/** The date a task is due, from the day the page is opened on. */
export function dueDate(task: PlanTask, today: Date): Date {
  return addDays(startOfDay(today), task.dueIn);
}

/** The tasks due in the period, with the late ones on the day they are shown on, soonest first. */
export function tasksIn(
  tasks: readonly PlanTask[],
  day: Date,
  view: TrackerView,
  today: Date,
): PlanTask[] {
  const from = view === 'day' ? startOfDay(day) : mondayOf(day);
  const to = view === 'day' ? from : addDays(from, 6);
  const now = startOfDay(today);
  return tasks
    .filter((task) => {
      const due = dueDate(task, now);
      const late = due < now;
      return (due >= from && due <= to) || (late && now >= from && now <= to);
    })
    .sort((a, b) => a.dueIn - b.dueIn);
}

/** How a due date reads in the list: `Sat, Dec 5`. */
export function dueLabel(task: PlanTask, today: Date): string {
  return format(dueDate(task, today), 'EEE, MMM d');
}
