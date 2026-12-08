import { createCipheriv, createHash } from 'node:crypto';
import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  chromeCookieValue,
  chromeDataDir,
  chromeKey,
  chromeReader,
  cookieHostKeys,
  keychainPassword,
  readChromeCookies,
  serialReader,
} from '../src/chrome-session';
import type { ChromeCookiesResult } from '../src/chrome-session';
import { SYNTHETIC_PASSWORD, writeChromeProfiles } from './synthetic-chrome';
import type { SyntheticCookie } from './synthetic-chrome';

const NOW = 1_800_000_000;
const LATER = NOW + 86_400;
const EARLIER = NOW - 86_400;

let root: string;
let dataDir: string;
let tempRoot: string;

beforeEach(() => {
  root = mkdtempSync(path.join(tmpdir(), 'chrome-unit-'));
  dataDir = chromeDataDir(path.join(root, 'home'));
  tempRoot = path.join(root, 'tmp');
  mkdirSync(tempRoot);
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
  vi.restoreAllMocks();
});

const cookie = (fields: Partial<SyntheticCookie> & Pick<SyntheticCookie, 'host' | 'name'>) =>
  ({ value: `value-of-${fields.name}`, expires: LATER, ...fields }) satisfies SyntheticCookie;

/** Every file under `dir` with its size, time and hash: what Chrome's own folder looks like. */
function fingerprint(dir: string): string[] {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => {
      const file = path.join(entry.parentPath, entry.name);
      const info = statSync(file);
      const hash = createHash('sha256').update(readFileSync(file)).digest('hex');
      return `${file} ${info.size} ${info.mtimeMs} ${hash}`;
    })
    .sort();
}

const read = (
  hosts: string[],
  password: () => Promise<string | null> = () => Promise.resolve(SYNTHETIC_PASSWORD),
): Promise<ChromeCookiesResult> =>
  readChromeCookies(hosts, { dataDir, password, now: () => NOW, tempRoot });

function names(result: ChromeCookiesResult): string[] {
  if (!result.ok) {
    throw new Error(`no cookies: ${result.problem}`);
  }
  return result.cookies.map((c) => c.name).sort();
}

describe('the cookies of a host', () => {
  it('are its own, and those of its parent domains', () => {
    expect(cookieHostKeys('login.microsoftonline.com')).toEqual([
      'login.microsoftonline.com',
      '.login.microsoftonline.com',
      '.microsoftonline.com',
    ]);
    expect(cookieHostKeys('Example.COM.')).toEqual(['example.com', '.example.com']);
  });

  it('are an address’s own only, and a bare name’s with a dot', () => {
    expect(cookieHostKeys('127.0.0.1')).toEqual(['127.0.0.1']);
    expect(cookieHostKeys('[::1]')).toEqual(['[::1]']);
    expect(cookieHostKeys('localhost')).toEqual(['localhost', '.localhost']);
    expect(cookieHostKeys('')).toEqual([]);
  });
});

describe('reading the cookies of Chrome', () => {
  it('copies what Chrome sends to the named sites, with their attributes, and nothing else', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'Person 1',
        cookies: [
          cookie({ host: '.login.microsoftonline.com', name: 'persistent', sameSite: 0 }),
          cookie({
            host: 'login.microsoftonline.com',
            name: 'host-only',
            httpOnly: false,
            sameSite: 1,
          }),
          cookie({ host: '.microsoftonline.com', name: 'parent', path: '/tenant', sameSite: 2 }),
          cookie({ host: 'app.example.com', name: 'app', secure: false }),
          // Not sent to either site: a sibling, a child, another domain, a bare parent.
          cookie({ host: 'other.microsoftonline.com', name: 'sibling' }),
          cookie({ host: 'deeper.login.microsoftonline.com', name: 'child' }),
          cookie({ host: 'example.org', name: 'elsewhere' }),
          cookie({ host: 'microsoftonline.com', name: 'bare-parent' }),
          // Not to be copied: ended, partitioned to a top site.
          cookie({ host: 'app.example.com', name: 'ended', expires: EARLIER }),
          cookie({ host: 'app.example.com', name: 'partitioned', partition: 'https://news.test' }),
        ],
      },
    ]);
    const result = await read(['app.example.com', 'login.microsoftonline.com']);
    expect(names(result)).toEqual(['app', 'host-only', 'parent', 'persistent']);
    if (!result.ok) {
      return;
    }
    expect(result.profile).toBe('Person 1');
    const by = Object.fromEntries(result.cookies.map((c) => [c.name, c]));
    expect(by.persistent).toEqual({
      url: 'https://login.microsoftonline.com/',
      name: 'persistent',
      value: 'value-of-persistent',
      domain: '.login.microsoftonline.com',
      path: '/',
      secure: true,
      httpOnly: true,
      expirationDate: LATER,
      sameSite: 'no_restriction',
    });
    // A cookie of one host has no domain, so that the session keeps it to that host.
    expect(by['host-only']).toMatchObject({ httpOnly: false, sameSite: 'lax' });
    expect(by['host-only']).not.toHaveProperty('domain');
    expect(by.parent).toMatchObject({
      domain: '.microsoftonline.com',
      path: '/tenant',
      sameSite: 'strict',
    });
    expect(by.app).toMatchObject({
      url: 'http://app.example.com/',
      secure: false,
      sameSite: 'unspecified',
    });
    expect(result.found).toEqual(['app.example.com', 'login.microsoftonline.com']);
    expect(result.missing).toEqual([]);
  });

  it('keeps a cookie that Chrome stored for the session, with no end', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [cookie({ host: 'a.test', name: 's', expires: 0 })],
      },
    ]);
    const result = await read(['a.test']);
    expect(result.ok && result.cookies[0]).not.toHaveProperty('expirationDate');
  });

  it('reads the value of an older database, which has no hash in front of it, and a plain one', async () => {
    writeChromeProfiles(
      dataDir,
      [{ folder: 'Default', name: 'P', cookies: [cookie({ host: 'a.test', name: 'old' })] }],
      {
        version: 20,
      },
    );
    const old = await read(['a.test']);
    expect(old.ok && old.cookies[0]?.value).toBe('value-of-old');

    rmSync(dataDir, { recursive: true });
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [cookie({ host: 'a.test', name: 'plain', storage: 'plain' })],
      },
    ]);
    const plain = await read(['a.test']);
    expect(plain.ok && plain.cookies[0]?.value).toBe('value-of-plain');
  });

  it('says which of the named sites had nothing', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'P', cookies: [cookie({ host: '.a.test', name: 'x' })] },
    ]);
    const result = await read(['www.a.test', 'idp.example']);
    expect(result.ok && [result.found, result.missing]).toEqual([['www.a.test'], ['idp.example']]);
  });

  it('takes the profile used last, and passes over one with nothing for these sites', async () => {
    writeChromeProfiles(
      dataDir,
      [
        { folder: 'Default', name: 'Home', cookies: [cookie({ host: 'a.test', name: 'home' })] },
        { folder: 'Profile 1', name: 'Work', cookies: [cookie({ host: 'a.test', name: 'work' })] },
        { folder: 'Profile 2', name: 'Empty', cookies: [] },
      ],
      { lastUsed: 'Profile 1' },
    );
    const work = await read(['a.test']);
    expect(names(work)).toEqual(['work']);
    expect(work.ok && work.profile).toBe('Work');

    rmSync(dataDir, { recursive: true });

    writeChromeProfiles(
      dataDir,
      [
        { folder: 'Default', name: 'Home', cookies: [cookie({ host: 'a.test', name: 'home' })] },
        { folder: 'Profile 2', name: 'Empty', cookies: [] },
      ],
      { lastUsed: 'Profile 2' },
    );
    expect(names(await read(['a.test']))).toEqual(['home']);
  });

  it('does not read the profiles after the one it takes', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'First', cookies: [cookie({ host: 'a.test', name: 'first' })] },
      {
        folder: 'Profile 1',
        name: 'Second',
        cookies: [cookie({ host: 'a.test', name: 'second' })],
      },
    ]);
    // A second database that is no database would make the read fail, if it were read.
    writeFileSync(path.join(dataDir, 'Profile 1', 'Cookies'), 'not a database');
    expect(names(await read(['a.test']))).toEqual(['first']);
  });

  it('finds the database in the Network folder, where newer Chrome keeps it', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        network: true,
        cookies: [cookie({ host: 'a.test', name: 'net' })],
      },
    ]);
    expect(names(await read(['a.test']))).toEqual(['net']);
  });

  it('does not ask the Keychain when Chrome has nothing for the sites', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'P', cookies: [cookie({ host: 'b.test', name: 'x' })] },
    ]);
    const password = vi.fn(() => Promise.resolve(SYNTHETIC_PASSWORD));
    expect(await read(['a.test'], password)).toEqual({ ok: false, problem: 'no-cookies' });
    expect(password).not.toHaveBeenCalled();
  });

  it('says so when only ended cookies are left', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [cookie({ host: 'a.test', name: 'x', expires: EARLIER })],
      },
    ]);
    expect(await read(['a.test'])).toEqual({ ok: false, problem: 'no-cookies' });
  });

  it('says there is no Chrome when it has no profile', async () => {
    expect(await read(['a.test'])).toEqual({ ok: false, problem: 'no-chrome' });
    mkdirSync(dataDir, { recursive: true });
    expect(await read(['a.test'])).toEqual({ ok: false, problem: 'no-chrome' });
  });

  it('says so when macOS gives no key, whatever the reason', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'P', cookies: [cookie({ host: 'a.test', name: 'x' })] },
    ]);
    expect(await read(['a.test'], () => Promise.resolve(null))).toEqual({
      ok: false,
      problem: 'keychain',
    });
  });

  it('says so when the cookies are in a form it cannot read, or the key is not theirs', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [
          cookie({ host: 'a.test', name: 'bound', storage: 'v20' }),
          cookie({ host: 'a.test', name: 'foreign', storage: 'other-key' }),
        ],
      },
    ]);
    expect(await read(['a.test'])).toEqual({ ok: false, problem: 'unreadable' });
  });

  it('copies what it can read when some of the cookies cannot be', async () => {
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [
          cookie({ host: 'a.test', name: 'bound', storage: 'v20' }),
          cookie({ host: 'a.test', name: 'good' }),
        ],
      },
    ]);
    expect(names(await read(['a.test']))).toEqual(['good']);
  });

  it('says it failed when the database is not one', async () => {
    mkdirSync(path.join(dataDir, 'Default'), { recursive: true });
    writeFileSync(path.join(dataDir, 'Default', 'Cookies'), 'this is not a database');
    expect(await read(['a.test'])).toEqual({ ok: false, problem: 'failed' });
  });

  it('never writes to Chrome’s folder, and leaves no copy of it behind', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'P', cookies: [cookie({ host: 'a.test', name: 'x' })] },
      { folder: 'Profile 1', name: 'Q', cookies: [cookie({ host: 'a.test', name: 'y' })] },
    ]);
    const before = fingerprint(dataDir);
    await read(['a.test']);
    await read(['nothing.test']);
    expect(fingerprint(dataDir)).toEqual(before);
    expect(readdirSync(tempRoot)).toEqual([]);
  });

  it('works on a folder that it may not write to', async () => {
    writeChromeProfiles(dataDir, [
      { folder: 'Default', name: 'P', cookies: [cookie({ host: 'a.test', name: 'x' })] },
    ]);
    chmodSync(path.join(dataDir, 'Default'), 0o500);
    try {
      expect(names(await read(['a.test']))).toEqual(['x']);
    } finally {
      chmodSync(path.join(dataDir, 'Default'), 0o700);
    }
  });

  it('puts neither a value nor the key in a failure, an error or the console', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(() => undefined),
    );
    writeChromeProfiles(dataDir, [
      {
        folder: 'Default',
        name: 'P',
        cookies: [
          cookie({ host: 'a.test', name: 'x', value: 'secret-cookie-value', storage: 'v20' }),
        ],
      },
    ]);
    const outcomes = [
      await read(['a.test']),
      await read(['a.test'], () => Promise.resolve(null)),
      await read(['b.test']),
    ];
    const said = JSON.stringify(outcomes);
    expect(said).not.toContain('secret-cookie-value');
    expect(said).not.toContain(SYNTHETIC_PASSWORD);
    for (const spy of spies) {
      expect(spy).not.toHaveBeenCalled();
    }
  });
});

describe('the value of a cookie', () => {
  const key = chromeKey(SYNTHETIC_PASSWORD);
  const seal = (clear: Buffer): Buffer => {
    const cipher = createCipheriv('aes-128-cbc', key, Buffer.alloc(16, 0x20));
    return Buffer.concat([Buffer.from('v10'), cipher.update(clear), cipher.final()]);
  };

  it('has the hash of its host in front of it from version 24, which is not part of it', () => {
    const hash = createHash('sha256').update('a.test').digest();
    const sealed = seal(Buffer.concat([hash, Buffer.from('the value')]));
    expect(chromeCookieValue('a.test', '', sealed, key, 24)).toBe('the value');
    // Another host's hash, or none: what a wrong key gives now and then is not taken for a value.
    expect(chromeCookieValue('b.test', '', sealed, key, 24)).toBeNull();
    expect(chromeCookieValue('a.test', '', seal(Buffer.from('the value')), key, 24)).toBeNull();
  });

  it('has nothing in front of it before version 24', () => {
    expect(chromeCookieValue('a.test', '', seal(Buffer.from('the value')), key, 20)).toBe(
      'the value',
    );
  });

  it('is the plain column when nothing is encrypted', () => {
    expect(chromeCookieValue('a.test', 'plain', new Uint8Array(), key, 24)).toBe('plain');
  });
});

describe('the password of the Keychain', () => {
  const tool = (script: string): string => {
    const file = path.join(root, 'tool.sh');
    writeFileSync(file, `#!/bin/sh\n${script}\n`, { mode: 0o755 });
    return file;
  };

  it('is what the tool prints, without the line break, and is asked for by name', async () => {
    const args = path.join(root, 'args.txt');
    const file = tool(`printf '%s\\n' "$@" > '${args}'; printf '%s\\n' '${SYNTHETIC_PASSWORD}'`);
    expect(await keychainPassword(file)).toBe(SYNTHETIC_PASSWORD);
    expect(readFileSync(args, 'utf8').split('\n')).toEqual([
      'find-generic-password',
      '-w',
      '-s',
      'Chrome Safe Storage',
      '-a',
      'Chrome',
      '',
    ]);
  });

  it('is nothing when the person says no, when there is no item, and when there is no tool', async () => {
    expect(await keychainPassword(tool('exit 128'))).toBeNull();
    expect(await keychainPassword(tool('exit 44'))).toBeNull();
    expect(await keychainPassword(tool('exit 0'))).toBeNull();
    expect(await keychainPassword(path.join(root, 'missing'))).toBeNull();
  });
});

describe('the reader of this machine’s Chrome', () => {
  const env = { CONSTRUCT_CHROME_KEYCHAIN_TOOL: '/tmp/other-tool' };

  it('is offered on macOS only', () => {
    expect(chromeReader({ platform: 'linux', packaged: false, env })).toBeNull();
    expect(chromeReader({ platform: 'win32', packaged: true, env })).toBeNull();
    expect(chromeReader({ platform: 'darwin', packaged: true, env })).toBeTypeOf('function');
  });
});

describe('one question at a time', () => {
  const found = (host: string): ChromeCookiesResult => ({
    ok: true,
    profile: 'Work',
    cookies: [],
    found: [host],
    missing: [],
  });

  /** A reader whose answers are given by hand, in the order it was asked. */
  function manual() {
    const asked: { hosts: readonly string[]; answer: (r: ChromeCookiesResult) => void }[] = [];
    const reader = serialReader(
      (hosts) =>
        new Promise<ChromeCookiesResult>((resolve) => {
          asked.push({ hosts, answer: resolve });
        }),
    );
    return { asked, reader };
  }

  it('starts a read when the one before it is over, whoever asked', async () => {
    const { asked, reader } = manual();
    const first = reader(['a.example']);
    const second = reader(['b.example']);
    await Promise.resolve();
    expect(asked.map((each) => each.hosts)).toEqual([['a.example']]);
    asked[0]?.answer(found('a.example'));
    expect(await first).toMatchObject({ found: ['a.example'] });
    await vi.waitFor(() => expect(asked).toHaveLength(2));
    expect(asked[1]?.hosts).toEqual(['b.example']);
    asked[1]?.answer(found('b.example'));
    expect(await second).toMatchObject({ found: ['b.example'] });
  });

  it('does not make a read that is no longer wanted when its turn comes', async () => {
    const { asked, reader } = manual();
    let wanted = true;
    const first = reader(['a.example']);
    const second = reader(['b.example'], () => wanted);
    wanted = false;
    await vi.waitFor(() => expect(asked).toHaveLength(1));
    asked[0]?.answer(found('a.example'));
    await first;
    expect(await second).toEqual({ ok: false, problem: 'failed' });
    expect(asked).toHaveLength(1);
  });

  it('goes on after a read that failed', async () => {
    const asked: string[] = [];
    const reader = serialReader((hosts) => {
      asked.push(hosts[0] ?? '');
      return asked.length === 1
        ? Promise.reject(new Error('no'))
        : Promise.resolve(found(hosts[0] ?? ''));
    });
    await expect(reader(['a.example'])).rejects.toThrow('no');
    expect(await reader(['b.example'])).toMatchObject({ found: ['b.example'] });
    expect(asked).toEqual(['a.example', 'b.example']);
  });
});
