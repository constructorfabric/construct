import { generateKeyPairSync } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_TIMEOUT_MS,
  MAX_TIMEOUT_MS,
  MIN_TIMEOUT_MS,
  answerFromNative,
  isRequestId,
  parseAttestation,
  parseMessage,
  planPasskeyRequest,
  relyingPartyFor,
  timeoutOf,
} from '../src/passkey-request';
import type { PlannedPasskeyRequest } from '../src/passkey-request';

const b64 = (text: string | Buffer) => Buffer.from(text).toString('base64url');
const challenge = b64('0123456789abcdef');
const origin = 'https://login.example.com';

const create = (extra: Record<string, unknown> = {}) => ({
  challenge,
  rp: { name: 'Example' },
  user: { id: b64('user-1'), name: 'ada', displayName: 'Ada' },
  pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
  ...extra,
});
const get = (extra: Record<string, unknown> = {}) => ({ challenge, ...extra });

const plan = (
  operation: 'create' | 'get',
  options: unknown,
  where = origin,
): PlannedPasskeyRequest | string => {
  const planned = planPasskeyRequest(operation, 'req-1', options, where);
  return planned.kind === 'native' ? planned.plan : planned.reason;
};

describe('the relying party of a page', () => {
  const cases: [string, string, unknown, string | null][] = [
    [
      'the host of the page by default',
      'https://login.example.com',
      undefined,
      'login.example.com',
    ],
    ['an empty id as no id', 'https://login.example.com', '', 'login.example.com'],
    ['a domain above the host', 'https://login.example.com', 'example.com', 'example.com'],
    ['the host itself', 'https://example.com', 'example.com', 'example.com'],
    ['a domain that only looks like a suffix', 'https://login.example.com', 'ple.com', null],
    ['a domain below the host', 'https://example.com', 'login.example.com', null],
    ['another site', 'https://example.com', 'example.org', null],
    ['a public suffix', 'https://example.co.uk', 'co.uk', null],
    ['a private suffix of the list', 'https://alice.github.io', 'github.io', null],
    [
      'the domain of a site on a private suffix',
      'https://alice.github.io',
      'alice.github.io',
      'alice.github.io',
    ],
    ['a top level domain', 'https://example.com', 'com', null],
    ['an id with capitals', 'https://example.com', 'Example.com', null],
    ['an id with a port', 'https://example.com', 'example.com:443', null],
    ['an id that is not a string', 'https://example.com', 7, null],
    ['an address by its number', 'https://127.0.0.1', '127.0.0.1', null],
    ['localhost', 'http://localhost:8080', undefined, 'localhost'],
    ['localhost by name', 'http://localhost:8080', 'localhost', 'localhost'],
    ['a name below localhost', 'http://app.localhost:8080', 'localhost', 'localhost'],
  ];
  it.each(cases)('%s', (_what, page, requested, wanted) => {
    expect(relyingPartyFor(new URL(page), requested)).toBe(wanted);
  });
});

describe('a request to create a passkey', () => {
  it('is made of what the page asked, with the origin the browser holds', () => {
    expect(
      plan(
        'create',
        create({
          rp: { id: 'example.com', name: 'Example' },
          timeout: 30_000,
          excludeCredentials: [{ type: 'public-key', id: b64('known'), transports: ['usb'] }],
          authenticatorSelection: { userVerification: 'required', residentKey: 'required' },
          attestation: 'direct',
          extensions: { credProps: true },
        }),
      ),
    ).toEqual({
      request: {
        id: 'req-1',
        operation: 'create',
        origin,
        rpId: 'example.com',
        challenge,
        user: { id: b64('user-1'), name: 'ada', displayName: 'Ada' },
        algorithms: [-7],
        credentials: [{ id: b64('known'), transports: ['usb'] }],
        attachment: null,
        userVerification: 'required',
        residentKey: 'required',
        attestation: 'direct',
        hybrid: true,
        crossOrigin: false,
      },
      timeoutMs: 30_000,
      credProps: true,
    });
  });

  it('uses the standard defaults for what the page left out', () => {
    const planned = plan('create', create({ pubKeyCredParams: [] }));
    expect(planned).toMatchObject({
      request: {
        rpId: 'login.example.com',
        algorithms: [-7, -257],
        userVerification: 'preferred',
        residentKey: 'preferred',
        attestation: 'none',
        credentials: [],
      },
      timeoutMs: DEFAULT_TIMEOUT_MS,
      credProps: false,
    });
  });

  it('takes the old flag for a resident key as a requirement of one', () => {
    expect(
      plan('create', create({ authenticatorSelection: { requireResidentKey: true } })),
    ).toMatchObject({ request: { residentKey: 'required' } });
  });

  it('keeps only the algorithms of public keys', () => {
    expect(
      plan(
        'create',
        create({
          pubKeyCredParams: [
            { type: 'secret', alg: -1 },
            { type: 'public-key', alg: -257 },
            { type: 'public-key', alg: 1.5 },
          ],
        }),
      ),
    ).toMatchObject({ request: { algorithms: [-257] } });
  });

  it('does not offer a phone to a request for the passkey of this computer', () => {
    expect(
      plan('create', create({ authenticatorSelection: { authenticatorAttachment: 'platform' } })),
    ).toMatchObject({ request: { attachment: 'platform', hybrid: false } });
    expect(
      plan(
        'create',
        create({ authenticatorSelection: { authenticatorAttachment: 'cross-platform' } }),
      ),
    ).toMatchObject({ request: { attachment: 'cross-platform', hybrid: true } });
  });

  // Each of these is handed to the page's own WebAuthn, which says what it makes of them.
  const handedBack: [string, Record<string, unknown>][] = [
    ['no user', { user: undefined }],
    ['a user id that is empty', { user: { id: '', name: 'a', displayName: 'A' } }],
    ['a user id of 65 bytes', { user: { id: b64(Buffer.alloc(65)), name: 'a', displayName: 'A' } }],
    ['a user name that is not text', { user: { id: b64('u'), name: 7, displayName: 'A' } }],
    ['an empty user name', { user: { id: b64('u'), name: '', displayName: 'A' } }],
    ['no parameters', { pubKeyCredParams: undefined }],
    ['parameters that name no public key', { pubKeyCredParams: [{ type: 'secret', alg: -7 }] }],
    ['an empty challenge', { challenge: '' }],
    ['a challenge that is not base64url', { challenge: 'a b' }],
    ['an enterprise attestation', { attestation: 'enterprise' }],
    ['an attestation that is no kind', { attestation: 'nonsense' }],
    ['the PRF extension', { extensions: { prf: true } }],
    [
      'the large blob extension beside credProps',
      { extensions: { credProps: true, largeBlob: true } },
    ],
    ['extensions that are not a dictionary', { extensions: 'credProps' }],
    ['an id to exclude that is empty', { excludeCredentials: [{ type: 'public-key', id: '' }] }],
    [
      'an id to exclude of another type',
      { excludeCredentials: [{ type: 'secret', id: b64('x') }] },
    ],
    ['a list that is no list', { excludeCredentials: 'all' }],
    ['a relying party that the origin may not claim', { rp: { id: 'example.org', name: 'x' } }],
  ];
  it.each(handedBack)('hands back %s', (_what, extra) => {
    expect(typeof plan('create', create(extra))).toBe('string');
  });

  it('hands back a request that is not an object at all', () => {
    expect(typeof plan('create', 'nonsense')).toBe('string');
    expect(typeof plan('create', null)).toBe('string');
  });
});

describe('a request for an existing passkey', () => {
  it('is made of what the page asked', () => {
    expect(
      plan(
        'get',
        get({
          rpId: 'example.com',
          allowCredentials: [
            { type: 'public-key', id: b64('one'), transports: ['internal', 'hybrid'] },
            { type: 'public-key', id: b64('two') },
          ],
          userVerification: 'discouraged',
          timeout: 5_000,
        }),
      ),
    ).toEqual({
      request: {
        id: 'req-1',
        operation: 'get',
        origin,
        rpId: 'example.com',
        challenge,
        algorithms: [],
        credentials: [
          { id: b64('one'), transports: ['internal', 'hybrid'] },
          { id: b64('two'), transports: [] },
        ],
        attachment: null,
        userVerification: 'discouraged',
        residentKey: 'preferred',
        attestation: 'none',
        hybrid: true,
        crossOrigin: false,
      },
      timeoutMs: MIN_TIMEOUT_MS,
      credProps: false,
    });
  });

  it('is for any passkey of the site when the page names none', () => {
    expect(plan('get', get())).toMatchObject({ request: { credentials: [] } });
  });

  it('does not offer a phone when every credential names only ways that are not one', () => {
    const only = (...transports: string[]) =>
      get({ allowCredentials: [{ type: 'public-key', id: b64('a'), transports }] });
    expect(plan('get', only('usb', 'nfc'))).toMatchObject({ request: { hybrid: false } });
    expect(plan('get', only('usb', 'hybrid'))).toMatchObject({ request: { hybrid: true } });
    expect(plan('get', only())).toMatchObject({ request: { hybrid: true } });
  });

  it('hands back what the page may not ask', () => {
    expect(typeof plan('get', get({ rpId: 'example.org' }))).toBe('string');
    expect(typeof plan('get', get({ extensions: { appid: 'https://example.com' } }))).toBe(
      'string',
    );
    expect(
      typeof plan(
        'get',
        get({ allowCredentials: Array(257).fill({ type: 'public-key', id: b64('a') }) }),
      ),
    ).toBe('string');
    expect(
      typeof plan(
        'get',
        get({ allowCredentials: [{ type: 'public-key', id: b64(Buffer.alloc(1024)) }] }),
      ),
    ).toBe('string');
  });
});

describe('the origin of a request', () => {
  it('may be a secure one: HTTPS, or localhost', () => {
    expect(typeof plan('get', get(), 'https://example.com')).toBe('object');
    expect(plan('get', get(), 'http://localhost:3000')).toMatchObject({
      request: { origin: 'http://localhost:3000', rpId: 'localhost' },
    });
  });

  it('is handed back when it is not', () => {
    for (const where of [
      'http://example.com',
      'http://127.0.0.1',
      'file:///etc/passwd',
      'about:blank',
      'null',
      '',
      '://',
    ]) {
      expect(typeof plan('get', get(), where), where).toBe('string');
    }
  });

  it('is written as the browser writes an origin, whatever the address was', () => {
    expect(plan('get', get(), 'https://example.com:443/a/b?c#d')).toMatchObject({
      request: { origin: 'https://example.com' },
    });
  });
});

describe('the time a request waits', () => {
  it.each([
    [undefined, DEFAULT_TIMEOUT_MS],
    ['soon', DEFAULT_TIMEOUT_MS],
    [Number.NaN, DEFAULT_TIMEOUT_MS],
    [1, MIN_TIMEOUT_MS],
    [0, MIN_TIMEOUT_MS],
    [-5, MIN_TIMEOUT_MS],
    [45_000, 45_000],
    [45_000.4, 45_000],
    [10 * 60_000 + 1, MAX_TIMEOUT_MS],
    [Number.POSITIVE_INFINITY, DEFAULT_TIMEOUT_MS],
  ])('%s is %s', (asked, wanted) => {
    expect(timeoutOf(asked)).toBe(wanted);
  });
});

describe('a message of the page', () => {
  it('is a JSON object that is not too long', () => {
    expect(parseMessage('{"op":"get"}')).toEqual({ op: 'get' });
    for (const payload of [
      '[]',
      '1',
      'null',
      '{',
      7,
      undefined,
      `{"a":"${'x'.repeat(1_048_577)}"}`,
    ]) {
      expect(parseMessage(payload)).toBeNull();
    }
  });

  it('has an id of a small alphabet', () => {
    expect(isRequestId('p1-ab_Z')).toBe(true);
    for (const id of ['', 'a b', 'a'.repeat(65), 7, null, '<script>']) {
      expect(isRequestId(id)).toBe(false);
    }
  });
});

/* ------------------------------------------------------------------------------------------------ */

const planned = (operation: 'create' | 'get', options: Record<string, unknown> = {}) => {
  const result = planPasskeyRequest(
    operation,
    'req-1',
    operation === 'create' ? create(options) : get(options),
    origin,
  );
  if (result.kind !== 'native') {
    throw new Error(result.reason);
  }
  return result.plan;
};

/** A minimal CBOR writer, for the parts an attestation object is made of. */
type Cbor = number | string | Buffer | Map<Cbor, Cbor>;
function cbor(value: Cbor): Buffer {
  const head = (major: number, length: number): Buffer =>
    length < 24
      ? Buffer.from([(major << 5) | length])
      : length < 256
        ? Buffer.from([(major << 5) | 24, length])
        : Buffer.from([(major << 5) | 25, length >> 8, length & 255]);
  if (typeof value === 'number') {
    return value >= 0 ? head(0, value) : head(1, -1 - value);
  }
  if (typeof value === 'string') {
    return Buffer.concat([head(3, Buffer.byteLength(value)), Buffer.from(value)]);
  }
  if (Buffer.isBuffer(value)) {
    return Buffer.concat([head(2, value.length), value]);
  }
  return Buffer.concat([
    head(5, value.size),
    ...[...value].flatMap(([key, entry]) => [cbor(key), cbor(entry)]),
  ]);
}

/** An attestation object of a new credential with an ES256 key, and the key it holds. */
function attestation() {
  const { publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const jwk = publicKey.export({ format: 'jwk' });
  const cose = cbor(
    new Map<Cbor, Cbor>([
      [1, 2],
      [3, -7],
      [-1, 1],
      [-2, Buffer.from(jwk.x ?? '', 'base64url')],
      [-3, Buffer.from(jwk.y ?? '', 'base64url')],
    ]),
  );
  const credentialId = Buffer.from('credential-id');
  const length = Buffer.alloc(2);
  length.writeUInt16BE(credentialId.length);
  const authData = Buffer.concat([
    Buffer.alloc(32, 1),
    Buffer.from([0x45]),
    Buffer.alloc(4),
    Buffer.alloc(16, 2),
    length,
    credentialId,
    cose,
  ]);
  const object = cbor(
    new Map<Cbor, Cbor>([
      ['fmt', 'none'],
      ['attStmt', new Map()],
      ['authData', authData],
    ]),
  );
  return { object, authData, spki: publicKey.export({ type: 'spki', format: 'der' }) };
}

describe('the attestation object of a new credential', () => {
  it('gives the authenticator data, the algorithm and the public key as SubjectPublicKeyInfo', () => {
    const { object, authData, spki } = attestation();
    expect(parseAttestation(object.toString('base64url'))).toEqual({
      authenticatorData: authData.toString('base64url'),
      publicKeyAlgorithm: -7,
      publicKey: spki.toString('base64url'),
    });
  });

  it('is nothing when it cannot be read', () => {
    const { object } = attestation();
    for (const broken of [
      '',
      '!!!',
      b64('not cbor at all'),
      object.subarray(0, 30).toString('base64url'),
      cbor(new Map<Cbor, Cbor>([['fmt', 'none']])).toString('base64url'),
      // No attested credential data in the flags.
      cbor(new Map<Cbor, Cbor>([['authData', Buffer.alloc(60)]])).toString('base64url'),
    ]) {
      expect(parseAttestation(broken)).toBeNull();
    }
  });

  it('gives the data without a key when the key is of a kind that is not known', () => {
    const { authData } = attestation();
    const cose = cbor(
      new Map<Cbor, Cbor>([
        [1, 99],
        [3, -99],
      ]),
    );
    const odd = Buffer.concat([authData.subarray(0, 55 + 'credential-id'.length), cose]);
    const object = cbor(new Map<Cbor, Cbor>([['authData', odd]]));
    expect(parseAttestation(object.toString('base64url'))).toEqual({
      authenticatorData: odd.toString('base64url'),
      publicKeyAlgorithm: -99,
      publicKey: null,
    });
  });
});

describe('the answer of the native module', () => {
  const native = (answer: unknown) => JSON.stringify(answer);

  it('makes a new credential of a registration', () => {
    const { object, authData, spki } = attestation();
    const plan = planned('create', { extensions: { credProps: true } });
    expect(
      answerFromNative(
        native({
          ok: true,
          credential: {
            id: b64('credential-id'),
            attachment: 'platform',
            clientDataJSON: b64('{"type":"webauthn.create"}'),
            attestationObject: object.toString('base64url'),
            transports: [],
          },
        }),
        plan,
      ),
    ).toEqual({
      kind: 'credential',
      credential: {
        operation: 'create',
        id: b64('credential-id'),
        authenticatorAttachment: 'platform',
        clientDataJSON: b64('{"type":"webauthn.create"}'),
        attestationObject: object.toString('base64url'),
        authenticatorData: authData.toString('base64url'),
        publicKey: spki.toString('base64url'),
        publicKeyAlgorithm: -7,
        transports: ['hybrid', 'internal'],
        clientExtensionResults: { credProps: { rk: true } },
      },
    });
  });

  it('tells nothing of an extension that the page did not ask for', () => {
    const { object } = attestation();
    const answer = answerFromNative(
      native({
        ok: true,
        credential: {
          id: b64('x'),
          attachment: 'cross-platform',
          clientDataJSON: b64('{}'),
          attestationObject: object.toString('base64url'),
          transports: ['usb'],
        },
      }),
      planned('create'),
    );
    expect(answer).toMatchObject({
      credential: {
        clientExtensionResults: {},
        transports: ['usb'],
        authenticatorAttachment: 'cross-platform',
      },
    });
  });

  it('says a security key keeps its credential only when the page asked for that', () => {
    const { object } = attestation();
    const key = {
      ok: true,
      credential: {
        id: b64('x'),
        attachment: 'cross-platform',
        clientDataJSON: b64('{}'),
        attestationObject: object.toString('base64url'),
      },
    };
    const props = { extensions: { credProps: true } };
    expect(answerFromNative(native(key), planned('create', props))).toMatchObject({
      credential: { clientExtensionResults: { credProps: {} } },
    });
    expect(
      answerFromNative(
        native(key),
        planned('create', { ...props, authenticatorSelection: { residentKey: 'required' } }),
      ),
    ).toMatchObject({ credential: { clientExtensionResults: { credProps: { rk: true } } } });
  });

  it('makes an assertion of a sign-in', () => {
    expect(
      answerFromNative(
        native({
          ok: true,
          credential: {
            id: b64('credential-id'),
            attachment: 'cross-platform',
            clientDataJSON: b64('{"type":"webauthn.get"}'),
            authenticatorData: b64(Buffer.alloc(37)),
            signature: b64('signature'),
            userHandle: b64('user-1'),
          },
        }),
        planned('get'),
      ),
    ).toEqual({
      kind: 'credential',
      credential: {
        operation: 'get',
        id: b64('credential-id'),
        authenticatorAttachment: 'cross-platform',
        clientDataJSON: b64('{"type":"webauthn.get"}'),
        authenticatorData: b64(Buffer.alloc(37)),
        signature: b64('signature'),
        userHandle: b64('user-1'),
        clientExtensionResults: {},
      },
    });
  });

  it('has no user handle when the credential has none', () => {
    const assertion = (userHandle: unknown) =>
      answerFromNative(
        native({
          ok: true,
          credential: {
            id: b64('a'),
            attachment: 'platform',
            clientDataJSON: b64('{}'),
            authenticatorData: b64('data'),
            signature: b64('sig'),
            userHandle,
          },
        }),
        planned('get'),
      );
    expect(assertion(null)).toMatchObject({ credential: { userHandle: null } });
    expect(assertion('')).toMatchObject({ credential: { userHandle: null } });
  });

  const refusal = (answer: unknown, operation: 'create' | 'get' = 'get') =>
    answerFromNative(native(answer), planned(operation));
  const notAllowed = {
    kind: 'error',
    name: 'NotAllowedError',
    message: 'The operation either timed out or was not allowed.',
  };

  it('says "not allowed" for what Chromium says it for: the person cancels, the system fails', () => {
    const domain = 'com.apple.AuthenticationServices.AuthorizationError';
    for (const code of [1000, 1001, 1002, 1003, 1004, 1005, 1010]) {
      expect(refusal({ ok: false, reason: 'failed', code, domain })).toEqual(notAllowed);
    }
    expect(refusal({ ok: false, reason: 'cancelled' })).toEqual(notAllowed);
    expect(refusal({ ok: false, reason: 'busy' })).toEqual(notAllowed);
    expect(refusal({ ok: false, reason: 'exception' })).toEqual(notAllowed);
  });

  it('says the authenticator was registered before when the system finds one of the excluded credentials', () => {
    const matched = {
      ok: false,
      reason: 'failed',
      code: 1006,
      domain: 'com.apple.AuthenticationServices.AuthorizationError',
    };
    expect(refusal(matched, 'create')).toEqual({
      kind: 'error',
      name: 'InvalidStateError',
      message: 'The authenticator was previously registered.',
    });
    // The same code from another domain, or for a sign-in, is no such thing.
    expect(refusal({ ...matched, domain: 'NSCocoaErrorDomain' }, 'create')).toEqual(notAllowed);
    expect(refusal(matched, 'get')).toEqual(notAllowed);
  });

  it("hands the request back when no credential type of it can be made, or the person said no to the system's passkeys", () => {
    expect(refusal({ ok: false, reason: 'unsupported' }, 'create')).toEqual({
      kind: 'fallback',
      reason: 'unsupported',
    });
    expect(refusal({ ok: false, reason: 'platform-denied' })).toEqual({
      kind: 'fallback',
      reason: 'platform-denied',
    });
  });

  it('hands the request back when the system cannot show a sheet for it', () => {
    expect(refusal({ ok: false, reason: 'unavailable' })).toEqual({
      kind: 'fallback',
      reason: 'unavailable',
    });
    expect(refusal({ ok: false, reason: 'no-window' })).toEqual({
      kind: 'fallback',
      reason: 'no-window',
    });
  });

  it('never trusts an answer that is not one', () => {
    for (const text of [
      '',
      'nonsense',
      '[]',
      '{}',
      'null',
      '{"ok":true}',
      '{"ok":true,"credential":{}}',
    ]) {
      expect(answerFromNative(text, planned('get')), text).toEqual(notAllowed);
    }
    // An assertion that lacks its signature, a registration that lacks its attestation.
    expect(
      refusal({
        ok: true,
        credential: { id: b64('a'), clientDataJSON: b64('{}'), authenticatorData: b64('d') },
      }),
    ).toEqual(notAllowed);
    expect(
      refusal({ ok: true, credential: { id: b64('a'), clientDataJSON: b64('{}') } }, 'create'),
    ).toEqual(notAllowed);
    // An attestation that cannot be read: no site could use the credential.
    expect(
      refusal(
        {
          ok: true,
          credential: {
            id: b64('a'),
            clientDataJSON: b64('{}'),
            attestationObject: b64('not cbor'),
          },
        },
        'create',
      ),
    ).toEqual(notAllowed);
  });
});
