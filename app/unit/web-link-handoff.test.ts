import { describe, expect, it } from 'vitest';
import { createWebLinkHandoff, webAddressOfArguments } from '../src/web-link-handoff';

describe('what the system hands to the app', () => {
  it('opens a web address at once when the app is up', () => {
    const handoff = createWebLinkHandoff();
    const opened: string[] = [];
    handoff.ready((address) => opened.push(address));
    handoff.receive('https://example.com/a');
    handoff.receive('http://example.com/b');
    expect(opened).toEqual(['https://example.com/a', 'http://example.com/b']);
  });

  it('keeps the addresses that come before the app is up, in order, and opens each once', () => {
    const handoff = createWebLinkHandoff();
    handoff.receive('https://example.com/first');
    handoff.receive('https://example.com/second');
    const opened: string[] = [];
    handoff.ready((address) => opened.push(address));
    expect(opened).toEqual(['https://example.com/first', 'https://example.com/second']);
    handoff.ready((address) => opened.push(address));
    expect(opened).toHaveLength(2);
  });

  it('opens nothing that is not a web address', () => {
    const handoff = createWebLinkHandoff();
    const opened: string[] = [];
    handoff.ready((address) => opened.push(address));
    for (const raw of [
      'file:///etc/hosts',
      'javascript:alert(1)',
      'mailto:a@example.com',
      'construct://glasshouse',
      'example.com',
      '',
      undefined,
      null,
      42,
      {},
    ]) {
      handoff.receive(raw);
    }
    expect(opened).toEqual([]);
  });

  it('focuses the lock screen but waits for a new workspace to receive links', () => {
    const opened: string[] = [];
    let focused = 0;
    const handoff = createWebLinkHandoff(() => focused++);
    handoff.ready(() => {
      throw new Error('the previous workspace is gone');
    });
    handoff.pause();
    handoff.receive('file:///etc/hosts');
    handoff.receive('https://example.com/first');
    handoff.receive('https://example.com/second');
    expect(focused).toBe(2);
    handoff.ready((address) => opened.push(address));
    expect(opened).toEqual(['https://example.com/first', 'https://example.com/second']);
  });
});

describe('the address in the arguments of a launch', () => {
  it('is the first web address', () => {
    expect(
      webAddressOfArguments([
        '--no-sandbox',
        'notes.txt',
        'https://example.com/x',
        'http://other.example/',
      ]),
    ).toBe('https://example.com/x');
  });

  it('is none when no argument is one', () => {
    expect(webAddressOfArguments(['--flag', 'file:///etc/hosts', 'javascript:1'])).toBeNull();
    expect(webAddressOfArguments([])).toBeNull();
  });
});
