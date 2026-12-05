import { describe, expect, it } from 'vitest';
import { dueLabel, goalsOf, sampleTasks, tasksIn } from '../src/ui/plan-sample';

/** Wednesday 25 November 2026. */
const today = new Date(2026, 10, 25);

describe('tasksIn', () => {
  it('lists the tasks due on a day, with the late ones on today', () => {
    expect(tasksIn(sampleTasks, today, 'day', today).map((task) => task.id)).toEqual(['t1', 't2']);
  });
  it('keeps the late tasks off other days', () => {
    const tomorrow = new Date(2026, 10, 26);
    expect(tasksIn(sampleTasks, tomorrow, 'day', today).map((task) => task.id)).toEqual(['t3']);
  });
  it('lists a Monday-to-Sunday week, soonest first', () => {
    expect(tasksIn(sampleTasks, today, 'week', today).map((task) => task.id)).toEqual([
      't1',
      't2',
      't3',
      't4',
    ]);
  });
  it('is empty for a week without tasks', () => {
    expect(tasksIn(sampleTasks, new Date(2026, 11, 20), 'week', today)).toEqual([]);
  });
});

describe('goals and labels', () => {
  it('has goals for the day and for the week', () => {
    expect(goalsOf('day')).not.toEqual(goalsOf('week'));
  });
  it('writes a due date', () => {
    expect(dueLabel(sampleTasks[2]!, today)).toBe('Thu, Nov 26');
  });
});
