import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  BrowserPasskeys,
  loadPasskeysModule,
  passkeysModulePath,
  readStatus,
} from '../src/browser-passkeys';
import type { NativeStatus, PasskeyNative } from '../src/browser-passkeys';

const b64 = (text: string) => Buffer.from(text).toString('base64url');
const origin = 'https://login.example.com';
const handle = Buffer.alloc(8, 7);

const ready: NativeStatus = {
  platformApi: true,
  securityKeyApi: true,
  entitled: true,
  authorization: 'authorized',
};

/** The native module, as a test drives it: what it was asked, and the answers it gives when told to. */
class FakeNative implements PasskeyNative {
  state: NativeStatus | string = ready;
  readonly performs: {
    request: Record<string, unknown>;
    window: Buffer;
    answer: (text: string) => void;
  }[] = [];
  readonly cancels: string[] = [];
  throwOnPerform: Error | null = null;

  status(): string {
    return typeof this.state === 'string' ? this.state : JSON.stringify(this.state);
  }
  requestAuthorization(callback: (state: string) => void): void {
    callback('authorized');
  }
  perform(request: string, window: Buffer, answer: (text: string) => void): void {
    if (this.throwOnPerform) throw this.throwOnPerform;
    this.performs.push({ request: JSON.parse(request) as Record<string, unknown>, window, answer });
  }
  cancel(id: string): void {
    this.cancels.push(id);
  }
}

const createOptions = (extra: Record<string, unknown> = {}) => ({
  challenge: b64('0123456789abcdef'),
  rp: { name: 'Example' },
  user: { id: b64('user-1'), name: 'ada', displayName: 'Ada' },
  pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
  ...extra,
});
const getOptions = () => ({ challenge: b64('0123456789abcdef') });

const assertion = {
  ok: true,
  credential: {
    id: b64('credential-id'),
    attachment: 'platform',
    clientDataJSON: b64('{"type":"webauthn.get"}'),
    authenticatorData: b64('authenticator-data'),
    signature: b64('signature'),
    userHandle: null,
  },
};

describe('the status of the native module', () => {
  it('is read from the JSON it gives', () => {
    const native = new FakeNative();
    expect(readStatus(native)).toEqual(ready);
    native.state = { ...ready, authorization: 'notDetermined', entitled: false };
    expect(readStatus(native)).toEqual({
      ...ready,
      authorization: 'notDetermined',
      entitled: false,
    });
  });

  it('is nothing when the module says something else, or throws', () => {
    const native = new FakeNative();
    for (const state of [
      '',
      'nonsense',
      '[]',
      '{}',
      JSON.stringify({ ...ready, authorization: 'maybe' }),
      JSON.stringify({ ...ready, entitled: 'yes' }),
    ]) {
      native.state = state;
      expect(readStatus(native), state).toBeNull();
    }
    expect(
      readStatus({
        status: () => {
          throw new Error('gone');
        },
      }),
    ).toBeNull();
  });
});

describe('where the module is, and loading it', () => {
  it('is next to the resources of a packaged app, and in the build folder of the source otherwise', () => {
    expect(
      passkeysModulePath({
        packaged: true,
        resourcesPath: '/App/Contents/Resources',
        appPath: '/ignored',
      }),
    ).toBe('/App/Contents/Resources/passkeys.node');
    expect(
      passkeysModulePath({ packaged: false, resourcesPath: '/ignored', appPath: '/src/app' }),
    ).toBe('/src/app/native/build/passkeys.node');
  });

  it('gives the module the file exports', () => {
    const native = new FakeNative();
    const loaded = loadPasskeysModule('/x/passkeys.node', (module, file) => {
      expect(file).toBe('/x/passkeys.node');
      module.exports = {
        status: native.status.bind(native),
        requestAuthorization: native.requestAuthorization.bind(native),
        perform: native.perform.bind(native),
        cancel: native.cancel.bind(native),
      };
    });
    expect('native' in loaded).toBe(true);
  });

  it('says why when it cannot', () => {
    expect(
      loadPasskeysModule('/x/passkeys.node', () => {
        throw new Error('no such file');
      }),
    ).toEqual({ error: 'no such file' });
    expect(
      loadPasskeysModule('/x/other.node', (module) => (module.exports = { status: () => '' })),
    ).toEqual({
      error: '/x/other.node is not the passkeys module',
    });
    expect(loadPasskeysModule('/x/other.node', () => undefined)).toEqual({
      error: '/x/other.node is not the passkeys module',
    });
  });
});

describe('the passkeys of the system for a page', () => {
  let native: FakeNative;
  let window: Buffer | null;
  let inFront: boolean;
  let service: BrowserPasskeys;
  const page = {};

  beforeEach(() => {
    vi.useFakeTimers();
    native = new FakeNative();
    window = handle;
    inFront = true;
    service = new BrowserPasskeys(native, {
      windowHandle: () => window,
      mayAsk: (owner) => owner === page && inFront,
    });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  describe('whether it takes requests', () => {
    it.each([
      ['entitled, with the API, and allowed', ready, true],
      [
        'entitled, and not asked yet whether it may',
        { ...ready, authorization: 'notDetermined' },
        true,
      ],
      ['refused by the person', { ...ready, authorization: 'denied' }, false],
      [
        'without the entitlement',
        { ...ready, entitled: false, authorization: 'unavailable' },
        false,
      ],
      [
        'on a Mac without the API',
        { ...ready, platformApi: false, authorization: 'unavailable' },
        false,
      ],
    ] as [string, NativeStatus, boolean][])('%s: %s', (_what, state, wanted) => {
      native.state = state;
      expect(service.available()).toBe(wanted);
    });

    it('is false when the module says nothing sound', () => {
      native.state = 'broken';
      expect(service.available()).toBe(false);
    });
  });

  describe('a request that it hands back', () => {
    const handedBack = async (
      options: unknown = getOptions(),
      operation: 'create' | 'get' = 'get',
    ) => {
      const answer = await service.serve(page, operation, 'a1', options, origin);
      expect(native.performs).toEqual([]);
      return answer;
    };

    it('when it does not take requests', async () => {
      native.state = { ...ready, entitled: false, authorization: 'unavailable' };
      await expect(handedBack()).resolves.toMatchObject({ kind: 'fallback' });
    });

    it('when the page is not in front', async () => {
      inFront = false;
      await expect(handedBack()).resolves.toMatchObject({ kind: 'fallback' });
    });

    it('when there is no window to show the sheet over', async () => {
      window = null;
      await expect(handedBack()).resolves.toMatchObject({ kind: 'fallback' });
    });

    it('when the request is one it does not serve', async () => {
      await expect(handedBack({ ...getOptions(), extensions: { prf: {} } })).resolves.toMatchObject(
        {
          kind: 'fallback',
        },
      );
      await expect(handedBack({ ...getOptions(), rpId: 'example.org' })).resolves.toMatchObject({
        kind: 'fallback',
      });
      await expect(
        service.serve(page, 'get', 'a1', getOptions(), 'http://example.com'),
      ).resolves.toMatchObject({
        kind: 'fallback',
      });
      expect(native.performs).toEqual([]);
    });

    it('when the module refuses the request', async () => {
      native.throwOnPerform = new Error('bad window');
      const warnings: string[] = [];
      service = new BrowserPasskeys(native, {
        windowHandle: () => handle,
        warn: (m) => warnings.push(m),
      });
      await expect(service.serve(page, 'get', 'a1', getOptions(), origin)).resolves.toMatchObject({
        kind: 'fallback',
      });
      expect(warnings).toEqual(['The native passkeys refused a request: bad window']);
      // And the next request is not kept waiting behind the one that never started.
      native.throwOnPerform = null;
      const next = service.serve(page, 'get', 'a2', getOptions(), origin);
      expect(native.performs).toHaveLength(1);
      native.performs[0]?.answer(JSON.stringify(assertion));
      await expect(next).resolves.toMatchObject({ kind: 'credential' });
    });
  });

  describe('a request that it makes', () => {
    it('asks the module for the request the page made, with the origin it was given, over the window', async () => {
      const answer = service.serve(
        page,
        'create',
        'a1',
        createOptions({ rp: { id: 'example.com', name: 'x' } }),
        origin,
      );
      expect(native.performs).toHaveLength(1);
      const [performed] = native.performs;
      expect(performed?.window).toBe(handle);
      expect(performed?.request).toMatchObject({
        id: 'a1',
        operation: 'create',
        origin,
        rpId: 'example.com',
        crossOrigin: false,
      });
      performed?.answer(
        JSON.stringify({
          ok: false,
          reason: 'failed',
          code: 1001,
          domain: 'com.apple.AuthenticationServices.AuthorizationError',
        }),
      );
      await expect(answer).resolves.toMatchObject({ kind: 'error', name: 'NotAllowedError' });
    });

    it('gives the page the credential that the system made', async () => {
      const answer = service.serve(page, 'get', 'a1', getOptions(), origin);
      native.performs[0]?.answer(JSON.stringify(assertion));
      await expect(answer).resolves.toMatchObject({
        kind: 'credential',
        credential: { operation: 'get', id: b64('credential-id') },
      });
    });

    it('serves one request at a time: a second one is told one is pending, and the first goes on', async () => {
      const first = service.serve(page, 'get', 'a1', getOptions(), origin);
      await expect(service.serve(page, 'get', 'a2', getOptions(), origin)).resolves.toEqual({
        kind: 'error',
        name: 'NotAllowedError',
        message: 'A request is already pending.',
      });
      expect(native.performs).toHaveLength(1);
      native.performs[0]?.answer(JSON.stringify(assertion));
      await expect(first).resolves.toMatchObject({ kind: 'credential' });
      // The sheet is free again.
      const third = service.serve(page, 'get', 'a3', getOptions(), origin);
      expect(native.performs).toHaveLength(2);
      native.performs[1]?.answer(JSON.stringify(assertion));
      await expect(third).resolves.toMatchObject({ kind: 'credential' });
    });

    it('ignores an answer that comes twice, or after the request ended', async () => {
      const answer = service.serve(page, 'get', 'a1', getOptions(), origin);
      native.performs[0]?.answer(JSON.stringify(assertion));
      native.performs[0]?.answer(JSON.stringify({ ok: false, reason: 'cancelled' }));
      await expect(answer).resolves.toMatchObject({ kind: 'credential' });
    });
  });

  describe('a request that ends before the person answers', () => {
    it('closes the sheet and says "not allowed" when it times out, after the time the page asked for', async () => {
      const answer = service.serve(page, 'get', 'a1', { ...getOptions(), timeout: 20_000 }, origin);
      await vi.advanceTimersByTimeAsync(19_999);
      expect(native.cancels).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      expect(native.cancels).toEqual(['a1']);
      await expect(answer).resolves.toMatchObject({ kind: 'error', name: 'NotAllowedError' });
      // A late answer of the module changes nothing, and the sheet is free.
      native.performs[0]?.answer(JSON.stringify(assertion));
      const next = service.serve(page, 'get', 'a2', getOptions(), origin);
      expect(native.performs).toHaveLength(2);
      native.performs[1]?.answer(JSON.stringify(assertion));
      await expect(next).resolves.toMatchObject({ kind: 'credential' });
    });

    it('waits five minutes for a page that gave no time, and no longer than ten for one that asked for more', async () => {
      const unlimited = service.serve(page, 'get', 'a1', getOptions(), origin);
      await vi.advanceTimersByTimeAsync(299_999);
      expect(native.cancels).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      await expect(unlimited).resolves.toMatchObject({ name: 'NotAllowedError' });

      const long = service.serve(
        page,
        'get',
        'a2',
        { ...getOptions(), timeout: 3_600_000 },
        origin,
      );
      await vi.advanceTimersByTimeAsync(599_999);
      expect(native.cancels).toEqual(['a1']);
      await vi.advanceTimersByTimeAsync(1);
      await expect(long).resolves.toMatchObject({ name: 'NotAllowedError' });
      expect(native.cancels).toEqual(['a1', 'a2']);
    });

    it('closes the sheet when the page gives up, whatever the module answers after', async () => {
      const answer = service.serve(page, 'get', 'a1', getOptions(), origin);
      service.cancel(page, 'a1');
      expect(native.cancels).toEqual(['a1']);
      // The page's own abort signal rejects in the page; this reaches it only when the bridge stops or the document goes.
      await expect(answer).resolves.toMatchObject({ kind: 'error', name: 'NotAllowedError' });
      native.performs[0]?.answer(JSON.stringify(assertion));
    });

    it("does not close the sheet of a request that is not the page's, or has another id", async () => {
      const answer = service.serve(page, 'get', 'a1', getOptions(), origin);
      service.cancel({}, 'a1');
      service.cancel(page, 'other');
      service.cancelAll({});
      expect(native.cancels).toEqual([]);
      service.cancelAll(page);
      expect(native.cancels).toEqual(['a1']);
      await expect(answer).resolves.toMatchObject({ name: 'NotAllowedError' });
    });

    it('has nothing to close when nothing is asked', () => {
      service.cancel(page, 'a1');
      service.cancelAll(page);
      expect(native.cancels).toEqual([]);
    });
  });
});
