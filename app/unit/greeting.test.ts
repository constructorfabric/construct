import { describe, expect, it } from 'vitest';
import { greeting } from '../src/ui/greeting';

describe('greeting', () => {
  it('follows the hour of the day', () => {
    expect(greeting(4, 'Ada')).toBe('Good evening, Ada');
    expect(greeting(5, 'Ada')).toBe('Good morning, Ada');
    expect(greeting(11, 'Ada')).toBe('Good morning, Ada');
    expect(greeting(12, 'Ada')).toBe('Good afternoon, Ada');
    expect(greeting(17, 'Ada')).toBe('Good afternoon, Ada');
    expect(greeting(18, 'Ada')).toBe('Good evening, Ada');
  });

  it('asks the plain question when the name is not known', () => {
    expect(greeting(9, '')).toBe('What can I help with?');
  });
});
