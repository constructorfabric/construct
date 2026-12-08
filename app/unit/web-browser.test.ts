import { describe, expect, it } from 'vitest';
import {
  BROWSER_START_VARIABLE,
  DEFAULT_BROWSER_START_ADDRESS,
  browserStartAddress,
  browserTarget,
} from '../src/web-browser';

describe('browserTarget', () => {
  it('opens an address, with https when it has no scheme', () => {
    expect(browserTarget('https://example.com/a?b=1')).toBe('https://example.com/a?b=1');
    expect(browserTarget('http://example.com/')).toBe('http://example.com/');
    expect(browserTarget('example.com/docs')).toBe('https://example.com/docs');
    expect(browserTarget('  example.com  ')).toBe('https://example.com/');
    expect(browserTarget('localhost')).toBe('https://localhost/');
    expect(browserTarget('localhost:3000/app')).toBe('https://localhost:3000/app');
    expect(browserTarget('127.0.0.1:8080')).toBe('https://127.0.0.1:8080/');
  });

  it('searches for what is not an address', () => {
    expect(browserTarget('cats')).toBe('https://duckduckgo.com/?q=cats');
    expect(browserTarget('how to bake bread')).toBe(
      'https://duckduckgo.com/?q=how%20to%20bake%20bread',
    );
    // A phrase with a dot in it is still a phrase.
    expect(browserTarget('what is node.js')).toBe('https://duckduckgo.com/?q=what%20is%20node.js');
    expect(browserTarget('a&b=c#d')).toBe('https://duckduckgo.com/?q=a%26b%3Dc%23d');
  });

  it('opens nothing for an address of another kind, and never searches for one', () => {
    for (const text of [
      'file:///etc/hosts',
      'javascript:alert(1)',
      'mailto:someone@example.com',
      'data:text/html,hi',
      'ftp://example.com/',
    ]) {
      expect(browserTarget(text), text).toBeNull();
    }
  });

  it('opens nothing for an empty text or a thing that is not a text', () => {
    for (const raw of ['', '   ', 42, null, undefined, {}]) {
      expect(browserTarget(raw)).toBeNull();
    }
  });
});

describe('browserStartAddress', () => {
  const builtIn = 'https://built-in.example/';

  it('is the address of the environment when it is a web address, with https when it has no scheme', () => {
    expect(
      browserStartAddress({ [BROWSER_START_VARIABLE]: 'http://localhost:3000/a' }, builtIn),
    ).toBe('http://localhost:3000/a');
    expect(browserStartAddress({ [BROWSER_START_VARIABLE]: 'example.com' }, builtIn)).toBe(
      'https://example.com/',
    );
  });

  it('is none when the variable is set to an empty text, so the first tab is blank', () => {
    expect(browserStartAddress({ [BROWSER_START_VARIABLE]: '' }, builtIn)).toBeNull();
    expect(browserStartAddress({ [BROWSER_START_VARIABLE]: '  ' }, builtIn)).toBeNull();
  });

  it('is the Fabric Pass site when the environment says nothing useful', () => {
    expect(browserStartAddress({}, builtIn)).toBe(builtIn);
    for (const value of ['file:///etc/hosts', 'javascript:alert(1)', 'mailto:a@example.com']) {
      expect(browserStartAddress({ [BROWSER_START_VARIABLE]: value }, builtIn), value).toBe(
        builtIn,
      );
    }
    // With no address given, the default one.
    expect(browserStartAddress({})).toBe(DEFAULT_BROWSER_START_ADDRESS);
    expect(DEFAULT_BROWSER_START_ADDRESS).toBe('https://pass.cfabric.org/');
  });

  it('does not take the address of Glasshouse from its variable', () => {
    expect(
      browserStartAddress({ CONSTRUCT_GLASSHOUSE_URL: 'https://glass.example/' }, builtIn),
    ).toBe(builtIn);
  });
});
