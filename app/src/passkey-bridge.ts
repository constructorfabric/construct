import { randomBytes } from 'node:crypto';
import type { WebContents } from 'electron';
import { isRecord } from './agent-json';
import type { BrowserPasskeys } from './browser-passkeys';
import { isRequestId, parseMessage } from './passkey-request';
import type { PasskeyAnswer } from './passkey-request';

/**
 * The bridge between a web page and the passkeys of the system (browser-passkeys.ts), for the pages of the app's
 * own browser: the Browser page's tabs and the link panel.
 *
 * A script runs in every document of the page before its own scripts, in the page's own world. It replaces
 * `navigator.credentials.create` and `get` for a request for a public key credential, and the two questions
 * a site asks of `PublicKeyCredential` (whether a platform authenticator is there, what the client can do);
 * each of its calls is reported to the main process, which answers it. The page has no preload and no Node,
 * and the way back to the main process is the page's DevTools protocol, as the notice of passkey.ts does it:
 * the reporting function is taken off the page when the script has it. The protocol installs the binding in
 * every document of the page, though, and the script cannot run first in a document that the page makes
 * itself (a frame of its own, `about:blank` or `srcdoc`), so a page may well find a way to call it. That gives
 * it nothing beyond `navigator.credentials`: the origin of a request is the one that the browser holds for
 * the document it comes from, which must be the origin of the page that the view shows, so a frame of
 * another origin is never served; and the relying party and every other field are checked against it in the
 * main process (passkey-request.ts). The page cannot reach the native module, whatever it does.
 *
 * Whatever the script or the main process does not serve, goes to the page's own WebAuthn, unchanged: a
 * request that is not plainly one for a public key, a conditional one (the system has no sheet for it on a
 * Mac), a request from a frame that is not the top one, and every answer `fallback`. A request that the main
 * process never answers (the session went away) ends in the script, not later than a margin after the time it
 * asked for.
 */

/** The name under which the page's script reports to the main process; the script takes it off the page. */
export const BRIDGE_BINDING = 'constructPasskeyBridge';

/**
 * The script. `receiver` is the name under which the main process hands an answer to the page: made anew for
 * each page, and only a convenience of the script, since an answer that a page gave itself is one that it could
 * as well have made up. It has no template of its own: the two names are the only things put in.
 */
export function bridgeScript(receiver: string): string {
  return `(() => {
  const report = globalThis[${JSON.stringify(BRIDGE_BINDING)}];
  if (typeof report !== 'function') {
    return;
  }
  delete globalThis[${JSON.stringify(BRIDGE_BINDING)}];
  const receiverName = ${JSON.stringify(receiver)};
  const container = globalThis.CredentialsContainer;
  const Credential = globalThis.PublicKeyCredential;
  if (
    typeof container !== 'function' ||
    typeof Credential !== 'function' ||
    typeof AuthenticatorAttestationResponse !== 'function' ||
    typeof AuthenticatorAssertionResponse !== 'function' ||
    window !== window.top ||
    Object.prototype.hasOwnProperty.call(globalThis, receiverName)
  ) {
    return;
  }
  const { btoa, atob } = globalThis;
  const { apply } = Reflect;
  const { defineProperty, getOwnPropertyDescriptor } = Object;
  const stringify = JSON.stringify.bind(JSON);
  const parse = JSON.parse.bind(JSON);

  // What waits for the main process, by the id of the request.
  const pending = new Map();
  let counter = 0;
  const nextId = () => 'p' + (counter++).toString(36) + Math.random().toString(36).slice(2, 12);
  defineProperty(globalThis, receiverName, {
    value: (text) => {
      let message;
      try {
        message = parse(text);
      } catch {
        return;
      }
      const settle = message && pending.get(message.id);
      if (settle) {
        pending.delete(message.id);
        settle(message);
      }
    },
  });
  // The page's own timers, as they were when the script ran: a page that replaces them cannot keep a request waiting.
  const { setTimeout, clearTimeout } = globalThis;
  const MAX_MESSAGE = 1000000;
  const MARGIN_MS = 15000;
  const STATUS_MS = 5000;
  const limitOf = (timeout) =>
    typeof timeout === 'number' && isFinite(timeout)
      ? Math.min(${600_000}, Math.max(${10_000}, Math.round(timeout)))
      : ${300_000};
  const lost = (message) =>
    message.op === 'status'
      ? { id: message.id, available: false }
      : { id: message.id, error: { name: 'NotAllowedError', message: 'The operation either timed out or was not allowed.' } };
  // Asks the main process, and always settles: a message that is too big to send, one that cannot be sent, and
  // one that is never answered (the time of the request and a margin have passed) all end here.
  const ask = (message, limit) =>
    new Promise((resolve) => {
      let text;
      try {
        text = stringify(message);
      } catch {
        resolve({ id: message.id, fallback: true });
        return;
      }
      if (text.length > MAX_MESSAGE) {
        resolve({ id: message.id, fallback: true });
        return;
      }
      const timer = setTimeout(() => {
        pending.delete(message.id);
        if (message.op !== 'status') {
          try {
            report(stringify({ op: 'cancel', id: message.id }));
          } catch {
            // Nobody is left to tell.
          }
        }
        resolve(lost(message));
      }, limit);
      pending.set(message.id, (reply) => {
        clearTimeout(timer);
        resolve(reply);
      });
      try {
        report(text);
      } catch {
        clearTimeout(timer);
        pending.delete(message.id);
        resolve({ id: message.id, fallback: true });
      }
    });

  const isBuffer = (value) =>
    ArrayBuffer.isView(value) || Object.prototype.toString.call(value) === '[object ArrayBuffer]';
  const encode = (value) => {
    if (!isBuffer(value)) {
      throw new TypeError('not a buffer');
    }
    const bytes = ArrayBuffer.isView(value)
      ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
      : new Uint8Array(value);
    let binary = '';
    for (let index = 0; index < bytes.length; index += 1) {
      binary += String.fromCharCode(bytes[index]);
    }
    return btoa(binary).split('+').join('-').split('/').join('_').split('=').join('');
  };
  const decode = (text) => {
    const binary = atob(text.split('-').join('+').split('_').join('/'));
    const bytes = new Uint8Array(binary.length);
    for (let index = 0; index < binary.length; index += 1) {
      bytes[index] = binary.charCodeAt(index);
    }
    return bytes.buffer;
  };
  const list = (value, each) => (value === undefined ? undefined : Array.from(value, each));
  const descriptor = (entry) => ({
    type: entry.type,
    id: encode(entry.id),
    transports: entry.transports === undefined ? undefined : Array.from(entry.transports, String),
  });
  const extensionsOf = (extensions) => {
    if (extensions === undefined) {
      return undefined;
    }
    // Only what is asked for is told, and no value but the one that a supported extension has.
    const asked = {};
    for (const key of Object.keys(extensions)) {
      asked[key] = key === 'credProps' ? extensions[key] === true : true;
    }
    return asked;
  };
  const optional = (value, kind) => (typeof value === kind ? value : undefined);

  const convert = (kind, key) => {
    if (kind === 'create') {
      const selection = key.authenticatorSelection;
      return {
        challenge: encode(key.challenge),
        rp: { id: optional(key.rp && key.rp.id, 'string') },
        user: {
          id: encode(key.user.id),
          name: String(key.user.name),
          displayName: String(key.user.displayName),
        },
        pubKeyCredParams: list(key.pubKeyCredParams, (each) => ({ type: each.type, alg: each.alg })),
        timeout: optional(key.timeout, 'number'),
        excludeCredentials: list(key.excludeCredentials, descriptor),
        authenticatorSelection: selection && {
          authenticatorAttachment: selection.authenticatorAttachment,
          residentKey: selection.residentKey,
          requireResidentKey: selection.requireResidentKey,
          userVerification: selection.userVerification,
        },
        attestation: key.attestation,
        extensions: extensionsOf(key.extensions),
      };
    }
    return {
      challenge: encode(key.challenge),
      rpId: optional(key.rpId, 'string'),
      timeout: optional(key.timeout, 'number'),
      allowCredentials: list(key.allowCredentials, descriptor),
      userVerification: key.userVerification,
      extensions: extensionsOf(key.extensions),
    };
  };

  const fixed = (target, name, value) =>
    defineProperty(target, name, { value, configurable: true, enumerable: false, writable: false });

  // The credential that the page gets: what the page's own WebAuthn would give, made of what the system returned.
  const credentialFrom = (kind, data) => {
    const creating = kind === 'create';
    const response = Object.create(
      (creating ? AuthenticatorAttestationResponse : AuthenticatorAssertionResponse).prototype,
    );
    fixed(response, 'clientDataJSON', decode(data.clientDataJSON));
    const json = {
      clientDataJSON: data.clientDataJSON,
    };
    if (creating) {
      fixed(response, 'attestationObject', decode(data.attestationObject));
      fixed(response, 'getAuthenticatorData', () => decode(data.authenticatorData));
      fixed(response, 'getPublicKey', () => (data.publicKey === null ? null : decode(data.publicKey)));
      // An attestation that cannot be read does not get here (the main process answers "not allowed"); a key of
      // a kind that is not known has an algorithm and no key.
      fixed(response, 'getPublicKeyAlgorithm', () => data.publicKeyAlgorithm);
      fixed(response, 'getTransports', () => Array.from(data.transports));
      json.authenticatorData = data.authenticatorData;
      json.transports = Array.from(data.transports);
      if (data.publicKey !== null) {
        json.publicKey = data.publicKey;
      }
      json.publicKeyAlgorithm = data.publicKeyAlgorithm;
      json.attestationObject = data.attestationObject;
    } else {
      fixed(response, 'authenticatorData', decode(data.authenticatorData));
      fixed(response, 'signature', decode(data.signature));
      fixed(response, 'userHandle', data.userHandle === null ? null : decode(data.userHandle));
      json.authenticatorData = data.authenticatorData;
      json.signature = data.signature;
      if (data.userHandle !== null) {
        json.userHandle = data.userHandle;
      }
    }
    const credential = Object.create(Credential.prototype);
    fixed(credential, 'id', data.id);
    fixed(credential, 'rawId', decode(data.id));
    fixed(credential, 'type', 'public-key');
    fixed(credential, 'authenticatorAttachment', data.authenticatorAttachment);
    fixed(credential, 'response', response);
    fixed(credential, 'getClientExtensionResults', () => parse(stringify(data.clientExtensionResults)));
    fixed(credential, 'toJSON', () => ({
      id: data.id,
      rawId: data.id,
      type: 'public-key',
      authenticatorAttachment: data.authenticatorAttachment,
      response: parse(stringify(json)),
      clientExtensionResults: parse(stringify(data.clientExtensionResults)),
    }));
    return credential;
  };

  // Whether a request is one that the system's sheet can take: a plain request for a public key, with the
  // options the standard has and none of another kind of credential beside it.
  const serves = (options) =>
    options !== null &&
    typeof options === 'object' &&
    options.publicKey !== null &&
    typeof options.publicKey === 'object' &&
    (options.mediation === undefined || options.mediation === 'optional' || options.mediation === 'required') &&
    Object.keys(options).every((key) => key === 'publicKey' || key === 'signal' || key === 'mediation');

  const originals = {};
  const attempt = (kind, self, args) => {
    const original = originals[kind];
    const options = args[0];
    const signal = options.signal;
    if (signal && signal.aborted) {
      return Promise.reject(signal.reason);
    }
    let message;
    try {
      message = { op: kind, id: nextId(), options: convert(kind, options.publicKey) };
    } catch {
      // Not a request that the standard accepts: the page's own WebAuthn says why.
      return apply(original, self, args);
    }
    return new Promise((resolve, reject) => {
      let finished = false;
      const abort = () => {
        if (finished) {
          return;
        }
        finished = true;
        pending.delete(message.id);
        try {
          report(stringify({ op: 'cancel', id: message.id }));
        } catch {
          // The request is gone from the page whatever happens to the sheet.
        }
        reject(signal.reason);
      };
      if (signal) {
        signal.addEventListener('abort', abort, { once: true });
      }
      ask(message, limitOf(message.options.timeout) + MARGIN_MS).then((reply) => {
        if (finished) {
          return;
        }
        finished = true;
        if (signal) {
          signal.removeEventListener('abort', abort);
        }
        if (reply.fallback) {
          try {
            resolve(apply(original, self, args));
          } catch (error) {
            reject(error);
          }
        } else if (reply.error) {
          reject(new DOMException(reply.error.message, reply.error.name));
        } else {
          try {
            resolve(credentialFrom(kind, reply.credential));
          } catch {
            reject(new DOMException('The operation either timed out or was not allowed.', 'NotAllowedError'));
          }
        }
      });
    });
  };

  const replace = (target, name, make) => {
    const original = target[name];
    if (typeof original !== 'function') {
      return;
    }
    const wrapped = make(original);
    defineProperty(target, name, { ...getOwnPropertyDescriptor(target, name), value: wrapped });
  };
  for (const kind of ['create', 'get']) {
    replace(container.prototype, kind, (original) => {
      originals[kind] = original;
      return {
        [kind](...args) {
          if (!(this instanceof container) || !serves(args[0])) {
            return apply(original, this, args);
          }
          return attempt(kind, this, args);
        },
      }[kind];
    });
  }

  // What a site asks to decide whether to offer a passkey at all.
  replace(Credential, 'isUserVerifyingPlatformAuthenticatorAvailable', (original) => ({
    isUserVerifyingPlatformAuthenticatorAvailable(...args) {
      return ask({ op: 'status', id: nextId() }, STATUS_MS).then((reply) =>
        reply.available === true ? true : apply(original, this, args),
      );
    },
  }).isUserVerifyingPlatformAuthenticatorAvailable);
  replace(Credential, 'getClientCapabilities', (original) => ({
    getClientCapabilities(...args) {
      return Promise.all([ask({ op: 'status', id: nextId() }, STATUS_MS), apply(original, this, args)]).then(
        ([reply, capabilities]) =>
          reply.available === true
            ? {
                ...capabilities,
                passkeyPlatformAuthenticator: true,
                userVerifyingPlatformAuthenticator: true,
                hybridTransport: true,
              }
            : capabilities,
      );
    },
  }).getClientCapabilities);
})();`;
}

/** The parts of the page's DevTools session that the bridge uses. */
export interface BridgeSession {
  sendCommand(method: string, params?: object): Promise<unknown>;
}

/**
 * The page of a view. `mainFrame` is the frame object of Electron, whose `origin` is "null" for a document with
 * an opaque origin (a sandboxed one, say): the bridge takes the page's origin only when it agrees with the address.
 */
type BridgeContents = Pick<WebContents, 'getURL'> & {
  readonly mainFrame?: { readonly origin: string };
};

/** What a document's script world is, as the DevTools protocol reports it. */
interface ScriptWorld {
  readonly origin: string;
  /** The page's own world, where the page's scripts run, as opposed to a world of an extension. */
  readonly page: boolean;
}

function originOf(address: string): string {
  try {
    return new URL(address).origin;
  } catch {
    return '';
  }
}

/** What goes back to the page for what the main process decided. */
function replyFor(id: string, answer: PasskeyAnswer): Record<string, unknown> {
  switch (answer.kind) {
    case 'fallback':
      return { id, fallback: true };
    case 'error':
      return { id, error: { name: answer.name, message: answer.message } };
    case 'credential':
      return { id, credential: answer.credential };
  }
}

/**
 * The bridge of one page: it follows the documents of the page through its DevTools session, installs the
 * script when the system's passkeys are on, and answers what the script reports.
 */
export class PasskeyBridge {
  // The name under which this page's script has its answers handed to it.
  private readonly receiver = `__${randomBytes(9).toString('hex')}`;
  private service: BrowserPasskeys | null = null;
  private installed = false;
  private readonly worlds = new Map<number, ScriptWorld>();
  // What each document of the page waits for, to cancel it when the document goes.
  private readonly waiting = new Map<number, Set<string>>();

  constructor(
    private readonly contents: BridgeContents,
    private readonly session: BridgeSession,
    private readonly owner: unknown = contents,
  ) {}

  /** Starts serving the page with the passkeys of the system; the page's next documents and this one get the script. */
  install(service: BrowserPasskeys): void {
    this.service = service;
    if (this.installed) {
      return;
    }
    this.installed = true;
    // Sent after the commands of the notice, which wraps the page's own WebAuthn: this wraps it again, so a
    // request that falls back reaches the notice too.
    void Promise.all([
      this.session.sendCommand('Runtime.addBinding', { name: BRIDGE_BINDING }),
      this.session.sendCommand('Page.addScriptToEvaluateOnNewDocument', {
        source: bridgeScript(this.receiver),
        runImmediately: true,
      }),
    ]).catch(() => {
      // A page that cannot be bridged keeps its own WebAuthn.
    });
  }

  /** Stops serving: the page's script, where it is, asks and falls back from now on. */
  stop(): void {
    this.service?.cancelAll(this.owner);
    this.service = null;
  }

  /** The page is gone: the sheet of what it asked for closes. */
  close(): void {
    this.stop();
    this.worlds.clear();
    this.waiting.clear();
  }

  /**
   * One message of the page's DevTools session. Returns whether it was one for the bridge (a call of its
   * binding); the others are noted when they say where the page's documents are, and are not consumed.
   */
  handleMessage(method: string, params: unknown): boolean {
    if (!isRecord(params)) {
      return false;
    }
    if (method === 'Runtime.executionContextCreated') {
      const context = params.context;
      if (
        isRecord(context) &&
        typeof context.id === 'number' &&
        typeof context.origin === 'string'
      ) {
        const aux = isRecord(context.auxData) ? context.auxData : {};
        this.worlds.set(context.id, { origin: context.origin, page: aux.isDefault === true });
      }
    } else if (method === 'Runtime.executionContextDestroyed') {
      this.forget(params.executionContextId);
    } else if (method === 'Runtime.executionContextsCleared') {
      for (const id of [...this.worlds.keys()]) {
        this.forget(id);
      }
    } else if (method === 'Runtime.bindingCalled' && params.name === BRIDGE_BINDING) {
      void this.call(params).catch(() => {
        // The view went away while the request was being read: there is nobody to answer.
      });
      return true;
    }
    return false;
  }

  private forget(contextId: unknown): void {
    if (typeof contextId !== 'number') {
      return;
    }
    this.worlds.delete(contextId);
    for (const id of this.waiting.get(contextId) ?? []) {
      this.service?.cancel(this.owner, id);
    }
    this.waiting.delete(contextId);
  }

  private async call(params: Record<string, unknown>): Promise<void> {
    const service = this.service;
    const contextId = params.executionContextId;
    const world = typeof contextId === 'number' ? this.worlds.get(contextId) : undefined;
    const message = parseMessage(params.payload);
    if (typeof contextId !== 'number' || world === undefined || !world.page || message === null) {
      return;
    }
    const { op, id } = message;
    if (!isRequestId(id)) {
      return;
    }
    if (op === 'cancel') {
      service?.cancel(this.owner, id);
      return;
    }
    if (op === 'status') {
      this.reply(contextId, { id, available: service?.available() ?? false });
      return;
    }
    if (op !== 'create' && op !== 'get') {
      return;
    }
    // A bridge that was stopped after its script was in the page hands every request back.
    if (service === null) {
      this.reply(contextId, replyFor(id, { kind: 'fallback', reason: 'the bridge is stopped' }));
      return;
    }
    // Only the page that the view shows asks: a document of another origin in it (a frame) is not served.
    const origin = this.pageOrigin();
    const answer: PasskeyAnswer =
      origin !== '' && world.origin === origin
        ? await this.serve(service, contextId, op, id, message.options, origin)
        : { kind: 'fallback', reason: 'not the origin of the page' };
    if (this.worlds.has(contextId)) {
      this.reply(contextId, replyFor(id, answer));
    }
  }

  /** The origin of the page that the view shows; empty when it has none that can be relied on, or the view is gone. */
  private pageOrigin(): string {
    try {
      const shown = originOf(this.contents.getURL());
      const held = this.contents.mainFrame?.origin;
      return held !== undefined && held !== shown ? '' : shown;
    } catch {
      return '';
    }
  }

  private async serve(
    service: BrowserPasskeys,
    contextId: number,
    op: 'create' | 'get',
    id: string,
    options: unknown,
    origin: string,
  ): Promise<PasskeyAnswer> {
    const ids = this.waiting.get(contextId) ?? new Set<string>();
    ids.add(id);
    this.waiting.set(contextId, ids);
    try {
      return await service.serve(this.owner, op, id, options, origin);
    } finally {
      ids.delete(id);
    }
  }

  private reply(contextId: number, message: Record<string, unknown>): void {
    const expression = `globalThis[${JSON.stringify(this.receiver)}]?.(${JSON.stringify(JSON.stringify(message))})`;
    void this.session
      .sendCommand('Runtime.evaluate', { expression, contextId, silent: true })
      .catch(() => {
        // The document went away while the person decided: nothing is waiting for the answer.
      });
  }
}

/* ------------------------------------------------------------------------------------------------ */
/* The pages that are served                                                                          */
/* ------------------------------------------------------------------------------------------------ */

let active: BrowserPasskeys | null = null;
const bridges = new Set<PasskeyBridge>();

/**
 * Serves the pages of the app, those that exist and those made later, with the passkeys of the system; `null`
 * stops it. Called once when the app starts, after it found that its signature allows them.
 */
export function useBrowserPasskeys(service: BrowserPasskeys | null): void {
  active = service;
  for (const bridge of bridges) {
    if (service === null) {
      bridge.stop();
    } else {
      bridge.install(service);
    }
  }
}

/** Makes the bridge of a page: served at once when the passkeys of the system are on, later if they come on later. */
export function bridgePage(
  contents: BridgeContents,
  session: BridgeSession,
  onGone: (callback: () => void) => void,
): PasskeyBridge {
  const bridge = new PasskeyBridge(contents, session);
  bridges.add(bridge);
  onGone(() => {
    bridge.close();
    bridges.delete(bridge);
  });
  if (active !== null) {
    bridge.install(active);
  }
  return bridge;
}
