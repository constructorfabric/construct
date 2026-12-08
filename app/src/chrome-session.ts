import { execFile } from 'node:child_process';
import { createDecipheriv, createHash, pbkdf2Sync } from 'node:crypto';
import { copyFile, mkdtemp, readFile, rm, stat } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { isRecord } from './agent-json';
import type { ChromeSignInProblem } from './link-panel';

/**
 * The person's own sign-in of Google Chrome, copied into the link panel's session on macOS.
 *
 * Electron cannot do what a passkey asks for (Touch ID, a phone, a PIN key), so a site that wants
 * one has no way in here; Chrome may be signed in to it already. The copy is made only after the
 * person's click, only for the sites the panel names, and goes nowhere but into the panel's own
 * session: nothing is written to Chrome's folder, kept, logged or sent. What is read of it is a copy
 * of the cookie database, in a private folder that is removed again, and `Local State`, which lists
 * the profiles. Chrome keeps the value of a cookie encrypted with a key that macOS holds in the
 * Keychain, in the item "Chrome Safe Storage"; reading it is the part macOS asks the person about.
 *
 * Nothing here ever puts a cookie's value, or the key, in a message, an error or a log.
 */

/** A cookie, as the session of the panel is told to set it. */
export interface ChromeCookie {
  readonly url: string;
  readonly name: string;
  readonly value: string;
  /** Absent for a cookie of one host only, which is what Chrome stores without a leading dot. */
  readonly domain?: string;
  readonly path: string;
  readonly secure: boolean;
  readonly httpOnly: boolean;
  /** Seconds since 1970; absent for a cookie that ends with the session. */
  readonly expirationDate?: number;
  readonly sameSite: 'unspecified' | 'no_restriction' | 'lax' | 'strict';
}

export type ChromeCookiesResult =
  | {
      readonly ok: true;
      /** The profile of Chrome the cookies came from, as Chrome names it. */
      readonly profile: string;
      readonly cookies: readonly ChromeCookie[];
      /** The named sites that have a cookie, and those that have none. */
      readonly found: readonly string[];
      readonly missing: readonly string[];
    }
  | { readonly ok: false; readonly problem: ChromeSignInProblem };

/** What reading Chrome's cookies needs; each part has an ordinary value, and a test gives its own. */
export interface ChromeSource {
  /** Chrome's own folder (`~/Library/Application Support/Google/Chrome`). */
  readonly dataDir: string;
  /** The "Chrome Safe Storage" password of the Keychain; `null` when macOS did not give it. */
  readonly password: () => Promise<string | null>;
  /** Seconds since 1970; a cookie that ended before it is not copied. */
  readonly now?: () => number;
  /** The folder the private copy of the database is made in; the system's temporary one by default. */
  readonly tempRoot?: string;
}

/**
 * Reads the cookies Chrome would send to these hosts. `proceed` is asked once the read is about to
 * begin, which may be later than the call (see `serialReader`); a read that is no longer wanted is
 * not made, and the Keychain is not asked.
 */
export type ChromeReader = (
  hosts: readonly string[],
  proceed?: () => boolean,
) => Promise<ChromeCookiesResult>;

/**
 * One read at a time, whoever asks: the link panel and the Browser page share a reader, and macOS
 * must not be asking two questions at once. A read that waits its turn is made only if it is still wanted.
 */
export function serialReader(read: ChromeReader): ChromeReader {
  let last: Promise<unknown> = Promise.resolve();
  return (hosts, proceed) => {
    const turn = (): Promise<ChromeCookiesResult> =>
      proceed?.() === false ? Promise.resolve({ ok: false, problem: 'failed' }) : read(hosts);
    const next = last.then(turn);
    last = next.catch(() => undefined);
    return next;
  };
}

export const KEYCHAIN_TOOL = '/usr/bin/security';
const KEYCHAIN_SERVICE = 'Chrome Safe Storage';
const KEYCHAIN_ACCOUNT = 'Chrome';
/** How long macOS may wait for the person to answer its question about the Keychain. */
const KEYCHAIN_WAIT_MS = 120_000;

/** Chrome counts time in microseconds from 1601; this is the distance to 1970 in seconds. */
const CHROME_EPOCH_SECONDS = 11_644_473_600;
const SAME_SITE: Readonly<Record<number, ChromeCookie['sameSite']>> = {
  0: 'no_restriction',
  1: 'lax',
  2: 'strict',
};

export const chromeDataDir = (home: string): string =>
  path.join(home, 'Library', 'Application Support', 'Google', 'Chrome');

/**
 * The `host_key` values of Chrome's cookie table that are sent to `host`: its own (a cookie of that
 * host only), and a leading dot with it or with a parent domain (a cookie for the domain and its
 * subdomains). A cookie of a sibling host, or of a host below this one, is not among them.
 */
export function cookieHostKeys(host: string): string[] {
  const name = host.toLowerCase().replace(/\.$/, '');
  if (name === '') {
    return [];
  }
  // An address has no parent domain.
  if (name.includes(':') || /^\d+(\.\d+){3}$/.test(name)) {
    return [name];
  }
  const labels = name.split('.');
  const keys = [name, `.${name}`];
  // Parents down to two labels: a cookie for `.com` does not exist.
  for (let from = 1; from <= labels.length - 2; from += 1) {
    keys.push(`.${labels.slice(from).join('.')}`);
  }
  return keys;
}

/** The key Chrome encrypts its cookies with on macOS, made from the Keychain's password. */
export function chromeKey(password: string): Buffer {
  return pbkdf2Sync(password, 'saltysalt', 1003, 16, 'sha1');
}

const VERSION_PREFIX = Buffer.from('v10');

/** From this version of the database the clear text of a value starts with the SHA-256 of its host key. */
const HASHED_VALUES_FROM = 24;

/**
 * The value of a cookie from what Chrome stored: the plain `value` of an old one, or `v10`, AES-128
 * in CBC mode with the key above, whose clear text starts (from database version 24) with the
 * SHA-256 of the host key. `null` when it is in a form that is not read here (`v11`, `v20`), does
 * not decrypt, or lacks the hash where the version has one: a wrong key passes the padding check
 * now and then, and then yields rubbish that the hash tells from a value.
 */
export function chromeCookieValue(
  hostKey: string,
  plain: string,
  encrypted: Uint8Array,
  key: Buffer,
  version: number,
): string | null {
  if (encrypted.length === 0) {
    return plain;
  }
  const data = Buffer.from(encrypted);
  if (!data.subarray(0, VERSION_PREFIX.length).equals(VERSION_PREFIX)) {
    return null;
  }
  try {
    const decipher = createDecipheriv('aes-128-cbc', key, Buffer.alloc(16, 0x20));
    const clear = Buffer.concat([
      decipher.update(data.subarray(VERSION_PREFIX.length)),
      decipher.final(),
    ]);
    if (version < HASHED_VALUES_FROM) {
      return clear.toString('utf8');
    }
    const digest = createHash('sha256').update(hostKey).digest();
    return clear.length >= digest.length && clear.subarray(0, digest.length).equals(digest)
      ? clear.subarray(digest.length).toString('utf8')
      : null;
  } catch {
    // Said by the caller as "unreadable"; the error has nothing the person could use.
    return null;
  }
}

/** One row of the cookie table that may be copied, still encrypted. */
interface Row {
  readonly hostKey: string;
  readonly name: string;
  readonly plain: string;
  readonly encrypted: Uint8Array;
  readonly path: string;
  readonly expires: number;
  readonly secure: boolean;
  readonly httpOnly: boolean;
  readonly sameSite: ChromeCookie['sameSite'];
}

const text = (value: unknown): string => (typeof value === 'string' ? value : '');
const count = (value: unknown): number =>
  typeof value === 'number' ? value : typeof value === 'bigint' ? Number(value) : 0;

/** The version of the cookie database, which says how its values are stored; 0 when it has none. */
function databaseVersion(db: DatabaseSync): number {
  const row: unknown = db.prepare("SELECT value FROM meta WHERE key = 'version'").get();
  return isRecord(row) ? Number(row.value) || 0 : 0;
}

/** The rows for these host keys that have not ended and are not partitioned to another top site. */
function readRows(
  database: string,
  hostKeys: readonly string[],
  now: number,
): { readonly version: number; readonly rows: Row[] } {
  const db = new DatabaseSync(database);
  try {
    const version = databaseVersion(db);
    const marks = hostKeys.map(() => '?').join(', ');
    // Chrome's times are microseconds from 1601, more than a JavaScript number holds exactly.
    const statement = db.prepare(`SELECT * FROM cookies WHERE host_key IN (${marks})`);
    statement.setReadBigInts(true);
    const rows = statement.all(...hostKeys) as unknown[];
    const found: Row[] = [];
    for (const row of rows) {
      if (!isRecord(row) || text(row.top_frame_site_key) !== '') {
        continue;
      }
      const expires = count(row.expires_utc);
      const ends = expires === 0 ? 0 : expires / 1_000_000 - CHROME_EPOCH_SECONDS;
      if (expires !== 0 && ends <= now) {
        continue;
      }
      found.push({
        hostKey: text(row.host_key),
        name: text(row.name),
        plain: text(row.value),
        encrypted:
          row.encrypted_value instanceof Uint8Array ? row.encrypted_value : new Uint8Array(),
        path: text(row.path) || '/',
        expires: ends,
        secure: count(row.is_secure) !== 0,
        httpOnly: count(row.is_httponly) !== 0,
        sameSite: SAME_SITE[count(row.samesite)] ?? 'unspecified',
      });
    }
    return { version, rows: found };
  } finally {
    db.close();
  }
}

/** A profile folder of Chrome with its name, in the order they are tried: the last used first. */
interface Profile {
  readonly folder: string;
  readonly name: string;
}

const safeFolder = /^[\w .-]+$/;

async function profilesOf(dataDir: string): Promise<Profile[]> {
  let names: Record<string, string> = {};
  let order: string[] = [];
  try {
    const state: unknown = JSON.parse(await readFile(path.join(dataDir, 'Local State'), 'utf8'));
    const profile = isRecord(state) && isRecord(state.profile) ? state.profile : {};
    const cache = isRecord(profile.info_cache) ? profile.info_cache : {};
    for (const [folder, info] of Object.entries(cache)) {
      names[folder] = isRecord(info) ? text(info.name) : '';
    }
    order = [text(profile.last_used), ...Object.keys(cache)];
  } catch {
    // Without the list, the default profile is the one.
    names = {};
    order = [];
  }
  const folders = [...new Set([...order, 'Default'])].filter(
    (folder) => safeFolder.test(folder) && folder !== '.' && folder !== '..',
  );
  return folders.map((folder) => ({ folder, name: names[folder] || folder }));
}

/** The cookie database of a profile, which is `Network/Cookies` in newer Chrome and `Cookies` in older. */
async function cookieFile(dataDir: string, folder: string): Promise<string | null> {
  let newest: { file: string; time: number } | null = null;
  for (const relative of [path.join('Network', 'Cookies'), 'Cookies']) {
    const file = path.join(dataDir, folder, relative);
    try {
      const info = await stat(file);
      if (info.isFile() && (newest === null || info.mtimeMs > newest.time)) {
        newest = { file, time: info.mtimeMs };
      }
    } catch {
      // Not there.
    }
  }
  return newest?.file ?? null;
}

/** Copies the database, and its journal if Chrome has one open, to `into`; returns the copy. */
async function copyDatabase(file: string, into: string): Promise<string> {
  const copy = path.join(into, 'Cookies');
  await copyFile(file, copy);
  for (const suffix of ['-wal', '-journal', '-shm']) {
    await copyFile(`${file}${suffix}`, `${copy}${suffix}`).catch(() => undefined);
  }
  return copy;
}

function cookieOf(row: Row, value: string): ChromeCookie {
  const host = row.hostKey.replace(/^\./, '');
  return {
    url: `${row.secure ? 'https' : 'http'}://${host}/`,
    name: row.name,
    value,
    // Chrome writes a leading dot for a cookie of the domain; the session reads it the same way.
    ...(row.hostKey.startsWith('.') ? { domain: row.hostKey } : {}),
    path: row.path,
    secure: row.secure,
    httpOnly: row.httpOnly,
    ...(row.expires === 0 ? {} : { expirationDate: row.expires }),
    sameSite: row.sameSite,
  };
}

/**
 * The cookies of Chrome that its profile would send to these hosts. The first profile (the last used
 * first) that has any is the one; a profile that has none is passed over, and the ones after it
 * are not read. The Keychain is asked only
 * once a cookie is there to decrypt, so a site Chrome knows nothing about costs the person no question.
 */
export async function readChromeCookies(
  hosts: readonly string[],
  source: ChromeSource,
): Promise<ChromeCookiesResult> {
  const hostKeys = [...new Set(hosts.flatMap(cookieHostKeys))];
  if (hostKeys.length === 0) {
    return { ok: false, problem: 'no-cookies' };
  }
  const profiles = await profilesOf(source.dataDir);
  const now = (source.now ?? (() => Date.now() / 1000))();
  const found: { readonly profile: Profile; readonly version: number; readonly rows: Row[] }[] = [];
  let unreadable = false;
  let seen = false;
  for (const profile of profiles) {
    const file = await cookieFile(source.dataDir, profile.folder);
    if (file === null) {
      continue;
    }
    seen = true;
    // A private folder for each copy, removed whatever happens to it.
    const into = await mkdtemp(path.join(source.tempRoot ?? os.tmpdir(), 'construct-chrome-'));
    try {
      const { version, rows } = readRows(await copyDatabase(file, into), hostKeys, now);
      if (rows.length > 0) {
        found.push({ profile, version, rows });
      }
    } catch {
      unreadable = true;
    } finally {
      await rm(into, { recursive: true, force: true });
    }
    if (found.length > 0) {
      // The first profile with a cookie for the sites is the one; the others are not even read.
      break;
    }
  }
  return decryptFirst(hosts, source, found, { seen, unreadable });
}

async function decryptFirst(
  hosts: readonly string[],
  source: ChromeSource,
  found: readonly {
    readonly profile: Profile;
    readonly version: number;
    readonly rows: readonly Row[];
  }[],
  seen: { readonly seen: boolean; readonly unreadable: boolean },
): Promise<ChromeCookiesResult> {
  if (found.length === 0) {
    if (!seen.seen) {
      return { ok: false, problem: 'no-chrome' };
    }
    return { ok: false, problem: seen.unreadable ? 'failed' : 'no-cookies' };
  }
  const password = await source.password();
  if (password === null) {
    return { ok: false, problem: 'keychain' };
  }
  const key = chromeKey(password);
  for (const { profile, version, rows } of found) {
    const cookies: ChromeCookie[] = [];
    const named = new Set<string>();
    for (const row of rows) {
      const value = chromeCookieValue(row.hostKey, row.plain, row.encrypted, key, version);
      if (value !== null) {
        cookies.push(cookieOf(row, value));
        named.add(row.hostKey);
      }
    }
    if (cookies.length > 0) {
      const covered = (host: string): boolean => cookieHostKeys(host).some((k) => named.has(k));
      return {
        ok: true,
        profile: profile.name,
        cookies,
        found: hosts.filter(covered),
        missing: hosts.filter((host) => !covered(host)),
      };
    }
  }
  return { ok: false, problem: 'unreadable' };
}

/**
 * The password of "Chrome Safe Storage". macOS asks the person whether the `security` tool may use
 * it; `null` when they said no, when there is no such item (no Chrome) or when it took too long.
 * Neither the answer nor an error of the tool is kept: only the password, in memory, for the caller.
 */
export function keychainPassword(tool: string = KEYCHAIN_TOOL): Promise<string | null> {
  return new Promise((resolve) => {
    execFile(
      tool,
      ['find-generic-password', '-w', '-s', KEYCHAIN_SERVICE, '-a', KEYCHAIN_ACCOUNT],
      { timeout: KEYCHAIN_WAIT_MS, windowsHide: true },
      (error, stdout) => {
        resolve(error === null && stdout.trim() !== '' ? stdout.replace(/\r?\n$/, '') : null);
      },
    );
  });
}

/**
 * The reader of this machine's Chrome, or `null` where there is none to offer: only macOS keeps
 * Chrome's key where `keychainPassword` finds it. A build that is not packaged may name another tool
 * for the Keychain, which is how a test runs without the real one.
 */
export function chromeReader(options: {
  readonly platform: NodeJS.Platform;
  readonly packaged: boolean;
  readonly env: Readonly<Record<string, string | undefined>>;
}): ChromeReader | null {
  if (options.platform !== 'darwin') {
    return null;
  }
  const tool = options.packaged ? undefined : options.env.CONSTRUCT_CHROME_KEYCHAIN_TOOL;
  return serialReader((hosts) =>
    readChromeCookies(hosts, {
      dataDir: chromeDataDir(os.homedir()),
      password: () => keychainPassword(tool || KEYCHAIN_TOOL),
    }),
  );
}
