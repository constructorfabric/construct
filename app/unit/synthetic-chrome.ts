import { createCipheriv, createHash, pbkdf2Sync } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

/**
 * A made-up profile of Google Chrome for tests: a folder with the files the app reads, whose
 * cookies are encrypted the way Chrome on macOS does, with a password that belongs to no one. It
 * is written here on its own, not with the app's code, so that a test checks the one against the other.
 */

export const SYNTHETIC_PASSWORD = 'synthetic-safe-storage-password';

export interface SyntheticCookie {
  readonly host: string;
  readonly name: string;
  readonly value: string;
  readonly path?: string;
  /** Seconds since 1970; `0` is a cookie of the session, which Chrome does not normally store. */
  readonly expires?: number;
  readonly secure?: boolean;
  readonly httpOnly?: boolean;
  /** Chrome's own numbers: -1 unspecified, 0 none, 1 lax, 2 strict. */
  readonly sameSite?: number;
  /** The top-level site of a partitioned cookie. */
  readonly partition?: string;
  /** How the value is stored: `v10` as Chrome on macOS does, `v20` as Windows' app-bound one does, or `plain`. */
  readonly storage?: 'v10' | 'v20' | 'plain' | 'other-key';
}

export interface SyntheticProfile {
  readonly folder: string;
  readonly name: string;
  readonly cookies: readonly SyntheticCookie[];
  /** Where Chrome keeps the database: `Network/Cookies` (newer) or `Cookies`. */
  readonly network?: boolean;
}

const key = (password: string): Buffer => pbkdf2Sync(password, 'saltysalt', 1003, 16, 'sha1');

function encrypt(cookie: SyntheticCookie, version: number, password: string): Buffer {
  const storage = cookie.storage ?? 'v10';
  if (storage === 'plain') {
    return Buffer.alloc(0);
  }
  const hash = version >= 24 ? createHash('sha256').update(cookie.host).digest() : Buffer.alloc(0);
  const cipher = createCipheriv(
    'aes-128-cbc',
    key(storage === 'other-key' ? 'some other password' : password),
    Buffer.alloc(16, 0x20),
  );
  const body = Buffer.concat([
    cipher.update(Buffer.concat([hash, Buffer.from(cookie.value)])),
    cipher.final(),
  ]);
  return Buffer.concat([Buffer.from(storage === 'v20' ? 'v20' : 'v10'), body]);
}

/** Writes Chrome's folder with these profiles; the first of them is the last used unless told. */
export function writeChromeProfiles(
  dataDir: string,
  profiles: readonly SyntheticProfile[],
  options: {
    readonly lastUsed?: string;
    readonly version?: number;
    readonly password?: string;
  } = {},
): void {
  const { version = 24, password = SYNTHETIC_PASSWORD } = options;
  mkdirSync(dataDir, { recursive: true });
  writeFileSync(
    path.join(dataDir, 'Local State'),
    JSON.stringify({
      profile: {
        last_used: options.lastUsed ?? profiles[0]?.folder,
        info_cache: Object.fromEntries(profiles.map((p) => [p.folder, { name: p.name }])),
      },
    }),
  );
  for (const profile of profiles) {
    const folder = path.join(dataDir, profile.folder, ...(profile.network ? ['Network'] : []));
    mkdirSync(folder, { recursive: true });
    const db = new DatabaseSync(path.join(folder, 'Cookies'));
    db.exec(`
      CREATE TABLE meta (key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
      CREATE TABLE cookies (
        creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL, top_frame_site_key TEXT NOT NULL,
        name TEXT NOT NULL, value TEXT NOT NULL, encrypted_value BLOB NOT NULL, path TEXT NOT NULL,
        expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL,
        last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL, is_persistent INTEGER NOT NULL,
        priority INTEGER NOT NULL, samesite INTEGER NOT NULL, source_scheme INTEGER NOT NULL,
        source_port INTEGER NOT NULL, last_update_utc INTEGER NOT NULL, source_type INTEGER NOT NULL,
        has_cross_site_ancestor INTEGER NOT NULL
      );
    `);
    db.prepare('INSERT INTO meta VALUES (?, ?)').run('version', String(version));
    const insert = db.prepare(
      `INSERT INTO cookies VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, 1, ?, 2, 443, 1, 0, 0)`,
    );
    for (const cookie of profile.cookies) {
      const expires = cookie.expires ?? 0;
      insert.run(
        cookie.host,
        cookie.partition ?? '',
        cookie.name,
        cookie.storage === 'plain' ? cookie.value : '',
        encrypt(cookie, version, password),
        cookie.path ?? '/',
        expires === 0 ? 0 : (expires + 11_644_473_600) * 1_000_000,
        cookie.secure === false ? 0 : 1,
        cookie.httpOnly === false ? 0 : 1,
        expires === 0 ? 0 : 1,
        expires === 0 ? 0 : 1,
        cookie.sameSite ?? -1,
      );
    }
    db.close();
  }
}
