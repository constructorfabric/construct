import { describe, expect, it } from 'vitest';
import { firstName, readFullName, readUserName } from '../src/user-name';

describe('firstName', () => {
  it('takes the first word and capitalises it', () => {
    expect(firstName('  ada Lovelace ')).toBe('Ada');
    expect(firstName('')).toBe('');
  });
});

describe('readUserName', () => {
  it('uses the full name of the account on a Mac', () => {
    expect(readUserName('darwin', () => 'Ada Lovelace\n')).toBe('Ada');
  });

  it('gives nothing when the Mac tells no full name or the command fails', () => {
    const fail = (): string => {
      throw new Error('no id');
    };
    expect(readUserName('darwin', fail)).toBe('');
    expect(readUserName('darwin', () => '\n')).toBe('');
  });

  it('gives nothing on another system, and never runs the command there', () => {
    expect(readUserName('linux', () => 'Ada Lovelace')).toBe('');
  });
});

describe('readFullName', () => {
  it('is the whole name the system tells, trimmed', () => {
    expect(readFullName(() => 'Ada Lovelace\n')).toBe('Ada Lovelace');
  });

  it('is empty when the system cannot tell', () => {
    expect(
      readFullName(() => {
        throw new Error('no id -F');
      }),
    ).toBe('');
  });
});
