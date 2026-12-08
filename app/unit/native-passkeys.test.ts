import { beforeEach, describe, expect, it, vi } from 'vitest';
import { StandInDebugger, StandInSession, standInEvent } from './electron-stand-in';
import {
  APPLICATION_IDENTIFIER_ENTITLEMENT,
  BROWSER_PASSKEY_ENTITLEMENT,
  KEYCHAIN_GROUPS_ENTITLEMENT,
  TEAM_IDENTIFIER_ENTITLEMENT,
} from '../src/passkey-entitlements';

type Listener = (...args: never[]) => unknown;

/** The parts of Electron that the passkeys of macOS use: the app, which they configure, and the message box. */
const electron = vi.hoisted(() => {
  const state = {
    ready: true,
    /** What `app.configureWebAuthn` was called with. */
    configured: [] as unknown[],
    /** An error that `app.configureWebAuthn` throws, as Electron's does for a call it refuses. */
    configureFails: null as Error | null,
    listeners: new Map<string, Listener[]>(),
    /** The button that the next question gets, and the questions asked so far. */
    button: 0,
    asked: [] as { readonly window: unknown; readonly options: Record<string, unknown> }[],
  };
  return {
    state,
    mock: {
      app: {
        isReady: () => state.ready,
        configureWebAuthn: (options: unknown) => {
          if (state.configureFails) throw state.configureFails;
          state.configured.push(options);
        },
        on: (name: string, listener: Listener) => {
          state.listeners.set(name, [...(state.listeners.get(name) ?? []), listener]);
        },
        off: (name: string, listener: Listener) => {
          state.listeners.set(
            name,
            (state.listeners.get(name) ?? []).filter((kept) => kept !== listener),
          );
        },
      },
      dialog: {
        showMessageBox: (window: unknown, options: Record<string, unknown>) => {
          state.asked.push({ window, options });
          return Promise.resolve({ response: state.button, checkboxChecked: false });
        },
      },
    },
  };
});
vi.mock('electron', () => electron.mock);

const {
  PLATFORM_PASSKEYS,
  TOUCH_ID,
  chooseAuthenticator,
  planNativePasskeys,
  readEntitlements,
  startNativePasskeys,
  systemPasskeysActive,
} = await import('../src/native-passkeys');
const { PASSKEY_ASKED, PASSKEY_BINDING, PASSKEY_SETTLED, watchPasskeyRequests } =
  await import('../src/passkey');

const team = 'ABCDE12345';
const group = `${team}.cf.construct.browser.webauthn`;
const signed = {
  [APPLICATION_IDENTIFIER_ENTITLEMENT]: `${team}.cf.construct.browser`,
  [TEAM_IDENTIFIER_ENTITLEMENT]: team,
  [KEYCHAIN_GROUPS_ENTITLEMENT]: [group],
  'com.apple.security.cs.allow-jit': true,
};
const withBrowser = { ...signed, [BROWSER_PASSKEY_ENTITLEMENT]: true };

describe('what the app can do with passkeys, from where it runs and its signature', () => {
  const input = (
    platform: NodeJS.Platform,
    systemVersion: string,
    entitlements: Record<string, unknown> | null,
  ) => ({
    platform,
    systemVersion,
    entitlements,
  });
  // [what the app runs on and carries, what it can do]
  const cases: [string, ReturnType<typeof input>, ReturnType<typeof planNativePasskeys>][] = [
    ['Windows', input('win32', '10.0.0', signed), { on: false, reason: 'not-macos' }],
    ['Linux', input('linux', '6.8.0', signed), { on: false, reason: 'not-macos' }],
    ['macOS 12', input('darwin', '12.7.6', signed), { on: false, reason: 'old-macos' }],
    [
      'macOS 13',
      input('darwin', '13.0.0', signed),
      { on: true, keychainAccessGroup: group, platformPasskeys: false },
    ],
    [
      'macOS 27',
      input('darwin', '27.2.1', signed),
      { on: true, keychainAccessGroup: group, platformPasskeys: false },
    ],
    [
      'a signature that cannot be read',
      input('darwin', '14.5.0', null),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'an ad hoc signature, which has no entitlements',
      input('darwin', '14.5.0', {}),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'a signature with the entitlements of the agent only',
      input('darwin', '14.5.0', { 'com.apple.security.automation.apple-events': true }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'no keychain group',
      input('darwin', '14.5.0', { ...signed, [KEYCHAIN_GROUPS_ENTITLEMENT]: undefined }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'an empty list of keychain groups',
      input('darwin', '14.5.0', { ...signed, [KEYCHAIN_GROUPS_ENTITLEMENT]: [] }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'a keychain group of another team',
      input('darwin', '14.5.0', { ...signed, [KEYCHAIN_GROUPS_ENTITLEMENT]: ['ZZZZZ99999.keys'] }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'no application identifier',
      input('darwin', '14.5.0', { ...signed, [APPLICATION_IDENTIFIER_ENTITLEMENT]: undefined }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'no entitlement of the team besides the application identifier, as Chrome signs',
      input('darwin', '14.5.0', { ...signed, [TEAM_IDENTIFIER_ENTITLEMENT]: undefined }),
      { on: true, keychainAccessGroup: group, platformPasskeys: false },
    ],
    [
      'an application identifier of one team and a keychain group of another',
      input('darwin', '14.5.0', {
        ...signed,
        [APPLICATION_IDENTIFIER_ENTITLEMENT]: 'ZZZZZ99999.app',
      }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'an application identifier that names no app',
      input('darwin', '14.5.0', { ...signed, [APPLICATION_IDENTIFIER_ENTITLEMENT]: team }),
      { on: false, reason: 'not-team-signed' },
    ],
    [
      'the browser entitlement',
      input('darwin', '14.5.0', withBrowser),
      { on: true, keychainAccessGroup: group, platformPasskeys: true },
    ],
    [
      'the browser entitlement turned off in the signature',
      input('darwin', '14.5.0', { ...signed, [BROWSER_PASSKEY_ENTITLEMENT]: false }),
      { on: true, keychainAccessGroup: group, platformPasskeys: false },
    ],
  ];
  it.each(cases)('%s', (_what, given, wanted) => {
    expect(planNativePasskeys(given)).toEqual(wanted);
  });
});

describe('the entitlements of the signature', () => {
  const xml = '<plist>…</plist>';

  it('are read from codesign through plutil', async () => {
    const calls: { file: string; args: readonly string[]; input?: string }[] = [];
    const entitlements = await readEntitlements('/App/Contents/MacOS/app', (file, args, input) => {
      calls.push({ file, args, input });
      return Promise.resolve(file.endsWith('codesign') ? xml : JSON.stringify(signed));
    });
    expect(entitlements).toEqual(signed);
    expect(calls).toEqual([
      {
        file: '/usr/bin/codesign',
        args: ['-d', '--xml', '--entitlements', '-', '/App/Contents/MacOS/app'],
        input: undefined,
      },
      { file: '/usr/bin/plutil', args: ['-convert', 'json', '-o', '-', '-'], input: xml },
    ]);
  });

  it('are none for a signature that has none', async () => {
    const calls: string[] = [];
    await expect(
      readEntitlements('/App/app', (file) => {
        calls.push(file);
        return Promise.resolve('\n');
      }),
    ).resolves.toEqual({});
    expect(calls).toEqual(['/usr/bin/codesign']);
  });

  it('are an error where the program is not signed', async () => {
    await expect(
      readEntitlements('/App/app', () =>
        Promise.reject(new Error('code object is not signed at all')),
      ),
    ).rejects.toThrow('not signed at all');
  });

  it('are none when what plutil gave is not a set of them', async () => {
    await expect(
      readEntitlements('/App/app', (file) =>
        Promise.resolve(file.endsWith('codesign') ? xml : '["not", "a set"]'),
      ),
    ).resolves.toEqual({});
  });
});

const tick = () => new Promise((done) => setTimeout(done, 0));
const askedByMessageBox = electron.mock.dialog.showMessageBox;
const window = { isDestroyed: () => false } as never;
const both = { relyingPartyId: 'example.com', authenticators: [TOUCH_ID, PLATFORM_PASSKEYS] };

describe('chooseAuthenticator', () => {
  beforeEach(() => {
    electron.state.asked.length = 0;
    electron.state.button = 0;
  });

  it('asks which one, Touch ID first, and answers with the button that was pressed', async () => {
    await expect(chooseAuthenticator(window, both, false)).resolves.toBe(TOUCH_ID);
    electron.state.button = 1;
    await expect(chooseAuthenticator(window, both, false)).resolves.toBe(PLATFORM_PASSKEYS);
    expect(electron.state.asked[0]).toMatchObject({
      window,
      options: {
        type: 'question',
        message: 'Sign in to example.com with',
        buttons: ['Touch ID passkey', 'Saved passkey', 'Cancel'],
        defaultId: 0,
        cancelId: 2,
        noLink: true,
      },
    });
  });

  it('puts the passkeys of the system first where the app may serve any site with them', async () => {
    electron.state.button = 0;
    await expect(chooseAuthenticator(window, both, true)).resolves.toBe(PLATFORM_PASSKEYS);
    expect(electron.state.asked[0]?.options['buttons']).toEqual([
      'Saved passkey',
      'Touch ID passkey',
      'Cancel',
    ]);
  });

  it('answers with nothing for Cancel', async () => {
    electron.state.button = 2;
    await expect(chooseAuthenticator(window, both, false)).resolves.toBeUndefined();
  });

  it('asks nobody when the window is gone', async () => {
    const gone = { isDestroyed: () => true } as never;
    await expect(chooseAuthenticator(gone, both, false)).resolves.toBeUndefined();
    await expect(chooseAuthenticator(null, both, false)).resolves.toBeUndefined();
    expect(electron.state.asked).toEqual([]);
  });

  it('answers an event that offers one authenticator with it, without a question', async () => {
    const touchOnly = { ...both, authenticators: [TOUCH_ID] };
    await expect(chooseAuthenticator(null, touchOnly, false)).resolves.toBe(TOUCH_ID);
    const systemOnly = { ...both, authenticators: [PLATFORM_PASSKEYS] };
    await expect(chooseAuthenticator(null, systemOnly, false)).resolves.toBe(PLATFORM_PASSKEYS);
    expect(electron.state.asked).toEqual([]);
  });

  it('never chooses a name it does not know', async () => {
    const unknown = { ...both, authenticators: ['somethingNew'] };
    await expect(chooseAuthenticator(window, unknown, false)).resolves.toBeUndefined();
    const oneKnown = { ...both, authenticators: ['somethingNew', TOUCH_ID] };
    await expect(chooseAuthenticator(window, oneKnown, false)).resolves.toBe(TOUCH_ID);
    expect(electron.state.asked).toEqual([]);
  });
});

describe('startNativePasskeys', () => {
  const warnings: string[] = [];
  /** Starts the passkeys on a Mac whose signature says `entitlements`; the program is read through `exec`. */
  const start = (
    entitlements: object | Error,
    options: Partial<Parameters<typeof startNativePasskeys>[0]> = {},
  ) => {
    const exec = (file: string) =>
      entitlements instanceof Error
        ? Promise.reject(entitlements)
        : Promise.resolve(file.endsWith('codesign') ? '<plist/>' : JSON.stringify(entitlements));
    return startNativePasskeys({
      window: () => window,
      platform: 'darwin',
      systemVersion: '14.5.0',
      executable: '/App/Contents/MacOS/app',
      exec,
      warn: (message) => warnings.push(message),
      ...options,
    });
  };
  const sessionListeners = () => electron.state.listeners.get('session-created') ?? [];
  /** A page's session is made, as Electron does when the first page of a partition opens. */
  const sessionMade = () => {
    const session = new StandInSession('persist:links');
    for (const listener of sessionListeners()) {
      (listener as (session: unknown) => void)(session);
    }
    return session;
  };
  const asks = async (session: StandInSession, authenticators: string[]) => {
    const answers: unknown[] = [];
    session.fire(
      'select-webauthn-authenticator',
      standInEvent({ relyingPartyId: 'example.com', authenticators }),
      (answer: unknown) => answers.push(answer),
    );
    await tick();
    return answers;
  };

  beforeEach(async () => {
    electron.state.ready = true;
    electron.state.configured.length = 0;
    electron.state.configureFails = null;
    electron.state.listeners.clear();
    electron.state.asked.length = 0;
    electron.state.button = 0;
    electron.mock.dialog.showMessageBox = askedByMessageBox;
    warnings.length = 0;
    // A run that turns the state off, so that each test begins with the notice as it was.
    await start({}, { platform: 'linux' });
  });

  it('does nothing where it is not macOS', async () => {
    await expect(start(signed, { platform: 'win32' })).resolves.toEqual({
      on: false,
      reason: 'not-macos',
    });
    expect(electron.state.configured).toEqual([]);
    expect(sessionListeners()).toEqual([]);
    expect(warnings).toEqual([]);
  });

  it('does nothing before the app is ready', async () => {
    electron.state.ready = false;
    await expect(start(signed)).resolves.toEqual({ on: false, reason: 'not-ready' });
    expect(electron.state.configured).toEqual([]);
    expect(sessionListeners()).toEqual([]);
    expect(warnings).toEqual(['Passkeys of macOS are off (not-ready).']);
  });

  it('does nothing on a macOS that Electron has no Touch ID for', async () => {
    await expect(start(signed, { systemVersion: '12.7.6' })).resolves.toEqual({
      on: false,
      reason: 'old-macos',
    });
    expect(electron.state.configured).toEqual([]);
    expect(sessionListeners()).toEqual([]);
  });

  it('leaves an unsigned build as it was, and says why', async () => {
    const failure = new Error('code object is not signed at all');
    await expect(start(failure)).resolves.toEqual({ on: false, reason: 'not-team-signed' });
    expect(electron.state.configured).toEqual([]);
    expect(sessionListeners()).toEqual([]);
    expect(systemPasskeysActive()).toBe(false);
    expect(warnings).toEqual([
      'Passkeys of macOS are off (not-team-signed): code object is not signed at all.',
    ]);
  });

  it('leaves an ad hoc build, and a build signed without the profile, as it was', async () => {
    for (const entitlements of [{}, { 'com.apple.security.cs.allow-jit': true }]) {
      await expect(start(entitlements)).resolves.toEqual({ on: false, reason: 'not-team-signed' });
    }
    expect(electron.state.configured).toEqual([]);
    expect(sessionListeners()).toEqual([]);
  });

  it('asks Electron for Touch ID alone with the keychain group of the signature', async () => {
    await expect(start(signed)).resolves.toEqual({
      on: true,
      keychainAccessGroup: group,
      platformPasskeys: false,
      browserPasskeys: false,
    });
    expect(electron.state.configured).toEqual([
      { touchID: { keychainAccessGroup: group }, platformPasskeys: false },
    ]);
    expect(warnings).toEqual([]);
    // The notice that this window cannot stays: a request that Touch ID has no passkey for still waits.
    expect(systemPasskeysActive()).toBe(false);
  });

  it('asks Electron for the passkeys of the system as well, once the signature has the browser entitlement', async () => {
    // The module of the browser passkeys is not there (the electron stand-in has no app path), so Electron's
    // own call is used, as it was before the module.
    await expect(start(withBrowser)).resolves.toEqual({
      on: true,
      keychainAccessGroup: group,
      platformPasskeys: true,
      browserPasskeys: false,
    });
    expect(electron.state.configured).toEqual([
      { touchID: { keychainAccessGroup: group }, platformPasskeys: true },
    ]);
    expect(systemPasskeysActive()).toBe(true);
  });

  it('goes back to the notice of a build with no passkeys when it is started again on one', async () => {
    await start(withBrowser);
    expect(systemPasskeysActive()).toBe(true);
    await start({});
    expect(systemPasskeysActive()).toBe(false);
  });

  it('falls back to what the app did before when Electron refuses the call', async () => {
    electron.state.configureFails = new Error('Touch ID is not available');
    await expect(start(withBrowser)).resolves.toEqual({ on: false, reason: 'configure-failed' });
    expect(systemPasskeysActive()).toBe(false);
    expect(sessionListeners()).toEqual([]);
    expect(warnings).toContain(
      'Passkeys of macOS are off (configure-failed): Touch ID is not available.',
    );
  });

  it('has the sessions that are made ask which authenticator to use', async () => {
    await start(signed);
    const session = sessionMade();
    electron.state.button = 1;
    expect(await asks(session, [TOUCH_ID, PLATFORM_PASSKEYS])).toEqual([PLATFORM_PASSKEYS]);
    expect(electron.state.asked[0]?.options['buttons']).toEqual([
      'Touch ID passkey',
      'Saved passkey',
      'Cancel',
    ]);
  });

  it('offers the passkeys of the system first once the signature has the browser entitlement', async () => {
    await start(withBrowser);
    expect(await asks(sessionMade(), [TOUCH_ID, PLATFORM_PASSKEYS])).toEqual([PLATFORM_PASSKEYS]);
    expect(electron.state.asked[0]?.options['buttons']).toEqual([
      'Saved passkey',
      'Touch ID passkey',
      'Cancel',
    ]);
  });

  it('cancels the request when the person does, and when the question cannot be asked', async () => {
    await start(signed);
    const session = sessionMade();
    electron.state.button = 2;
    expect(await asks(session, [TOUCH_ID, PLATFORM_PASSKEYS])).toEqual([undefined]);
    electron.state.button = 0;
    electron.mock.dialog.showMessageBox = () => Promise.reject(new Error('no window'));
    expect(await asks(session, [TOUCH_ID, PLATFORM_PASSKEYS])).toEqual([undefined]);
  });

  it('answers an event that offers one authenticator with it, without a question', async () => {
    await start(signed);
    const session = sessionMade();
    expect(await asks(session, [TOUCH_ID])).toEqual([TOUCH_ID]);
    expect(electron.state.asked).toEqual([]);
  });
});

describe('the notice of the panel that this window cannot serve a passkey', () => {
  const watched = () => {
    const contents = { debugger: new StandInDebugger() };
    const waiting: boolean[] = [];
    watchPasskeyRequests(contents as never, (on) => waiting.push(on));
    return { debug: contents.debugger, waiting };
  };
  const asked = (debug: StandInDebugger) => {
    debug.callBinding(PASSKEY_BINDING, PASSKEY_ASKED);
    debug.callBinding(PASSKEY_BINDING, PASSKEY_SETTLED);
  };
  const run = (entitlements: object) =>
    startNativePasskeys({
      window: () => null,
      platform: 'darwin',
      systemVersion: '14.5.0',
      exec: (file) =>
        Promise.resolve(file.endsWith('codesign') ? '<plist/>' : JSON.stringify(entitlements)),
      warn: () => undefined,
    });

  beforeEach(async () => {
    electron.state.ready = true;
    electron.state.configureFails = null;
    electron.state.listeners.clear();
    await run({});
  });

  it('shows in a build with no passkeys, and in one with Touch ID alone', async () => {
    const plain = watched();
    asked(plain.debug);
    expect(plain.waiting).toEqual([true, false]);

    await run(signed);
    const touchId = watched();
    asked(touchId.debug);
    expect(touchId.waiting).toEqual([true, false]);
  });

  it('is silent where the sheet of macOS takes every request, and still ends a wait', async () => {
    await run(withBrowser);
    const { debug, waiting } = watched();
    asked(debug);
    expect(waiting).toEqual([false]);
  });
});
