import { describe, expect, it, vi } from 'vitest';
import type {
  DashboardDocument,
  DashboardResult,
  DocumentResult,
  GroupMinutes,
  Widget,
} from '../src/dashboard-protocol';
import { todayTracked, trackedTotal } from '../src/today-tracked';
import { periodDays } from '../src/ui/dashboard-period';
import { tasksOf } from '../src/ui/time-tracker';

const now = new Date(2026, 11, 15, 10, 30);

function widget(id: string, kind: Widget['kind']): Widget {
  return { id, kind, position: { column: 0, row: 0, width: 12, height: 6 } };
}

function documentOf(widgets: Widget[]): DocumentResult {
  const document: DashboardDocument = {
    title: 'My tracker',
    period: 'today',
    sessions: 'mine',
    source: 'ai',
    widgets,
    hiddenProjects: [],
  } as unknown as DashboardDocument;
  return { ok: true, document, problem: null };
}

const groups: GroupMinutes[] = [
  { key: 'A-1', minutes: 20.4, share: 0.5, sessions: 1 },
  { key: 'A-2', minutes: 20.4, share: 0.5, sessions: 1 },
];

function numbersOf(): DashboardResult {
  return {
    ok: true,
    totalMinutes: 41,
    sessionCount: 2,
    days: [],
    groups,
    activities: [],
  } as unknown as DashboardResult;
}

describe('the time tracked today', () => {
  it('counts today the way My tracker does', async () => {
    const numbers = vi.fn(async () => numbersOf());
    const result = await todayTracked(
      { document: async () => documentOf([widget('w1', 'task_list')]), numbers },
      now,
    );
    expect(numbers).toHaveBeenCalledWith({ days: periodDays('today', now), widget: 'w1' });
    expect(result).toBe(trackedTotal(groups, 41));
    expect(trackedTotal(groups, 41)).toBe(
      tasksOf(groups, 41).reduce((sum, task) => sum + task.minutes, 0),
    );
  });

  it('is null without a tracker block', async () => {
    const numbers = vi.fn(async () => numbersOf());
    const result = await todayTracked(
      { document: async () => documentOf([widget('t', 'table')]), numbers },
      now,
    );
    expect(result).toBeNull();
    expect(numbers).not.toHaveBeenCalled();
  });

  it('is null while the history is read', async () => {
    const result = await todayTracked(
      {
        document: async () => documentOf([widget('w1', 'task_list')]),
        numbers: async () => ({ ok: false, error: 'reading', reading: true }),
      },
      now,
    );
    expect(result).toBeNull();
  });

  it('is null when the document cannot be read', async () => {
    const result = await todayTracked(
      { document: async () => ({ ok: false, error: 'no' }), numbers: async () => numbersOf() },
      now,
    );
    expect(result).toBeNull();
  });
});
