import { describe, expect, it } from 'vitest';
import { deepLinkAddress, deepLinkInArguments } from '../src/deep-link';

const trusted = ['https://exam.example'];
const link = (address: string): string =>
  `construct://glasshouse?url=${encodeURIComponent(address)}`;

describe('deep links', () => {
  it('opens an address on a trusted origin, with its path and query', () => {
    expect(deepLinkAddress(link('https://exam.example/s/1?token=a b'), trusted)).toBe(
      'https://exam.example/s/1?token=a%20b',
    );
  });

  it('refuses an address that is not trusted, however it is written', () => {
    for (const address of [
      'https://other.example/',
      'https://exam.example.evil.test/',
      'http://exam.example/',
      'https://exam.example@evil.test/',
      'file:///etc/passwd',
      'javascript:alert(1)',
    ]) {
      expect(deepLinkAddress(link(address), trusted), address).toBeNull();
    }
  });

  it('refuses any link when nothing is trusted, another scheme, another target or no address', () => {
    expect(deepLinkAddress(link('https://exam.example/'), [])).toBeNull();
    expect(
      deepLinkAddress('other://glasshouse?url=https%3A%2F%2Fexam.example%2F', trusted),
    ).toBeNull();
    expect(
      deepLinkAddress('construct://settings?url=https%3A%2F%2Fexam.example%2F', trusted),
    ).toBeNull();
    expect(deepLinkAddress('construct://glasshouse', trusted)).toBeNull();
    expect(deepLinkAddress('construct://glasshouse?url=', trusted)).toBeNull();
    expect(deepLinkAddress(7, trusted)).toBeNull();
  });

  it('finds the link in a command line', () => {
    expect(deepLinkInArguments(['app', '--flag', 'construct://glasshouse?url=x'])).toBe(
      'construct://glasshouse?url=x',
    );
    expect(deepLinkInArguments(['app', 'https://exam.example'])).toBeNull();
  });
});
