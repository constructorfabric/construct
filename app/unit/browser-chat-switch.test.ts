import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FileBrowserChat, parseBrowserChat } from '../src/browser-chat-switch';

let dir = '';
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), 'cb-browser-chat-'));
});
afterEach(() => {
  vi.restoreAllMocks();
  rmSync(dir, { recursive: true, force: true });
});

describe('parseBrowserChat', () => {
  it('is off only when the file says so', () => {
    expect(parseBrowserChat({ version: 1, enabled: false })).toBe(false);
    for (const raw of [
      { enabled: true },
      {},
      null,
      'off',
      0,
      [],
      { enabled: 'false' },
      { enabled: 0 },
    ]) {
      expect(parseBrowserChat(raw)).toBe(true);
    }
  });
});

describe('FileBrowserChat', () => {
  const file = () => path.join(dir, 'data', 'browser-chat.json');

  it('is on when there is no file', () => {
    expect(new FileBrowserChat(file()).enabled()).toBe(true);
  });

  it('is on when the file cannot be read or is not JSON', () => {
    mkdirSync(path.dirname(file()), { recursive: true });
    writeFileSync(file(), 'not json {');
    expect(new FileBrowserChat(file()).enabled()).toBe(true);
    // A folder where the file should be cannot be read as one.
    rmSync(file());
    mkdirSync(file());
    expect(new FileBrowserChat(file()).enabled()).toBe(true);
  });

  it('keeps a change in the file, which only this user can read, and reads it back', () => {
    const chat = new FileBrowserChat(file());
    expect(chat.set(false)).toBe(false);
    expect(chat.enabled()).toBe(false);
    expect(JSON.parse(readFileSync(file(), 'utf8'))).toEqual({ version: 1, enabled: false });
    expect(new FileBrowserChat(file()).enabled()).toBe(false);
    if (process.platform !== 'win32') {
      chmodSync(path.dirname(file()), 0o700);
      expect(new FileBrowserChat(file()).set(true)).toBe(true);
      expect(new FileBrowserChat(file()).enabled()).toBe(true);
    }
  });

  it('takes only a boolean from the window, and tells the listeners about a real change only', () => {
    const chat = new FileBrowserChat(file());
    const heard: boolean[] = [];
    chat.listen((enabled) => heard.push(enabled));
    for (const raw of ['no', 0, null, undefined, {}, 'false']) {
      expect(chat.set(raw)).toBe(true);
    }
    expect(chat.set(true)).toBe(true);
    expect(heard).toEqual([]);
    expect(chat.set(false)).toBe(false);
    expect(chat.set(false)).toBe(false);
    expect(chat.set(true)).toBe(true);
    expect(heard).toEqual([false, true]);
  });

  it('keeps the switch as it was when the change cannot be written, tells the window so, and logs it', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    // A file in the place of the folder: nothing can be written under it.
    writeFileSync(path.join(dir, 'data'), 'x');
    const chat = new FileBrowserChat(file());
    const heard: boolean[] = [];
    chat.listen((enabled) => heard.push(enabled));
    expect(chat.set(false)).toBe(true);
    expect(chat.enabled()).toBe(true);
    expect(error).toHaveBeenCalledOnce();
    expect(heard).toEqual([]);
    // A later change that can be written is kept.
    rmSync(path.join(dir, 'data'));
    expect(chat.set(false)).toBe(false);
    expect(new FileBrowserChat(file()).enabled()).toBe(false);
    expect(heard).toEqual([false]);
    // And one that cannot, from off, leaves it off.
    rmSync(file());
    mkdirSync(file());
    expect(chat.set(true)).toBe(false);
    expect(chat.enabled()).toBe(false);
  });
});
