import vm from 'node:vm';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { BrowserPasskeys } from '../src/browser-passkeys';
import {
  BRIDGE_BINDING,
  PasskeyBridge,
  bridgePage,
  bridgeScript,
  useBrowserPasskeys,
} from '../src/passkey-bridge';
import type { PasskeyAnswer } from '../src/passkey-request';

const b64 = (text: string) => Buffer.from(text).toString('base64url');
const receiver = '__receiver';

/* ------------------------------------------------------------------------------------------------ */
/* The script in a page                                                                               */
/* ------------------------------------------------------------------------------------------------ */

/**
 * A page's world: the classes of WebAuthn as a page has them, with a plain stand-in for each, and the script
 * run in it as the browser runs it before the page's own. `report` is what the script was given to call the
 * main process; its calls are kept for the test, which answers them as the main process does.
 */
function pageWorld(options: { top?: boolean; script?: boolean } = {}) {
  const reports: Record<string, unknown>[] = [];
  const sandbox: Record<string, unknown> = {
    btoa: globalThis.btoa,
    atob: globalThis.atob,
    DOMException: globalThis.DOMException,
    AbortController: globalThis.AbortController,
    TextDecoder: globalThis.TextDecoder,
    TextEncoder: globalThis.TextEncoder,
  };
  // The page's timers, kept instead of run: a test fires the one it means.
  const timers = new Map<number, { run: () => void; ms: number }>();
  let timerCounter = 0;
  sandbox.setTimeout = (run: () => void, ms: number) => {
    timers.set(++timerCounter, { run, ms });
    return timerCounter;
  };
  sandbox.clearTimeout = (id: number) => {
    timers.delete(id);
  };
  vm.createContext(sandbox);
  const run = <T = unknown>(code: string): T => vm.runInContext(code, sandbox) as T;
  run(`
    globalThis.window = globalThis;
    globalThis.top = ${options.top === false ? '{}' : 'globalThis'};
    globalThis.originalCalls = [];
    globalThis.CredentialsContainer = class CredentialsContainer {
      create(...args) { originalCalls.push(['create', args]); return Promise.resolve('original create'); }
      get(...args) { originalCalls.push(['get', args]); return Promise.resolve('original get'); }
    };
    globalThis.PublicKeyCredential = class PublicKeyCredential {
      static isUserVerifyingPlatformAuthenticatorAvailable() { return Promise.resolve('original availability'); }
      static isConditionalMediationAvailable() { return Promise.resolve('original conditional'); }
      static getClientCapabilities() { return Promise.resolve({ conditionalGet: true, passkeyPlatformAuthenticator: false }); }
    };
    globalThis.AuthenticatorAttestationResponse = class AuthenticatorAttestationResponse {};
    globalThis.AuthenticatorAssertionResponse = class AuthenticatorAssertionResponse {};
    globalThis.credentials = new CredentialsContainer();
  `);
  sandbox[BRIDGE_BINDING] = (text: string) => {
    reports.push(JSON.parse(text) as Record<string, unknown>);
  };
  if (options.script !== false) {
    run(bridgeScript(receiver));
  }
  const world = {
    sandbox,
    reports,
    /** The timers that the script has set and nothing has cleared, by the time they wait. */
    timers: () => [...timers.values()].map((timer) => timer.ms),
    /** Lets the timer that waits the longest, which is the one of a request, go off. */
    expire: () => {
      const [id, timer] = [...timers].sort((a, b) => b[1].ms - a[1].ms)[0] ?? [];
      if (id !== undefined && timer !== undefined) {
        timers.delete(id);
        timer.run();
      }
    },
    run,
    /** What the main process says back to the page. */
    answer: (message: Record<string, unknown>) => {
      (sandbox[receiver] as (text: string) => void)(JSON.stringify(message));
    },
    /** The id of the request that the page reported last. */
    lastId: () => String(reports[reports.length - 1]?.id),
    originals: () => run<unknown[][]>('originalCalls.map((call) => [call[0], call[1].length])'),
  };
  return world;
}

const createCode = `credentials.create({ publicKey: {
  challenge: new Uint8Array([1, 2, 3, 250]),
  rp: { name: 'Example', id: 'example.com' },
  user: { id: new Uint8Array([9, 9]).buffer, name: 'ada', displayName: 'Ada' },
  pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
  excludeCredentials: [{ type: 'public-key', id: new Uint8Array([4, 5]), transports: ['usb'] }],
  authenticatorSelection: { userVerification: 'required' },
  extensions: { credProps: true },
  timeout: 30000,
} })`;
const getCode = `credentials.get({ publicKey: { challenge: new Uint8Array([7, 8]), rpId: 'example.com' } })`;

const registration = {
  operation: 'create',
  id: b64('credential-id'),
  authenticatorAttachment: 'platform',
  clientDataJSON: b64('{"type":"webauthn.create"}'),
  attestationObject: b64('attestation'),
  authenticatorData: b64('authenticator-data'),
  publicKey: b64('spki'),
  publicKeyAlgorithm: -7,
  transports: ['hybrid', 'internal'],
  clientExtensionResults: { credProps: { rk: true } },
};
const assertion = {
  operation: 'get',
  id: b64('credential-id'),
  authenticatorAttachment: 'cross-platform',
  clientDataJSON: b64('{"type":"webauthn.get"}'),
  authenticatorData: b64('authenticator-data'),
  signature: b64('signature'),
  userHandle: b64('user-1'),
  clientExtensionResults: {},
};

const flush = () => new Promise((done) => setTimeout(done, 0));

describe('the script in a page', () => {
  it('takes the reporting function off the page', () => {
    const world = pageWorld();
    expect(world.run('typeof globalThis.' + BRIDGE_BINDING)).toBe('undefined');
  });

  it('reports a request to create a passkey with its binary parts as base64url', () => {
    const world = pageWorld();
    void world.run(createCode);
    expect(world.reports).toHaveLength(1);
    const [message] = world.reports;
    expect(message).toMatchObject({
      op: 'create',
      options: {
        challenge: Buffer.from([1, 2, 3, 250]).toString('base64url'),
        rp: { id: 'example.com' },
        user: { id: Buffer.from([9, 9]).toString('base64url'), name: 'ada', displayName: 'Ada' },
        pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
        excludeCredentials: [
          {
            type: 'public-key',
            id: Buffer.from([4, 5]).toString('base64url'),
            transports: ['usb'],
          },
        ],
        authenticatorSelection: { userVerification: 'required' },
        extensions: { credProps: true },
        timeout: 30000,
      },
    });
    expect(world.originals()).toEqual([]);
  });

  it('reports a request for an existing passkey, and says of an extension only that it was asked for', () => {
    const world = pageWorld();
    void world.run(
      `credentials.get({ publicKey: { challenge: new Uint8Array([7]), allowCredentials: [], extensions: { prf: { eval: { first: new Uint8Array(32) } } } } })`,
    );
    expect(world.reports[0]).toMatchObject({
      op: 'get',
      options: { challenge: b64('\u0007'), allowCredentials: [], extensions: { prf: true } },
    });
  });

  it('gives the page a public key credential for a new passkey', async () => {
    const world = pageWorld();
    const promise = world.run<Promise<unknown>>(`${createCode}.then((credential) => credential)`);
    world.answer({ id: world.lastId(), credential: registration });
    world.sandbox.promise = promise;
    const description = await world.run<Promise<Record<string, unknown>>>(`promise.then((c) => ({
      instanceOf: c instanceof PublicKeyCredential,
      responseInstanceOf: c.response instanceof AuthenticatorAttestationResponse,
      id: c.id,
      type: c.type,
      attachment: c.authenticatorAttachment,
      rawId: Array.from(new Uint8Array(c.rawId)),
      rawIdIsBuffer: c.rawId instanceof ArrayBuffer,
      clientData: new TextDecoder().decode(c.response.clientDataJSON),
      attestation: new TextDecoder().decode(c.response.attestationObject),
      authenticatorData: new TextDecoder().decode(c.response.getAuthenticatorData()),
      publicKey: new TextDecoder().decode(c.response.getPublicKey()),
      algorithm: c.response.getPublicKeyAlgorithm(),
      transports: c.response.getTransports(),
      extensions: c.getClientExtensionResults(),
      json: JSON.parse(JSON.stringify(c)),
      keys: Object.keys(c),
    }))`);
    expect(description).toEqual({
      instanceOf: true,
      responseInstanceOf: true,
      id: b64('credential-id'),
      type: 'public-key',
      attachment: 'platform',
      rawId: [...Buffer.from('credential-id')],
      rawIdIsBuffer: true,
      clientData: '{"type":"webauthn.create"}',
      attestation: 'attestation',
      authenticatorData: 'authenticator-data',
      publicKey: 'spki',
      algorithm: -7,
      transports: ['hybrid', 'internal'],
      extensions: { credProps: { rk: true } },
      json: {
        id: b64('credential-id'),
        rawId: b64('credential-id'),
        type: 'public-key',
        authenticatorAttachment: 'platform',
        response: {
          clientDataJSON: b64('{"type":"webauthn.create"}'),
          authenticatorData: b64('authenticator-data'),
          transports: ['hybrid', 'internal'],
          publicKey: b64('spki'),
          publicKeyAlgorithm: -7,
          attestationObject: b64('attestation'),
        },
        clientExtensionResults: { credProps: { rk: true } },
      },
      keys: [],
    });
  });

  it('gives the page a public key credential for a sign-in', async () => {
    const world = pageWorld();
    world.sandbox.promise = world.run(getCode);
    world.answer({ id: world.lastId(), credential: assertion });
    const description = await world.run<Promise<Record<string, unknown>>>(`promise.then((c) => ({
      instanceOf: c instanceof PublicKeyCredential,
      responseInstanceOf: c.response instanceof AuthenticatorAssertionResponse,
      attachment: c.authenticatorAttachment,
      authenticatorData: new TextDecoder().decode(c.response.authenticatorData),
      signature: new TextDecoder().decode(c.response.signature),
      userHandle: new TextDecoder().decode(c.response.userHandle),
      json: JSON.parse(JSON.stringify(c)),
    }))`);
    expect(description).toMatchObject({
      instanceOf: true,
      responseInstanceOf: true,
      attachment: 'cross-platform',
      authenticatorData: 'authenticator-data',
      signature: 'signature',
      userHandle: 'user-1',
      json: {
        type: 'public-key',
        response: {
          clientDataJSON: b64('{"type":"webauthn.get"}'),
          authenticatorData: b64('authenticator-data'),
          signature: b64('signature'),
          userHandle: b64('user-1'),
        },
        clientExtensionResults: {},
      },
    });
  });

  it('gives a null user handle where the credential has none', async () => {
    const world = pageWorld();
    world.sandbox.promise = world.run(getCode);
    world.answer({ id: world.lastId(), credential: { ...assertion, userHandle: null } });
    await expect(
      world.run(
        'promise.then((c) => [c.response.userHandle, "userHandle" in c.toJSON().response])',
      ),
    ).resolves.toEqual([null, false]);
  });

  it('gives the page the error the main process names', async () => {
    const world = pageWorld();
    world.sandbox.promise = world.run(getCode);
    world.answer({
      id: world.lastId(),
      error: { name: 'NotAllowedError', message: 'Not allowed here.' },
    });
    await expect(
      world.run(
        `promise.then(() => 'resolved', (error) => [error instanceof DOMException, error.name, error.message])`,
      ),
    ).resolves.toEqual([true, 'NotAllowedError', 'Not allowed here.']);
  });

  it("leaves the request to the page's own WebAuthn, as it was made, when the main process hands it back", async () => {
    const world = pageWorld();
    world.sandbox.promise = world.run(createCode);
    world.answer({ id: world.lastId(), fallback: true });
    await expect(world.run('promise')).resolves.toBe('original create');
    expect(world.originals()).toEqual([['create', 1]]);
    world.sandbox.promise = world.run(getCode);
    world.answer({ id: world.lastId(), fallback: true });
    await expect(world.run('promise')).resolves.toBe('original get');
  });

  it("calls the page's own WebAuthn at once, and reports nothing, for what is not a plain request for a public key", async () => {
    const world = pageWorld();
    const requests = [
      `credentials.get({ password: true })`,
      `credentials.get()`,
      `credentials.create({ password: { id: 'x', password: 'y' } })`,
      `credentials.get({ publicKey: { challenge: new Uint8Array(1) }, mediation: 'conditional' })`,
      `credentials.get({ publicKey: { challenge: new Uint8Array(1) }, mediation: 'immediate' })`,
      `credentials.get({ publicKey: { challenge: new Uint8Array(1) }, password: true })`,
      // Not valid: the page's own WebAuthn says why.
      `credentials.get({ publicKey: { challenge: 'text' } })`,
      `credentials.create({ publicKey: { challenge: new Uint8Array(1) } })`,
      `credentials.get({ publicKey: null })`,
    ];
    for (const code of requests) {
      await world.run(code);
    }
    expect(world.reports).toEqual([]);
    expect(world.originals()).toHaveLength(requests.length);
  });

  it("leaves a call on something that is not the credentials container to the page's own WebAuthn", async () => {
    const world = pageWorld();
    await world.run(
      `CredentialsContainer.prototype.get.call({}, { publicKey: { challenge: new Uint8Array(1) } })`,
    );
    expect(world.reports).toEqual([]);
    expect(world.originals()).toEqual([['get', 1]]);
  });

  it('rejects with the reason of a signal that is aborted already, and reports nothing', async () => {
    const world = pageWorld();
    const result = await world.run(`(() => {
      const controller = new AbortController();
      controller.abort(new DOMException('stopped', 'AbortError'));
      return credentials.get({ publicKey: { challenge: new Uint8Array(1) }, signal: controller.signal })
        .then(() => 'resolved', (error) => error.message);
    })()`);
    expect(result).toBe('stopped');
    expect(world.reports).toEqual([]);
  });

  it('tells the main process when the signal aborts, rejects with its reason, and ignores the late answer', async () => {
    const world = pageWorld();
    world.run(`globalThis.controller = new AbortController();
      globalThis.outcome = credentials.get({ publicKey: { challenge: new Uint8Array(1) }, signal: controller.signal })
        .then(() => 'resolved', (error) => error.name);`);
    const id = world.lastId();
    world.run(`controller.abort()`);
    expect(world.reports[1]).toEqual({ op: 'cancel', id });
    await expect(world.run('outcome')).resolves.toBe('AbortError');
    world.answer({ id, credential: assertion });
    await flush();
    expect(world.reports).toHaveLength(2);
  });

  it('does not listen to a signal any more once the request is answered', async () => {
    const world = pageWorld();
    world.run(`globalThis.controller = new AbortController();
      globalThis.outcome = credentials.get({ publicKey: { challenge: new Uint8Array(1) }, signal: controller.signal });`);
    world.answer({ id: world.lastId(), credential: assertion });
    await world.run('outcome');
    world.run('controller.abort()');
    expect(world.reports).toHaveLength(1);
  });

  it('ignores an answer that is not for a request of the page, or not an answer', () => {
    const world = pageWorld();
    world.answer({ id: 'unknown', credential: assertion });
    (world.sandbox[receiver] as (text: string) => void)('not json');
    (world.sandbox[receiver] as (text: string) => void)('null');
    expect(world.reports).toEqual([]);
  });

  it("hands the request to the page's own WebAuthn when the reporting function fails", async () => {
    const world = pageWorld({ script: false });
    world.sandbox[BRIDGE_BINDING] = () => {
      throw new Error('gone');
    };
    world.run(bridgeScript(receiver));
    await expect(world.run(getCode)).resolves.toBe('original get');
  });

  describe('a request that the main process never answers', () => {
    it('is waited for as long as the request asked for, and a margin, and then it is "not allowed" and cancelled', async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run(
        `credentials.get({ publicKey: { challenge: new Uint8Array(1), timeout: 20000 } }).then(() => 'resolved', (e) => e.name)`,
      );
      expect(world.timers()).toEqual([35_000]);
      world.expire();
      await expect(world.run('promise')).resolves.toBe('NotAllowedError');
      expect(world.reports[1]).toEqual({ op: 'cancel', id: world.reports[0]?.id });
    });

    it('waits five minutes and the margin for a request that gave no time, and ten and the margin at most', () => {
      const world = pageWorld();
      void world.run(`credentials.get({ publicKey: { challenge: new Uint8Array(1) } })`);
      void world.run(
        `credentials.get({ publicKey: { challenge: new Uint8Array(1), timeout: 3600000 } })`,
      );
      void world.run(
        `credentials.get({ publicKey: { challenge: new Uint8Array(1), timeout: 5 } })`,
      );
      expect(world.timers().sort((a, b) => a - b)).toEqual([25_000, 315_000, 615_000]);
    });

    it('stops waiting for the answer to a question about the platform after five seconds, and goes on as if there was none', async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run(
        'PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()',
      );
      expect(world.timers()).toEqual([5_000]);
      world.expire();
      await expect(world.run('promise')).resolves.toBe('original availability');
    });

    it('clears its timer when the answer comes', async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run(getCode);
      expect(world.timers()).toHaveLength(1);
      world.answer({ id: world.lastId(), credential: assertion });
      await world.run('promise');
      expect(world.timers()).toEqual([]);
    });

    it("hands a message that is too big to be sent to the page's own WebAuthn", async () => {
      const world = pageWorld();
      await expect(
        world.run(
          `credentials.create({ publicKey: {
            challenge: new Uint8Array(1), rp: { name: 'x' },
            user: { id: new Uint8Array([1]), name: 'a', displayName: 'x'.repeat(1100000) },
            pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
          } })`,
        ),
      ).resolves.toBe('original create');
      expect(world.reports).toEqual([]);
      expect(world.timers()).toEqual([]);
    });
  });

  describe('the questions of a site about passkeys', () => {
    it('says a platform authenticator is there when the main process says the system serves passkeys', async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run(
        'PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()',
      );
      expect(world.reports[0]).toMatchObject({ op: 'status' });
      world.answer({ id: world.lastId(), available: true });
      await expect(world.run('promise')).resolves.toBe(true);
    });

    it("asks the page's own WebAuthn when it does not", async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run(
        'PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()',
      );
      world.answer({ id: world.lastId(), available: false });
      await expect(world.run('promise')).resolves.toBe('original availability');
    });

    it('leaves the question about conditional requests as it is: those requests are not served', async () => {
      const world = pageWorld();
      await expect(
        world.run('PublicKeyCredential.isConditionalMediationAvailable()'),
      ).resolves.toBe('original conditional');
      expect(world.reports).toEqual([]);
    });

    it('adds what the system serves to the capabilities of the client, and nothing otherwise', async () => {
      const world = pageWorld();
      world.sandbox.promise = world.run('PublicKeyCredential.getClientCapabilities()');
      world.answer({ id: world.lastId(), available: true });
      await expect(world.run('promise')).resolves.toEqual({
        conditionalGet: true,
        passkeyPlatformAuthenticator: true,
        userVerifyingPlatformAuthenticator: true,
        hybridTransport: true,
      });
      world.sandbox.promise = world.run('PublicKeyCredential.getClientCapabilities()');
      world.answer({ id: world.lastId(), available: false });
      await expect(world.run('promise')).resolves.toEqual({
        conditionalGet: true,
        passkeyPlatformAuthenticator: false,
      });
    });
  });

  it('is not put in a frame, nor in a page that has no WebAuthn, nor twice', async () => {
    const frame = pageWorld({ top: false });
    expect(frame.run('typeof globalThis.' + BRIDGE_BINDING)).toBe('undefined');
    await frame.run(getCode);
    expect(frame.reports).toEqual([]);
    expect(frame.originals()).toEqual([['get', 1]]);

    const twice = pageWorld();
    const wrapped = twice.run<string>('CredentialsContainer.prototype.get.toString()');
    twice.sandbox[BRIDGE_BINDING] = () => undefined;
    twice.run(bridgeScript(receiver));
    expect(twice.run<string>('CredentialsContainer.prototype.get.toString()')).toBe(wrapped);

    const bare = pageWorld({ script: false });
    bare.run('delete globalThis.PublicKeyCredential');
    bare.run(bridgeScript(receiver));
    expect(bare.run('typeof globalThis.' + BRIDGE_BINDING)).toBe('undefined');
    expect(bare.run('credentials.get.length')).toBe(0);
  });
});

/* ------------------------------------------------------------------------------------------------ */
/* The bridge of a page, in the main process                                                          */
/* ------------------------------------------------------------------------------------------------ */

class FakeSession {
  readonly commands: { method: string; params: Record<string, unknown> }[] = [];
  fail = false;
  sendCommand(method: string, params: Record<string, unknown> = {}) {
    this.commands.push({ method, params });
    return this.fail ? Promise.reject(new Error('detached')) : Promise.resolve({});
  }
  evaluated() {
    return this.commands.filter((command) => command.method === 'Runtime.evaluate');
  }
}

/** The passkeys of the system, as far as a bridge sees them. */
class FakeService {
  isAvailable = true;
  readonly served: {
    owner: unknown;
    operation: string;
    id: string;
    options: unknown;
    origin: string;
  }[] = [];
  readonly cancelled: string[] = [];
  readonly cancelledAll: unknown[] = [];
  next: Promise<PasskeyAnswer> = Promise.resolve({ kind: 'fallback', reason: 'test' });
  available() {
    return this.isAvailable;
  }
  serve(owner: unknown, operation: string, id: string, options: unknown, origin: string) {
    this.served.push({ owner, operation, id, options, origin });
    return this.next;
  }
  cancel(_owner: unknown, id: string) {
    this.cancelled.push(id);
  }
  cancelAll(owner: unknown) {
    this.cancelledAll.push(owner);
  }
}

const context = (id: number, origin: string, isDefault = true) => ({
  context: { id, origin, auxData: { isDefault } },
});
const call = (executionContextId: number, message: Record<string, unknown>) => ({
  name: BRIDGE_BINDING,
  executionContextId,
  payload: JSON.stringify(message),
});

describe('the bridge of a page', () => {
  let session: FakeSession;
  let service: FakeService;
  let address: string;
  let contents: { getURL: () => string };
  let bridge: PasskeyBridge;

  beforeEach(() => {
    session = new FakeSession();
    service = new FakeService();
    address = 'https://login.example.com/sign-in?x=1';
    contents = { getURL: () => address };
    bridge = new PasskeyBridge(contents, session);
    bridge.install(service as unknown as BrowserPasskeys);
    session.commands.length = 0;
    bridge.handleMessage(
      'Runtime.executionContextCreated',
      context(5, 'https://login.example.com'),
    );
  });

  const answers = () =>
    session.evaluated().map((command) => {
      const expression = String(command.params.expression);
      const match = /^globalThis\["(__[0-9a-f]+)"\]\?\.\((".*")\)$/s.exec(expression);
      return {
        contextId: command.params.contextId,
        receiver: match?.[1],
        message: JSON.parse(JSON.parse(match?.[2] ?? 'null') as string) as Record<string, unknown>,
      };
    });

  it('installs its binding and its script when it starts serving, once', () => {
    const fresh = new PasskeyBridge(contents, session);
    fresh.install(service as unknown as BrowserPasskeys);
    fresh.install(service as unknown as BrowserPasskeys);
    expect(session.commands.map((command) => command.method).sort()).toEqual([
      'Page.addScriptToEvaluateOnNewDocument',
      'Runtime.addBinding',
    ]);
    const script = session.commands.find(
      (command) => command.method === 'Page.addScriptToEvaluateOnNewDocument',
    );
    expect(script?.params).toMatchObject({ runImmediately: true });
    expect(String(script?.params.source)).toContain(`globalThis["${BRIDGE_BINDING}"]`);
    expect(
      session.commands.find((command) => command.method === 'Runtime.addBinding')?.params,
    ).toEqual({
      name: BRIDGE_BINDING,
    });
  });

  it('serves a request of the page with the origin that the browser says its document has', async () => {
    service.next = Promise.resolve({ kind: 'fallback', reason: 'x' });
    expect(
      bridge.handleMessage(
        'Runtime.bindingCalled',
        call(5, { op: 'get', id: 'r1', options: { challenge: 'AA' } }),
      ),
    ).toBe(true);
    await flush();
    expect(service.served).toEqual([
      {
        owner: contents,
        operation: 'get',
        id: 'r1',
        options: { challenge: 'AA' },
        origin: 'https://login.example.com',
      },
    ]);
    expect(answers()).toEqual([
      {
        contextId: 5,
        receiver: expect.stringMatching(/^__[0-9a-f]{18}$/),
        message: { id: 'r1', fallback: true },
      },
    ]);
  });

  it('never takes the origin from the page', async () => {
    bridge.handleMessage(
      'Runtime.bindingCalled',
      call(5, {
        op: 'create',
        id: 'r1',
        origin: 'https://evil.example',
        options: { origin: 'https://evil.example' },
      }),
    );
    await flush();
    expect(service.served[0]?.origin).toBe('https://login.example.com');
  });

  it('gives the page the credential, or the error, that the service answers', async () => {
    service.next = Promise.resolve({ kind: 'credential', credential: assertion as never });
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'get', id: 'r1', options: {} }));
    await flush();
    service.next = Promise.resolve({ kind: 'error', name: 'InvalidStateError', message: 'Known.' });
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'create', id: 'r2', options: {} }));
    await flush();
    expect(answers().map((answer) => answer.message)).toEqual([
      { id: 'r1', credential: assertion },
      { id: 'r2', error: { name: 'InvalidStateError', message: 'Known.' } },
    ]);
  });

  it('answers the question whether the system serves passkeys', async () => {
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'status', id: 's1' }));
    service.isAvailable = false;
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'status', id: 's2' }));
    await flush();
    expect(answers().map((answer) => answer.message)).toEqual([
      { id: 's1', available: true },
      { id: 's2', available: false },
    ]);
  });

  it('cancels what the page cancels', () => {
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'cancel', id: 'r1' }));
    expect(service.cancelled).toEqual(['r1']);
  });

  it('hands back a request from a document of another origin than the page: a frame', async () => {
    bridge.handleMessage('Runtime.executionContextCreated', context(6, 'https://ads.example'));
    bridge.handleMessage('Runtime.bindingCalled', call(6, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served).toEqual([]);
    expect(answers()).toEqual([
      expect.objectContaining({ contextId: 6, message: { id: 'r1', fallback: true } }),
    ]);
  });

  it('hands back a request from a document whose origin is opaque, whatever the address says', async () => {
    const sandboxed = {
      getURL: () => 'https://login.example.com/sign-in',
      mainFrame: { origin: 'null' },
    };
    const own = new PasskeyBridge(sandboxed, session);
    own.install(service as unknown as BrowserPasskeys);
    own.handleMessage('Runtime.executionContextCreated', context(8, 'https://login.example.com'));
    own.handleMessage('Runtime.bindingCalled', call(8, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served).toEqual([]);
    expect(answers().at(-1)).toMatchObject({ contextId: 8, message: { id: 'r1', fallback: true } });
  });

  it('serves a request when the frame of the view agrees with the address', async () => {
    const agreeing = {
      getURL: () => 'https://login.example.com/sign-in',
      mainFrame: { origin: 'https://login.example.com' },
    };
    const own = new PasskeyBridge(agreeing, session);
    own.install(service as unknown as BrowserPasskeys);
    own.handleMessage('Runtime.executionContextCreated', context(9, 'https://login.example.com'));
    own.handleMessage('Runtime.bindingCalled', call(9, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served.map((each) => each.origin)).toEqual(['https://login.example.com']);
  });

  it('does not mind a view that is destroyed while its request is read', async () => {
    const gone = {
      getURL: () => {
        throw new Error('Object has been destroyed');
      },
    };
    const own = new PasskeyBridge(gone, session);
    own.install(service as unknown as BrowserPasskeys);
    own.handleMessage('Runtime.executionContextCreated', context(10, 'https://login.example.com'));
    own.handleMessage('Runtime.bindingCalled', call(10, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served).toEqual([]);
  });

  it("ignores a call from a world that is not the page's, from an unknown one, and a message that is nothing", async () => {
    bridge.handleMessage(
      'Runtime.executionContextCreated',
      context(7, 'https://login.example.com', false),
    );
    const requests = [
      call(7, { op: 'get', id: 'r1', options: {} }),
      call(99, { op: 'get', id: 'r1', options: {} }),
      call(5, { op: 'get', id: 'bad id!', options: {} }),
      call(5, { op: 'steal', id: 'r1' }),
      { ...call(5, {}), payload: 'nonsense' },
      { ...call(5, {}), payload: 7 },
      { name: BRIDGE_BINDING, payload: '{"op":"get","id":"r1"}' },
    ];
    for (const request of requests) {
      expect(bridge.handleMessage('Runtime.bindingCalled', request)).toBe(true);
    }
    await flush();
    expect(service.served).toEqual([]);
    expect(answers()).toEqual([]);
  });

  it('does not take for its own what is not its binding', () => {
    expect(
      bridge.handleMessage('Runtime.bindingCalled', {
        name: 'constructPasskeyRequest',
        payload: 'asked',
      }),
    ).toBe(false);
    expect(bridge.handleMessage('Page.frameNavigated', {})).toBe(false);
    expect(bridge.handleMessage('Runtime.bindingCalled', null)).toBe(false);
  });

  it('cancels what a document waits for when the document goes, and says nothing to it', async () => {
    let answer: (value: PasskeyAnswer) => void = () => undefined;
    service.next = new Promise((resolve) => {
      answer = resolve;
    });
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'get', id: 'r1', options: {} }));
    await flush();
    bridge.handleMessage('Runtime.executionContextDestroyed', { executionContextId: 5 });
    expect(service.cancelled).toEqual(['r1']);
    answer({ kind: 'fallback', reason: 'late' });
    await flush();
    expect(answers()).toEqual([]);
  });

  it('forgets every document when the page clears its contexts', async () => {
    bridge.handleMessage('Runtime.executionContextsCleared', {});
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served).toEqual([]);
  });

  it('hands every request back once stopped, and closes the sheet of the one that waits', async () => {
    bridge.stop();
    expect(service.cancelledAll).toEqual([contents]);
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'create', id: 'r1', options: {} }));
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'status', id: 's1' }));
    await flush();
    expect(service.served).toEqual([]);
    expect(answers().map((answer) => answer.message)).toEqual([
      { id: 'r1', fallback: true },
      { id: 's1', available: false },
    ]);
  });

  it('does not mind a page that went away while the answer was on its way', async () => {
    session.fail = true;
    bridge.handleMessage('Runtime.bindingCalled', call(5, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(session.evaluated()).toHaveLength(1);
  });

  it('does not mind a page that cannot be bridged', async () => {
    session.fail = true;
    const fresh = new PasskeyBridge(contents, session);
    fresh.install(service as unknown as BrowserPasskeys);
    await flush();
    expect(session.commands.length).toBeGreaterThan(0);
  });
});

describe('the pages that are served', () => {
  let service: FakeService;
  const gones: (() => void)[] = [];
  beforeEach(() => {
    useBrowserPasskeys(null);
    service = new FakeService();
  });
  afterEach(() => {
    // The pages of the test go away, as they do in the app, so that the next test starts without them.
    for (const gone of gones.splice(0)) gone();
    useBrowserPasskeys(null);
  });

  const page = () => {
    const session = new FakeSession();
    const contents = { getURL: () => 'https://example.com/' };
    const bridge = bridgePage(contents, session, (callback) => gones.push(callback));
    return { session, bridge, contents, gone: gones[gones.length - 1] as () => void };
  };
  const installed = (session: FakeSession) =>
    session.commands.some((command) => command.method === 'Page.addScriptToEvaluateOnNewDocument');

  it('serves a page made when the passkeys of the system are on at once', () => {
    useBrowserPasskeys(service as unknown as BrowserPasskeys);
    expect(installed(page().session)).toBe(true);
  });

  it('leaves a page made when they are not on as it was', () => {
    expect(installed(page().session)).toBe(false);
  });

  it('serves a page that exists already once they come on, and stops serving it when they go off', async () => {
    const { session, bridge, contents } = page();
    expect(installed(session)).toBe(false);
    useBrowserPasskeys(service as unknown as BrowserPasskeys);
    expect(installed(session)).toBe(true);
    bridge.handleMessage('Runtime.executionContextCreated', context(1, 'https://example.com'));
    useBrowserPasskeys(null);
    expect(service.cancelledAll).toContain(contents);
    bridge.handleMessage('Runtime.bindingCalled', call(1, { op: 'get', id: 'r1', options: {} }));
    await flush();
    expect(service.served).toEqual([]);
  });

  it('forgets a page that is gone', () => {
    const { contents, gone } = page();
    useBrowserPasskeys(service as unknown as BrowserPasskeys);
    gone();
    expect(service.cancelledAll).toContain(contents);
    service.cancelledAll.length = 0;
    // A page that is gone is not told when the passkeys go off.
    useBrowserPasskeys(null);
    expect(service.cancelledAll).not.toContain(contents);
  });
});
