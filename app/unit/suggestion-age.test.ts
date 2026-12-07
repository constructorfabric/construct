import { describe, expect, it } from 'vitest';
import { ageGroups, ageOf } from '../src/ui/suggestion-age';

const now = new Date(2026, 11, 7, 15, 0, 0);
const at = (hours: number): string => new Date(now.getTime() - hours * 3_600_000).toISOString();

describe('ageOf', () => {
  it('puts what was seen in the last hour first', () => {
    expect(ageOf(at(0.2), now)).toBe('hour');
    expect(ageOf(at(0), now)).toBe('hour');
  });

  it('keeps the rest of the day as today, and the day before as yesterday', () => {
    expect(ageOf(at(1), now)).toBe('today');
    expect(ageOf(at(14), now)).toBe('today');
    expect(ageOf(at(16), now)).toBe('yesterday');
    expect(ageOf(at(38), now)).toBe('yesterday');
  });

  it('calls anything older, and a time it cannot read, earlier', () => {
    expect(ageOf(at(40), now)).toBe('earlier');
    expect(ageOf(at(24 * 20), now)).toBe('earlier');
    expect(ageOf('not a time', now)).toBe('earlier');
  });

  it('counts a time a little ahead of the clock as the last hour', () => {
    expect(ageOf(at(-0.01), now)).toBe('hour');
  });
});

describe('ageGroups', () => {
  it('cuts the list into steps, newest first, each in the order it came, and leaves out the empty ones', () => {
    const items = [
      { id: 'a', time: at(30) },
      { id: 'b', time: at(0.1) },
      { id: 'c', time: at(24 * 9) },
      { id: 'd', time: at(0.3) },
    ];
    const groups = ageGroups(items, now);
    expect(groups.map((group) => group.age)).toEqual(['hour', 'yesterday', 'earlier']);
    expect(groups.map((group) => group.items.map((item) => item.id))).toEqual([
      ['b', 'd'],
      ['a'],
      ['c'],
    ]);
  });

  it('gives no steps for no suggestions', () => {
    expect(ageGroups([], now)).toEqual([]);
  });
});
