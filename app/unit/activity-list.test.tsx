import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { ActivityList } from '../src/ui/ActivityList';
import type { Task } from '../src/ui/time-tracker';

const catalog = [
  { name: 'Market analysis', group: 'Identify the opportunity', frequency: 'Once' },
  { name: 'Persona definition', group: 'Define target customers', frequency: 'Annual' },
];

const task: Task = {
  key: 'k',
  name: 'Size the market',
  product: '',
  project: 'Learn',
  activity: 'Market analysis',
  ticket: '',
  minutes: 60,
  sessions: 1,
  unclear: false,
} as Task;

describe('ActivityList', () => {
  it('says so in one line when no activity has time, even with no list sent', () => {
    for (const list of [catalog, []]) {
      const out = renderToStaticMarkup(<ActivityList tasks={[]} catalog={list} />);
      expect(out).toContain('No activities with time in this period.');
      expect(out).not.toContain('<li');
    }
  });

  it('shows only the groups and activities with time', () => {
    const out = renderToStaticMarkup(<ActivityList tasks={[task]} catalog={catalog} />);
    expect(out).toContain('Market analysis');
    expect(out).toContain('Identify the opportunity');
    expect(out).not.toContain('Persona definition');
    expect(out).not.toContain('Define target customers');
  });

  it('shows nothing for work an older agent sent with no list', () => {
    expect(renderToStaticMarkup(<ActivityList tasks={[task]} catalog={[]} />)).toBe('');
  });
});
