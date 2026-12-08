import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron } from '@playwright/test';
import type { ElectronApplication } from '@playwright/test';
import { chromeDataDir } from '../src/chrome-session';
import { SYNTHETIC_PASSWORD, writeChromeProfiles } from '../unit/synthetic-chrome';
import type { SyntheticCookie } from '../unit/synthetic-chrome';
import type { Session } from './fixtures';
import type { Site } from './glasshouse-site';

/**
 * What the tests of the copy of Chrome's sign-in share. Chrome is a made-up profile in the test's
 * own home folder, with a password that belongs to no one, and the "Keychain" is a script that
 * prints it (an app that is not packaged takes another tool for it): nothing of the machine's own
 * Chrome or Keychain is read.
 */

export interface Keychain {
  readonly tool: string;
  /** Replaces what the tool does when it is asked, for a test that makes the person say no. */
  readonly answer: (script: string) => void;
  /** How many times the app asked the Keychain. */
  readonly asked: () => number;
}

export const SESSION_VALUE = 'synthetic-app-session-value';
export const SSO_VALUE = 'synthetic-sso-value';

/** The Keychain stand-in of a test: a script that prints the made-up password, and counts its calls. */
// Playwright wants an object pattern here, even when the fixture needs nothing.
/* eslint-disable no-empty-pattern */
export async function keychainFixture(
  {},
  use: (keychain: Keychain) => Promise<void>,
): Promise<void> {
  const dir = mkdtempSync(path.join(tmpdir(), 'cb-keychain-'));
  const tool = path.join(dir, 'security');
  const log = path.join(dir, 'asked.log');
  const answer = (script: string): void => {
    writeFileSync(tool, `#!/bin/sh\necho asked >> '${log}'\n${script}\n`);
    chmodSync(tool, 0o755);
  };
  answer(`printf '%s\\n' '${SYNTHETIC_PASSWORD}'`);
  try {
    await use({
      tool,
      answer,
      asked: () => (existsSync(log) ? readFileSync(log, 'utf8').split('\n').length - 1 : 0),
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

/* eslint-enable no-empty-pattern */

/** The app, with the site's certificate trusted and the Keychain stand-in in place of the real one. */
export function launchWithKeychain(
  session: Session,
  site: Site,
  keychain: Keychain,
): Promise<ElectronApplication> {
  return electron.launch({
    args: [...session.appArgs, site.trustFlag],
    env: {
      ...session.env,
      CONSTRUCT_GLASSHOUSE_URL: '',
      CONSTRUCT_CHROME_KEYCHAIN_TOOL: keychain.tool,
    },
  });
}

/** The site and its identity provider: two names under `localhost`, which the test certificate fits. */
export const hosts = (site: Site) => ({
  app: site.url.replace('127.0.0.1', 'localhost'),
  idp: site.url.replace('127.0.0.1', 'idp.localhost'),
});

/** A Chrome whose profile holds the person's sign-in for the site and its identity provider. */
export function signedInChrome(session: Session, extra: readonly SyntheticCookie[] = []): void {
  const expires = Math.floor(Date.now() / 1000) + 86_400;
  writeChromeProfiles(chromeDataDir(session.homeDir), [
    {
      folder: 'Default',
      name: 'Work',
      cookies: [
        { host: 'localhost', name: 'app-session', value: SESSION_VALUE, expires, sameSite: 1 },
        { host: 'idp.localhost', name: 'idp-sso', value: SSO_VALUE, expires, sameSite: 1 },
        // A site that is not named: its cookie must stay in Chrome.
        { host: 'news.test', name: 'unrelated', value: 'not-for-the-panel', expires },
        ...extra,
      ],
    },
  ]);
}

/**
 * Lets the page of the identity provider ask for a passkey: its tab is not the window that has the
 * focus, which WebAuthn wants.
 */
export async function focusPage(app: ElectronApplication, base: string): Promise<void> {
  await app.evaluate(async ({ webContents }, base) => {
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    await contents?.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true });
  }, base);
}
