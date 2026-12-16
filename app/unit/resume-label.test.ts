import { describe, expect, it } from 'vitest';
import {
  nextMidnight,
  pausedUntil,
  resumeLabel,
  resumeReason,
  resumesAt,
} from '../src/resume-label';

const now = new Date(2026, 11, 15, 14, 0);

describe('resumeLabel', () => {
  it.each([
    [new Date(2026, 11, 15, 15, 0), { kind: 'today', time: '15:00', date: 'Tue 15 Dec' }],
    [new Date(2026, 11, 16, 0, 0), { kind: 'tomorrow', time: '00:00', date: 'Wed 16 Dec' }],
    [new Date(2026, 11, 21, 9, 0), { kind: 'day', time: '09:00', date: 'Mon 21 Dec' }],
  ])('tells %s as %o', (at, said) => {
    expect(resumeLabel(at.getTime(), now)).toEqual(said);
  });
});

describe('resumesAt and pausedUntil', () => {
  it.each([
    [new Date(2026, 11, 15, 15, 0), 'Resumes at 15:00', 'Collection paused until 15:00'],
    [
      new Date(2026, 11, 16, 0, 0),
      'Resumes tomorrow at 00:00',
      'Collection paused until tomorrow at 00:00',
    ],
    [
      new Date(2026, 11, 21, 9, 0),
      'Resumes Mon 21 Dec at 09:00',
      'Collection paused until Mon 21 Dec at 09:00',
    ],
  ])('say %s as "%s" and "%s"', (at, settings, menu) => {
    expect(resumesAt(at.getTime(), now)).toBe(settings);
    expect(pausedUntil(at.getTime(), now)).toBe(menu);
  });
});

describe('nextMidnight', () => {
  it('is the next local midnight', () => {
    expect(nextMidnight(now)).toBe(new Date(2026, 11, 16, 0, 0).getTime());
  });
});

describe('resumeReason', () => {
  const at = now.getTime();
  it('keeps the reason back for the first minute, and without one says nothing', () => {
    expect(resumeReason(at, new Date(at + 30_000), 'why')).toBeNull();
    expect(resumeReason(at, new Date(at + 60_000), 'why')).toBeNull();
    expect(resumeReason(at, new Date(at + 90_000), 'why')).toBe('why');
    expect(resumeReason(at, new Date(at + 90_000), null)).toBeNull();
  });
});
