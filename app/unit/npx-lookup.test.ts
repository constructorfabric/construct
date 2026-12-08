import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { findNpx, isExecutableFile, npxFolders } from '../src/npx-lookup';

describe('npxFolders', () => {
  it('are the places the agent looks in after PATH, the person’s own first', () => {
    expect(npxFolders('/Users/me')).toEqual([
      '/Users/me/.local/bin',
      '/Users/me/.claude/local',
      '/Users/me/.npm-global/bin',
      '/Users/me/.volta/bin',
      '/Users/me/.bun/bin',
      '/opt/homebrew/bin',
      '/usr/local/bin',
      '/usr/bin',
    ]);
  });
});

describe('findNpx', () => {
  /** A lookup in which exactly these files can be run. */
  const runnable = (...files: string[]) => {
    const asked: string[] = [];
    return {
      asked,
      executable: (file: string) => {
        asked.push(file);
        return files.includes(file);
      },
    };
  };

  it('is the first npx on PATH', () => {
    const { executable } = runnable('/b/npx', '/c/npx', '/Users/me/.volta/bin/npx');
    expect(findNpx({ PATH: '/a:/b:/c' }, 'linux', '/Users/me', executable)).toBe('/b/npx');
  });

  it('goes on to the places of the person’s own installs and the system’s, in order', () => {
    expect(
      findNpx(
        { PATH: '/usr/bin:/bin' },
        'darwin',
        '/Users/me',
        runnable('/opt/homebrew/bin/npx', '/usr/local/bin/npx').executable,
      ),
    ).toBe('/opt/homebrew/bin/npx');
    expect(
      findNpx(
        {},
        'darwin',
        '/Users/me',
        runnable('/opt/homebrew/bin/npx', '/Users/me/.volta/bin/npx').executable,
      ),
    ).toBe('/Users/me/.volta/bin/npx');
  });

  it('does not take a relative folder of PATH, and is null when there is none anywhere', () => {
    const none = runnable();
    expect(findNpx({ PATH: 'bin:.:' }, 'linux', '/h', none.executable)).toBeNull();
    expect(none.asked.every((file) => path.isAbsolute(file))).toBe(true);
    expect(findNpx({ PATH: '/a' }, 'linux', '/h', runnable('bin/npx').executable)).toBeNull();
  });

  it('is npx.cmd on Windows, on PATH only', () => {
    expect(findNpx({ PATH: 'C:\\n;C:\\node' }, 'win32', 'C:\\Users\\me', () => false)).toBeNull();
    const seen: string[] = [];
    findNpx({ PATH: process.platform === 'win32' ? 'C:\\n' : '/n' }, 'win32', '/h', (file) => {
      seen.push(file);
      return false;
    });
    expect(seen.every((file) => file.endsWith('npx.cmd'))).toBe(true);
    expect(seen.some((file) => file.includes('.volta'))).toBe(false);
  });
});

describe('isExecutableFile', () => {
  let dir = '';
  beforeEach(() => {
    dir = mkdtempSync(path.join(tmpdir(), 'cb-npx-'));
  });
  afterEach(() => {
    rmSync(dir, { recursive: true, force: true });
  });

  it('is true for a file that can be run, and not for one that cannot, a folder or a missing one', () => {
    const run = path.join(dir, 'npx');
    writeFileSync(run, '#!/bin/sh\n');
    chmodSync(run, 0o755);
    const plain = path.join(dir, 'plain');
    writeFileSync(plain, 'x');
    chmodSync(plain, 0o644);
    const folder = path.join(dir, 'folder');
    mkdirSync(folder);
    expect(isExecutableFile(run)).toBe(true);
    if (process.platform !== 'win32') {
      expect(isExecutableFile(plain)).toBe(false);
    }
    expect(isExecutableFile(folder)).toBe(false);
    expect(isExecutableFile(path.join(dir, 'missing'))).toBe(false);
  });

  it('finds an npx put on PATH for real', () => {
    const bin = path.join(dir, 'bin');
    mkdirSync(bin);
    const run = path.join(bin, 'npx');
    writeFileSync(run, '#!/bin/sh\n');
    chmodSync(run, 0o755);
    if (process.platform !== 'win32') {
      expect(findNpx({ PATH: `${bin}:/nowhere` }, process.platform, dir)).toBe(run);
    }
  });
});
