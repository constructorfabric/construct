import { execFile } from 'node:child_process';
import { app, dialog } from 'electron';
import type { BrowserWindow, Session } from 'electron';
import { isRecord } from './agent-json';
import {
  BrowserPasskeys,
  loadPasskeysModule,
  passkeysModulePath,
  readStatus,
} from './browser-passkeys';
import type { PasskeyNative } from './browser-passkeys';
import { useBrowserPasskeys } from './passkey-bridge';
import {
  APPLICATION_IDENTIFIER_ENTITLEMENT,
  BROWSER_PASSKEY_ENTITLEMENT,
  KEYCHAIN_GROUPS_ENTITLEMENT,
} from './passkey-entitlements';
import { t } from './translation';

/**
 * Native passkeys of macOS in the web page of the app: Touch ID passkeys of this Mac, and, with Apple's
 * browser entitlement, the passkeys of the system (iCloud Keychain, passkey apps, a phone, a security key).
 *
 * Electron serves neither until `app.configureWebAuthn` is called, and the call is of no use to a build that
 * is not the team's: Touch ID needs a keychain group in the signature, and the system's passkeys need the
 * application identifier, both backed by the provisioning profile inside the app. So the app reads its own
 * signature first. A build without them (an ad hoc one, a development run, an app signed without the
 * profile) calls nothing and stays as it was: the page gets the answer it got before, and the notice of the
 * panel says what the window cannot do (passkey.ts).
 *
 * The system's passkeys are switched on only when the signature carries the browser entitlement. Without it
 * the system serves only a site that the app's own associated domains name and that names the app back, and
 * the app names none: asking the system would only fail, so the person is not offered it.
 *
 * With the entitlement the app serves them itself, by Apple's browser APIs through its own native module
 * (browser-passkeys.ts, passkey-bridge.ts), and not through Electron's `platformPasskeys`: that one is built
 * on the calls of Apple's API for an app's own sites. It asks for a challenge and no origin, so macOS puts
 * `https://<relying party id>` into what the site's server verifies, instead of the page's own origin, and
 * it refuses a request from a frame. The native module gives the real origin. Touch ID stays configured
 * through Electron: the requests that the module hands back (a conditional one, a page that is not in front)
 * and the passkeys that Touch ID made in this app are served as they were. Electron's `platformPasskeys` is
 * left for a build whose module cannot be loaded, which is as it was before the module.
 * docs/passkeys-on-macos.md says how the build gets the entitlements and who answers what.
 */

/** The names of the authenticators in the event that asks to choose one. */
export const TOUCH_ID = 'touchID';
export const PLATFORM_PASSKEYS = 'platformPasskeys';

/** The first version of macOS that the passkeys of Electron run on. */
const MIN_MACOS_MAJOR = 13;

/** The entitlements of a signature, as the property list of the signature gives them. */
export type Entitlements = Readonly<Record<string, unknown>>;

export type NativePasskeysOff =
  /** Not macOS. */
  | 'not-macos'
  /** A macOS that Electron has no Touch ID for. */
  | 'old-macos'
  /** The app was called too early: Electron configures passkeys once the app is ready. */
  | 'not-ready'
  /** The signature has no keychain group of a team and application identifier: unsigned, ad hoc, or without the profile. */
  | 'not-team-signed'
  /** `app.configureWebAuthn` refused. */
  | 'configure-failed';

/** What the signature and the system allow, before anything is started: a pure function of both (`planNativePasskeys`). */
export type NativePasskeysPlan =
  | {
      readonly on: true;
      /** The keychain group the Touch ID passkeys are kept in: the one of the signature. */
      readonly keychainAccessGroup: string;
      /** Whether the system's passkeys can be served as well: the signature carries the browser entitlement. */
      readonly platformPasskeys: boolean;
    }
  | { readonly on: false; readonly reason: NativePasskeysOff };

/** What was started. */
export type NativePasskeys =
  | {
      readonly on: true;
      readonly keychainAccessGroup: string;
      /** Whether Electron serves the system's passkeys (`app.configureWebAuthn`), as it did before the native module. */
      readonly platformPasskeys: boolean;
      /** Whether the app serves them itself, by Apple's browser APIs, with the page's real origin. */
      readonly browserPasskeys: boolean;
    }
  | { readonly on: false; readonly reason: NativePasskeysOff };

/** What `startNativePasskeys` decides on: where the app runs, and what its signature carries. */
export interface NativePasskeysInput {
  readonly platform: NodeJS.Platform;
  /** `process.getSystemVersion()`: `14.5.0`. */
  readonly systemVersion: string;
  /** The entitlements of the app's signature; `null` when they could not be read. */
  readonly entitlements: Entitlements | null;
}

function text(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

/** What the app can do from where it runs and from its signature. A pure function of both. */
export function planNativePasskeys(input: NativePasskeysInput): NativePasskeysPlan {
  if (input.platform !== 'darwin') {
    return { on: false, reason: 'not-macos' };
  }
  if (!(Number.parseInt(input.systemVersion, 10) >= MIN_MACOS_MAJOR)) {
    return { on: false, reason: 'old-macos' };
  }
  const entitlements = input.entitlements ?? {};
  const groups = entitlements[KEYCHAIN_GROUPS_ENTITLEMENT];
  const keychainAccessGroup = Array.isArray(groups) ? text(groups[0]) : '';
  // `<team>.<bundle identifier>`: the team is what the profile backs the group with. A signature need not
  // carry the team's own entitlement besides it, so the team is read from the application identifier.
  const application = text(entitlements[APPLICATION_IDENTIFIER_ENTITLEMENT]);
  const team = application.split('.')[0] ?? '';
  if (team === '' || !application.includes('.') || !keychainAccessGroup.startsWith(`${team}.`)) {
    return { on: false, reason: 'not-team-signed' };
  }
  return {
    on: true,
    keychainAccessGroup,
    platformPasskeys: entitlements[BROWSER_PASSKEY_ENTITLEMENT] === true,
  };
}

/** Runs a program with `input` on its standard input and gives what it wrote to the standard output. */
export type Run = (file: string, args: readonly string[], input?: string) => Promise<string>;

const run: Run = (file, args, input) =>
  new Promise((resolve, reject) => {
    const child = execFile(
      file,
      [...args],
      { encoding: 'utf8', timeout: 10_000, maxBuffer: 1024 * 1024 },
      (error, stdout) => {
        if (error) {
          reject(error);
        } else {
          resolve(stdout);
        }
      },
    );
    child.stdin?.end(input);
  });

/**
 * The entitlements in the signature of a program, which macOS keeps in it. An empty set when the
 * signature has none; an error when the program is not signed at all, or `codesign` fails.
 */
export async function readEntitlements(executable: string, exec: Run = run): Promise<Entitlements> {
  const xml = await exec('/usr/bin/codesign', ['-d', '--xml', '--entitlements', '-', executable]);
  if (xml.trim() === '') {
    return {};
  }
  const parsed: unknown = JSON.parse(
    await exec('/usr/bin/plutil', ['-convert', 'json', '-o', '-', '-'], xml),
  );
  return isRecord(parsed) && !Array.isArray(parsed) ? parsed : {};
}

/** How an authenticator is shown to the person who chooses one. */
function authenticatorLabel(name: string): string {
  return name === TOUCH_ID ? t('LinkPanel.Passkey.TouchId') : t('LinkPanel.Passkey.Saved');
}

/**
 * Asks which kind of passkey the page signs in with; `undefined` when the person cancels or the window
 * is gone, which ends the request with a `NotAllowedError`. The page does not choose: it cannot take the
 * passkeys of the system when the person has not agreed to. The one that fits the build comes first:
 * Touch ID, or the system's passkeys when the app may serve any site with them. An event that offers one
 * authenticator is answered with it, since there is nothing to ask.
 */
export async function chooseAuthenticator(
  window: BrowserWindow | null,
  details: { readonly relyingPartyId: string; readonly authenticators: readonly string[] },
  systemFirst: boolean,
): Promise<string | undefined> {
  const order = systemFirst ? [PLATFORM_PASSKEYS, TOUCH_ID] : [TOUCH_ID, PLATFORM_PASSKEYS];
  const offered = order.filter((name) => details.authenticators.includes(name));
  if (offered.length <= 1) {
    return offered[0];
  }
  if (window === null || window.isDestroyed()) {
    return undefined;
  }
  const { response } = await dialog.showMessageBox(window, {
    type: 'question',
    message: t('LinkPanel.Passkey.Authenticator.Choose', { site: details.relyingPartyId }),
    detail: t('LinkPanel.Passkey.Authenticator.Detail'),
    buttons: [...offered.map(authenticatorLabel), t('LinkPanel.Passkey.Cancel')],
    // The last button is Cancel; the first one is the one Return picks.
    defaultId: 0,
    cancelId: offered.length,
    noLink: true,
  });
  return offered[response];
}

let systemSheet = false;

/**
 * Whether macOS asks the person itself for every passkey request, with its own sheet: the app serves the
 * system's passkeys. The panel's notice that this window cannot goes quiet then. With Touch ID alone it
 * stays: a request for a passkey that Touch ID has none of waits with nothing on the screen.
 */
export function systemPasskeysActive(): boolean {
  return systemSheet;
}

export interface NativePasskeysOptions {
  /** The window the chooser belongs to. */
  readonly window: () => BrowserWindow | null;
  readonly platform?: NodeJS.Platform;
  readonly systemVersion?: string;
  /** The program whose signature says what the app may do. */
  readonly executable?: string;
  readonly exec?: Run;
  readonly warn?: (message: string) => void;
  /**
   * The native module of the browser passkeys: the module itself, or the file to load it from. By default it is
   * the file next to the app's resources (a packaged app) or in the build folder of the source.
   */
  readonly browserModule?: PasskeyNative | string;
}

/**
 * The service for the system's passkeys with the page's real origin, when the build can run it: the module is
 * there and loads, and the system says the process has the entitlement and the API. `null` with a line in the
 * log otherwise, which leaves the app as it was.
 */
function startBrowserPasskeys(
  options: NativePasskeysOptions,
  warn: (message: string) => void,
): BrowserPasskeys | null {
  let native: PasskeyNative;
  if (typeof options.browserModule === 'object') {
    native = options.browserModule;
  } else {
    let file = options.browserModule;
    try {
      file ??= passkeysModulePath({
        packaged: app.isPackaged,
        resourcesPath: process.resourcesPath,
        appPath: app.getAppPath(),
      });
    } catch (error) {
      warn(`Passkeys of the system are not served by the app: ${String(error)}.`);
      return null;
    }
    const loaded = loadPasskeysModule(file);
    if ('error' in loaded) {
      warn(`Passkeys of the system are not served by the app: ${loaded.error}.`);
      return null;
    }
    native = loaded.native;
  }
  const status = readStatus(native);
  if (status === null || !status.platformApi || !status.entitled) {
    warn(
      `Passkeys of the system are not served by the app: ${
        status === null
          ? 'the module gave no status'
          : status.platformApi
            ? 'the process has no browser entitlement'
            : 'this macOS is older than 13.5'
      }.`,
    );
    return null;
  }
  const window = options.window;
  return new BrowserPasskeys(native, {
    // The sheet of the system comes over the window of the app, which holds every page of the browser.
    windowHandle: () => {
      const target = window();
      return target === null || target.isDestroyed() || !target.isVisible() || target.isMinimized()
        ? null
        : target.getNativeWindowHandle();
    },
    // As Chromium has it for its own: a page in the background cannot bring up a sheet.
    mayAsk: (owner) =>
      typeof owner === 'object' &&
      owner !== null &&
      'isFocused' in owner &&
      typeof owner.isFocused === 'function' &&
      owner.isFocused() === true,
    warn,
  });
}

/**
 * Sets up the passkeys of macOS once the app is ready, as far as the signature allows, and says what it
 * did. Nothing here throws: when the build is not the team's, or the call fails, the app goes on without
 * them, as it did before, and the reason is written to the log.
 *
 * Electron's call covers the whole app, so every web view gets Touch ID and the chooser below, not only the
 * link panel. Only the link panel answers the question of which account of a found passkey to use
 * (link-panel-view.ts), so in the others a sign-in that needs it is cancelled, as it was without this.
 */
export async function startNativePasskeys(options: NativePasskeysOptions): Promise<NativePasskeys> {
  const platform = options.platform ?? process.platform;
  const warn = options.warn ?? ((message: string) => console.warn(message));
  systemSheet = false;
  useBrowserPasskeys(null);
  if (platform !== 'darwin') {
    return { on: false, reason: 'not-macos' };
  }

  // The sessions of the pages answer the question of which authenticator to use. The listener is on
  // before the signature is read, so that no session made meanwhile misses it, and off again when the
  // build turns out not to serve passkeys.
  let systemFirst = false;
  const choose = (session: Session): void => {
    session.on('select-webauthn-authenticator', (event, callback) => {
      void chooseAuthenticator(options.window(), event, systemFirst)
        .catch(() => undefined)
        .then(callback);
    });
  };
  app.on('session-created', choose);
  const off = (reason: NativePasskeysOff, detail = ''): NativePasskeys => {
    app.off('session-created', choose);
    warn(`Passkeys of macOS are off (${reason})${detail === '' ? '' : `: ${detail}`}.`);
    return { on: false, reason };
  };
  const messageOf = (error: unknown): string =>
    error instanceof Error ? error.message : String(error);

  if (!app.isReady()) {
    return off('not-ready');
  }
  let entitlements: Entitlements | null = null;
  let unreadable = '';
  try {
    entitlements = await readEntitlements(options.executable ?? process.execPath, options.exec);
  } catch (error) {
    unreadable = messageOf(error);
  }
  const plan = planNativePasskeys({
    platform,
    systemVersion: options.systemVersion ?? process.getSystemVersion(),
    entitlements,
  });
  if (!plan.on) {
    return off(plan.reason, unreadable);
  }
  // With the browser entitlement the app serves the system's passkeys itself, with the page's own origin.
  // Electron's `platformPasskeys` then stays off: it would serve the same requests with an origin made of the
  // relying party id, and from the pages that the module hands back it would take what Touch ID answers.
  const browser = plan.platformPasskeys ? startBrowserPasskeys(options, warn) : null;
  const electronSystem = plan.platformPasskeys && browser === null;
  try {
    app.configureWebAuthn({
      touchID: { keychainAccessGroup: plan.keychainAccessGroup },
      platformPasskeys: electronSystem,
    });
  } catch (error) {
    if (browser === null) {
      return off('configure-failed', messageOf(error));
    }
    // Touch ID is not there (a Mac without a Secure Enclave): the system's sheet does not need it.
    warn(`Touch ID passkeys are off: ${messageOf(error)}.`);
    useBrowserPasskeys(browser);
    return {
      on: true,
      keychainAccessGroup: plan.keychainAccessGroup,
      platformPasskeys: false,
      browserPasskeys: true,
    };
  }
  systemFirst = electronSystem;
  systemSheet = electronSystem;
  useBrowserPasskeys(browser);
  return {
    on: true,
    keychainAccessGroup: plan.keychainAccessGroup,
    platformPasskeys: electronSystem,
    browserPasskeys: browser !== null,
  };
}
