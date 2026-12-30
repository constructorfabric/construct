import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { handleSquirrelEvent, squirrelEvent } from '../src/squirrel-startup';

const program = 'C:\\Users\\me\\AppData\\Local\\construct\\app-1.0.0\\construct-browser.exe';
const eventOf = (argument?: string, platform: NodeJS.Platform = 'win32') =>
  squirrelEvent(platform, argument === undefined ? [program] : [program, argument], program);

describe('a start by the Windows installer', () => {
  it('makes the shortcuts after an install and an update, and removes them before a removal', () => {
    const made = { update: ['--createShortcut=construct-browser.exe'] };
    expect(eventOf('--squirrel-install')).toEqual(made);
    expect(eventOf('--squirrel-updated')).toEqual(made);
    expect(eventOf('--squirrel-uninstall')).toEqual({
      update: ['--removeShortcut=construct-browser.exe'],
    });
  });

  it('asks for nothing when this version was replaced', () => {
    expect(eventOf('--squirrel-obsolete')).toEqual({ update: null });
  });

  it('is no other start: the first one after the install, one with a link, one on another system', () => {
    expect(eventOf()).toBeNull();
    expect(eventOf('--squirrel-firstrun')).toBeNull();
    expect(eventOf('https://example.org')).toBeNull();
    expect(eventOf('--squirrel-install', 'darwin')).toBeNull();
    expect(eventOf('--squirrel-install', 'linux')).toBeNull();
  });
});

describe('what the app does then', () => {
  let dir = '';
  beforeEach(() => {
    dir = mkdtempSync(path.join(tmpdir(), 'cb-squirrel-'));
    mkdirSync(path.join(dir, 'app-1.0.0'));
  });
  afterEach(() => {
    rmSync(dir, { recursive: true, force: true });
  });
  const inDir = () => path.join(dir, 'app-1.0.0', 'construct-browser.exe');

  it('ends at once when nothing is asked for', () => {
    const quit = vi.fn();
    handleSquirrelEvent({ update: null }, inDir(), quit);
    expect(quit).toHaveBeenCalledOnce();
  });

  it.skipIf(process.platform === 'win32')(
    'runs the Update.exe above the folder of the version, and ends after it',
    async () => {
      const said = path.join(dir, 'said');
      writeFileSync(path.join(dir, 'Update.exe'), `#!/bin/sh\necho "$@" > "${said}"\n`, {
        mode: 0o755,
      });
      await new Promise<void>((resolve) => {
        handleSquirrelEvent({ update: ['--createShortcut=a.exe'] }, inDir(), resolve);
      });
      expect(readFileSync(said, 'utf8')).toBe('--createShortcut=a.exe\n');
    },
  );

  it('ends when there is no Update.exe', async () => {
    await new Promise<void>((resolve) => {
      handleSquirrelEvent({ update: ['--createShortcut=a.exe'] }, inDir(), resolve);
    });
  });
});
