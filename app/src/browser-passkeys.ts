import path from 'node:path';
import { isRecord } from './agent-json';
import { answerFromNative, planPasskeyRequest } from './passkey-request';
import type { PasskeyAnswer, PasskeyOperation, PlannedPasskeyRequest } from './passkey-request';

/**
 * Passkeys of the system for the pages of the app's own browser, by Apple's browser APIs of macOS (the
 * entitlement `com.apple.developer.web-browser.public-key-credential`, which Apple grants to a team on
 * request): iCloud Keychain, the apps of other providers, a phone by QR code and security keys, in the
 * system's own sheet, with the real origin of the page.
 *
 * This file is the part in the main process. A page never reaches it or the native module directly: the page
 * script (passkey-bridge.ts) reports a request to it, and the origin of the request is the one that the
 * browser says the page has, never one that the page names. It decides nothing about which authenticator
 * answers: a request that Apple's API cannot serve (or the app cannot yet: the entitlement is missing, the
 * window is not in front, the person said no to passkeys of the system) is handed back with `fallback`, and the
 * page's own WebAuthn handles it as it did before, with Touch ID and the keys on USB.
 * docs/passkeys-on-macos.md has the table of who answers what.
 */

/** The native module (native/passkeys/passkeys.mm), as Node loads it. */
export interface PasskeyNative {
  /** JSON: what this Mac and this build can do. */
  status(): string;
  requestAuthorization(callback: (state: string) => void): void;
  /** Makes one request; the callback is given the JSON answer, later, from the main thread. */
  perform(request: string, window: Buffer, callback: (answer: string) => void): void;
  cancel(id: string): void;
}

export type NativeAuthorization = 'authorized' | 'denied' | 'notDetermined' | 'unavailable';

export interface NativeStatus {
  /** The API of the platform passkeys exists on this Mac (macOS 13.5). */
  readonly platformApi: boolean;
  /** Security keys are served too (macOS 14.4). */
  readonly securityKeyApi: boolean;
  /** The signature of this process carries the browser entitlement, as the system reports it. */
  readonly entitled: boolean;
  readonly authorization: NativeAuthorization;
}

const AUTHORIZATIONS: readonly string[] = ['authorized', 'denied', 'notDetermined', 'unavailable'];

/** What the module says of this process; `null` when it says something that is not a status. */
export function readStatus(native: Pick<PasskeyNative, 'status'>): NativeStatus | null {
  try {
    const parsed: unknown = JSON.parse(native.status());
    if (
      !isRecord(parsed) ||
      typeof parsed.platformApi !== 'boolean' ||
      typeof parsed.securityKeyApi !== 'boolean' ||
      typeof parsed.entitled !== 'boolean' ||
      typeof parsed.authorization !== 'string' ||
      !AUTHORIZATIONS.includes(parsed.authorization)
    ) {
      return null;
    }
    return {
      platformApi: parsed.platformApi,
      securityKeyApi: parsed.securityKeyApi,
      entitled: parsed.entitled,
      authorization: parsed.authorization as NativeAuthorization,
    };
  } catch {
    return null;
  }
}

/** Where the module is: next to the app's resources once packaged, in the build folder of the source otherwise. */
export function passkeysModulePath(options: {
  readonly packaged: boolean;
  readonly resourcesPath: string;
  readonly appPath: string;
}): string {
  return options.packaged
    ? path.join(options.resourcesPath, 'passkeys.node')
    : path.join(options.appPath, 'native', 'build', 'passkeys.node');
}

/** Loads the module from a file of the disk; `null` with the reason when it cannot be loaded. */
export function loadPasskeysModule(
  file: string,
  dlopen: (module: { exports: unknown }, file: string) => void = (module, target) => {
    process.dlopen(module, target);
  },
): { readonly native: PasskeyNative } | { readonly error: string } {
  try {
    const module: { exports: unknown } = { exports: {} };
    dlopen(module, file);
    const exported = module.exports;
    if (
      !isRecord(exported) ||
      typeof exported.status !== 'function' ||
      typeof exported.requestAuthorization !== 'function' ||
      typeof exported.perform !== 'function' ||
      typeof exported.cancel !== 'function'
    ) {
      return { error: `${file} is not the passkeys module` };
    }
    return { native: exported as unknown as PasskeyNative };
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) };
  }
}

export interface BrowserPasskeysOptions {
  /** The window that the system's sheet is shown over, as `getNativeWindowHandle()` gives it; `null` when there is none to use. */
  readonly windowHandle: () => Buffer | null;
  /**
   * Whether a page may bring up the system's sheet now. By default, as Chromium has it for its own: only a
   * page that is in front, so that a page in the background cannot ask the person for a passkey.
   */
  readonly mayAsk?: (owner: unknown) => boolean;
  readonly warn?: (message: string) => void;
}

interface Pending {
  readonly owner: unknown;
  readonly id: string;
  readonly settle: (answer: PasskeyAnswer) => void;
}

const BUSY: PasskeyAnswer = {
  kind: 'error',
  name: 'NotAllowedError',
  message: 'A request is already pending.',
};
const TIMED_OUT: PasskeyAnswer = {
  kind: 'error',
  name: 'NotAllowedError',
  message: 'The operation either timed out or was not allowed.',
};
// What a page is told when its request is closed from outside: the page's own abort signal rejects with the
// signal's reason in the page script, so this reaches a page only when the bridge stops or its document goes.
const CLOSED: PasskeyAnswer = {
  kind: 'error',
  name: 'NotAllowedError',
  message: 'The operation either timed out or was not allowed.',
};

export class BrowserPasskeys {
  // The system shows one sheet at a time, so a second request does not wait behind the first one.
  private current: Pending | null = null;

  constructor(
    private readonly native: PasskeyNative,
    private readonly options: BrowserPasskeysOptions,
  ) {}

  /**
   * Whether the system's sheet takes requests of pages now: the API and the entitlement are there, and the
   * person has not refused passkeys of the system to this app. A refusal sends the request to Touch ID and
   * the keys on USB, as it went before.
   */
  available(): boolean {
    const status = readStatus(this.native);
    return (
      status !== null &&
      status.platformApi &&
      status.entitled &&
      (status.authorization === 'authorized' || status.authorization === 'notDetermined')
    );
  }

  /**
   * The answer to one request of a page: a credential, an error with the name a page expects, or `fallback`.
   * `origin` is the origin of the page as the browser knows it, and `options` the page's options as the
   * page script sent them. Never throws, never waits for longer than the request's timeout.
   */
  async serve(
    owner: unknown,
    operation: PasskeyOperation,
    id: string,
    options: unknown,
    origin: string,
  ): Promise<PasskeyAnswer> {
    if (!this.available()) {
      return { kind: 'fallback', reason: 'the system passkeys are not available to this build' };
    }
    const planned = planPasskeyRequest(operation, id, options, origin);
    if (planned.kind === 'fallback') {
      return planned;
    }
    const handle = this.options.windowHandle();
    if (handle === null || !(this.options.mayAsk?.(owner) ?? true)) {
      return { kind: 'fallback', reason: 'the page or the window is not in front' };
    }
    if (this.current !== null) {
      return BUSY;
    }
    return this.perform(owner, planned.plan, handle);
  }

  /** The page gave up (an abort signal, a new document, its window went away). The sheet closes. */
  cancel(owner: unknown, id: string): void {
    const pending = this.current;
    if (pending !== null && pending.owner === owner && pending.id === id) {
      this.native.cancel(id);
      pending.settle(CLOSED);
    }
  }

  /** Cancels what this owner asked for, whatever its id. */
  cancelAll(owner: unknown): void {
    const pending = this.current;
    if (pending !== null && pending.owner === owner) {
      this.cancel(owner, pending.id);
    }
  }

  private perform(
    owner: unknown,
    plan: PlannedPasskeyRequest,
    handle: Buffer,
  ): Promise<PasskeyAnswer> {
    const { request } = plan;
    return new Promise<PasskeyAnswer>((resolve) => {
      let timer: NodeJS.Timeout | null = null;
      const settle = (answer: PasskeyAnswer): void => {
        if (this.current !== pending) {
          return;
        }
        this.current = null;
        if (timer !== null) {
          clearTimeout(timer);
        }
        resolve(answer);
      };
      const pending: Pending = { owner, id: request.id, settle };
      this.current = pending;
      timer = setTimeout(() => {
        this.native.cancel(request.id);
        settle(TIMED_OUT);
      }, plan.timeoutMs);
      timer.unref();
      try {
        this.native.perform(JSON.stringify(request), handle, (text) => {
          settle(answerFromNative(text, plan));
        });
      } catch (error) {
        this.options.warn?.(
          `The native passkeys refused a request: ${error instanceof Error ? error.message : String(error)}`,
        );
        settle({ kind: 'fallback', reason: 'the native module refused the request' });
      }
    });
  }
}
