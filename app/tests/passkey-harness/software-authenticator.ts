import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import type { KeyObject } from 'node:crypto';
import type { NativeStatus, PasskeyNative } from '../../src/browser-passkeys';

/**
 * A stand-in for the native module of the system's passkeys (native/passkeys/passkeys.mm), for the tests that
 * run without Apple's sheet: a software authenticator that makes and uses ES256 credentials, and answers with
 * what the real module's JSON has. It builds the client data and the authenticator data as a browser does, from
 * the origin and the relying party id of the request it is given, so a stand-in relying party can verify what
 * comes out exactly as a real one would.
 *
 * It proves the path from the page to the module and back. It proves nothing about Apple's API.
 */

/** A value of the part of CBOR that an attestation uses. */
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

const sha256 = (data: Buffer | string): Buffer => createHash('sha256').update(data).digest();

interface Held {
  readonly id: string;
  readonly finish: (answer: string) => void;
}

interface Credential {
  readonly id: Buffer;
  readonly rpId: string;
  readonly key: KeyObject;
  readonly userHandle: Buffer | null;
  counter: number;
}

/** What the authenticator is told to do with the next request. */
export type Behaviour =
  | { readonly kind: 'answer' }
  /** Keeps the request until `release` or `cancel`, as the sheet does while the person decides. */
  | { readonly kind: 'hold' }
  /** The system refuses with this code of its authorization errors. */
  | { readonly kind: 'refuse'; readonly code: number };

export class SoftwareAuthenticator implements PasskeyNative {
  /** Every request the module was given, as parsed. */
  readonly requests: Record<string, unknown>[] = [];
  /** The window handles it was given, by length. */
  readonly windows: number[] = [];
  /** The ids that were cancelled. */
  readonly cancelled: string[] = [];
  behaviour: Behaviour = { kind: 'answer' };
  private held: Held | null = null;
  private readonly credentials: Credential[] = [];

  constructor(private readonly state: NativeStatus) {}

  status(): string {
    return JSON.stringify(this.state);
  }

  requestAuthorization(callback: (state: string) => void): void {
    callback(this.state.authorization);
  }

  perform(request: string, window: Buffer, callback: (answer: string) => void): void {
    const parsed = JSON.parse(request) as Record<string, unknown>;
    this.requests.push(parsed);
    this.windows.push(window.length);
    const id = String(parsed.id);
    // The real module answers from the main queue, never inside the call.
    const finish = (answer: string): void => {
      if (this.held?.id === id) {
        this.held = null;
      }
      setImmediate(() => {
        callback(answer);
      });
    };
    if (this.behaviour.kind === 'hold') {
      this.held = { id, finish };
      return;
    }
    if (this.behaviour.kind === 'refuse') {
      finish(
        JSON.stringify({
          ok: false,
          reason: 'failed',
          code: this.behaviour.code,
          domain: 'com.apple.AuthenticationServices.AuthorizationError',
        }),
      );
      return;
    }
    finish(JSON.stringify(parsed.operation === 'create' ? this.create(parsed) : this.get(parsed)));
  }

  cancel(id: string): void {
    this.cancelled.push(id);
    // As the real module does: the sheet closes, and the request ends with "cancelled".
    this.held?.finish(JSON.stringify({ ok: false, reason: 'cancelled' }));
  }

  /** The person approves the request that waits. */
  release(): void {
    const held = this.held;
    const request = this.requests.find((each) => each.id === held?.id);
    if (held !== null && request !== undefined) {
      held.finish(
        JSON.stringify(request.operation === 'create' ? this.create(request) : this.get(request)),
      );
    }
  }

  private clientData(type: string, request: Record<string, unknown>): Buffer {
    return Buffer.from(
      JSON.stringify({
        type,
        challenge: request.challenge,
        origin: request.origin,
        crossOrigin: false,
      }),
    );
  }

  private create(request: Record<string, unknown>) {
    const rpId = String(request.rpId);
    const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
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
    const id = randomBytes(16);
    const length = Buffer.alloc(2);
    length.writeUInt16BE(id.length);
    // User present, user verified, attested credential data included.
    const authData = Buffer.concat([
      sha256(rpId),
      Buffer.from([0x45]),
      Buffer.alloc(4),
      Buffer.alloc(16),
      length,
      id,
      cose,
    ]);
    const user = request.user as { id?: string } | undefined;
    this.credentials.push({
      id,
      rpId,
      key: privateKey,
      userHandle: typeof user?.id === 'string' ? Buffer.from(user.id, 'base64url') : null,
      counter: 0,
    });
    return {
      ok: true,
      credential: {
        id: id.toString('base64url'),
        attachment: 'platform',
        clientDataJSON: this.clientData('webauthn.create', request).toString('base64url'),
        attestationObject: cbor(
          new Map<Cbor, Cbor>([
            ['fmt', 'none'],
            ['attStmt', new Map()],
            ['authData', authData],
          ]),
        ).toString('base64url'),
        transports: [],
      },
    };
  }

  private get(request: Record<string, unknown>) {
    const rpId = String(request.rpId);
    const allowed = (request.credentials as { id: string }[] | undefined) ?? [];
    const credential = this.credentials.find(
      (each) =>
        each.rpId === rpId &&
        (allowed.length === 0 ||
          allowed.some((entry) => entry.id === each.id.toString('base64url'))),
    );
    if (credential === undefined) {
      return {
        ok: false,
        reason: 'failed',
        code: 1001,
        domain: 'com.apple.AuthenticationServices.AuthorizationError',
      };
    }
    credential.counter += 1;
    const counter = Buffer.alloc(4);
    counter.writeUInt32BE(credential.counter);
    // User present and user verified.
    const authData = Buffer.concat([sha256(rpId), Buffer.from([0x05]), counter]);
    const clientData = this.clientData('webauthn.get', request);
    const signature = sign('sha256', Buffer.concat([authData, sha256(clientData)]), credential.key);
    return {
      ok: true,
      credential: {
        id: credential.id.toString('base64url'),
        attachment: 'platform',
        clientDataJSON: clientData.toString('base64url'),
        authenticatorData: authData.toString('base64url'),
        signature: signature.toString('base64url'),
        userHandle: credential.userHandle?.toString('base64url') ?? null,
      },
    };
  }
}
