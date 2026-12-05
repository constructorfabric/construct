import { describe, expect, it } from 'vitest';
import { dueLabel, goalsOf, tasksIn } from '../src/ui/plan-sample';
import type { PlanTask } from '../src/ui/plan-sample';

/** Wednesday 25 November 2026. */
const today = new Date(2026, 10, 25);

const task = (id: string, dueIn: number): PlanTask => ({ id, title: id, project: 'P', dueIn });
const tasks = [
  task('late', -1),
  task('today', 0),
  task('tomorrow', 1),
  task('saturday', 3),
  task('next', 6),
];
const ids = (list: readonly PlanTask[]) => list.map((item) => item.id);

describe('tasksIn', () => {
  it('lists the tasks due on a day, with the late ones on today', () => {
    expect(ids(tasksIn(tasks, today, 'day', today))).toEqual(['late', 'today']);
  });
  it('keeps the late tasks off other days', () => {
    expect(ids(tasksIn(tasks, new Date(2026, 10, 26), 'day', today))).toEqual(['tomorrow']);
  });
  it('lists a Monday-to-Sunday week, soonest first', () => {
    expect(ids(tasksIn(tasks, today, 'week', today))).toEqual([
      'late',
      'today',
      'tomorrow',
      'saturday',
    ]);
  });
  it('lists the next week without the late tasks', () => {
    expect(ids(tasksIn(tasks, new Date(2026, 11, 1), 'week', today))).toEqual(['next']);
  });
  it('is empty for a week without tasks', () => {
    expect(tasksIn(tasks, new Date(2026, 11, 20), 'week', today)).toEqual([]);
  });
});

describe('goals and labels', () => {
  it('has the goals of the day and of the week', () => {
    expect(goalsOf('day').map((goal) => goal.text)).toEqual([
      'Review the open pull requests',
      'Write the release notes',
      'Reply to the partner questions',
    ]);
    expect(goalsOf('week').map((goal) => goal.text)).toEqual([
      'Ship the new desktop design',
      'Close the open onboarding bugs',
      'Plan the next sprint',
    ]);
  });
  it('writes a due date', () => {
    expect(dueLabel(task('tomorrow', 1), today)).toBe('Thu, Nov 26');
  });
});
