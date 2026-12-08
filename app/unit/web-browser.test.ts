import { describe, expect, it } from 'vitest';
import { browserTarget } from '../src/web-browser';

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
