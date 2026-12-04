import { describe, expect, it } from 'vitest';
import { firstName, readUserName } from '../src/user-name';

describe('firstName', () => {
  it('takes the first word and capitalises it', () => {
    expect(firstName('  ada Lovelace ')).toBe('Ada');
    expect(firstName('')).toBe('');
  });
});

describe('readUserName', () => {
  it('uses the full name of the account on a Mac', () => {
    expect(readUserName('darwin', () => 'Ada Lovelace\n', () => 'alovelace')).toBe('Ada');
  });

  it('falls back to the account name when the full name cannot be read', () => {
    const fail = (): string => {
      throw new Error('no id');
    };
    expect(readUserName('darwin', fail, () => 'alovelace')).toBe('Alovelace');
    expect(readUserName('linux', fail, () => 'ada')).toBe('Ada');
  });

  it('gives nothing when the system tells no name', () => {
    const fail = (): string => {
      throw new Error('none');
    };
    expect(readUserName('linux', fail, fail)).toBe('');
  });
});
