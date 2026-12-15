import { describe, expect, it } from 'vitest';
import { nextMidnight, resumeLabel, resumeReason } from '../src/resume-label';

const now = new Date(2026, 11, 15, 14, 0);

describe('resumeLabel', () => {
  it.each([
    [new Date(2026, 11, 15, 15, 0), '15:00'],
    [new Date(2026, 11, 16, 0, 0), 'tomorrow at 00:00'],
    [new Date(2026, 11, 21, 9, 0), 'Mon 21 Dec at 09:00'],
  ])('says %s as %s', (at, said) => {
    expect(resumeLabel(at.getTime(), now)).toBe(said);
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
