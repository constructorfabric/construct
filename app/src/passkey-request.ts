import { createPublicKey } from 'node:crypto';
import { domainToASCII } from 'node:url';
import { getDomain } from 'tldts';
import { isRecord } from './agent-json';

/**
 * The part of the browser passkeys that is only data: what a page asks for as the page script sends it, what
 * the native module is asked to do, and what its answer makes of the credential that the page gets. Nothing
 * here touches Electron, the window or the module, so each rule can be tried alone.
 *
 * The rule that runs through all of it: a request that is not plainly one that Apple's API can serve is not
 * refused here, it is handed back to the browser's own WebAuthn (`fallback`). Chromium is the authority on
 * what a page may ask and on the errors it gets for a wrong request, and it serves the Touch ID passkeys and
 * the USB keys; so a request this file is unsure of, or does not support, gets exactly what it gets without
 * the bridge.
 */

export type PasskeyOperation = 'create' | 'get';

/** What the native module is asked to do (see native/passkeys/passkeys.mm, which reads exactly these fields). */
export interface NativePasskeyRequest {
  readonly id: string;
  readonly operation: PasskeyOperation;
  /** The origin of the page, as the browser knows it: not a word of the page's own. */
  readonly origin: string;
  readonly rpId: string;
  /** Base64url. */
  readonly challenge: string;
  readonly user?: { readonly id: string; readonly name: string; readonly displayName: string };
  /** The COSE algorithms the site accepts, for a new credential. */
  readonly algorithms: readonly number[];
  /** The credentials to leave out (new) or to use (existing). */
  readonly credentials: readonly { readonly id: string; readonly transports: readonly string[] }[];
  readonly attachment: 'platform' | 'cross-platform' | null;
  readonly userVerification: 'required' | 'preferred' | 'discouraged';
  readonly residentKey: 'required' | 'preferred' | 'discouraged';
  readonly attestation: 'none' | 'indirect' | 'direct';
  /** Whether the system may offer a phone by QR code. */
  readonly hybrid: boolean;
  readonly crossOrigin: false;
}

/** A request that passed the checks: what to ask, for how long, and what to say of the extension afterwards. */
export interface PlannedPasskeyRequest {
  readonly request: NativePasskeyRequest;
  readonly timeoutMs: number;
  /** The page asked for the `credProps` extension. */
  readonly credProps: boolean;
}

export type PasskeyPlan =
  | { readonly kind: 'native'; readonly plan: PlannedPasskeyRequest }
  /** Let the browser's own WebAuthn serve it. `reason` is for the log only. */
  | { readonly kind: 'fallback'; readonly reason: string };

/** The longest and the shortest a request may wait, as Chromium clamps what the page asks for. */
export const MIN_TIMEOUT_MS = 10_000;
export const MAX_TIMEOUT_MS = 600_000;
/** What a request without a timeout waits. */
export const DEFAULT_TIMEOUT_MS = 300_000;

const MAX_MESSAGE_CHARS = 1_048_576;
const MAX_CHALLENGE_BYTES = 65_536;
const MAX_CREDENTIALS = 256;
const MAX_CREDENTIAL_ID_BYTES = 1_023;
const MAX_USER_ID_BYTES = 64;

const fallback = (reason: string): PasskeyPlan => ({ kind: 'fallback', reason });

/** The size in bytes of base64url text, or -1 when it is not base64url. */
function base64urlBytes(value: unknown): number {
  if (typeof value !== 'string' || !/^[A-Za-z0-9_-]*$/.test(value) || value.length % 4 === 1) {
    return -1;
  }
  return Buffer.from(value, 'base64url').length;
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | undefined {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value)
    ? (value as T)
    : undefined;
}

/** Whether the origin may ask for a passkey: an HTTPS one, or `localhost`, as Chromium has it. */
export function isSecureOrigin(origin: URL): boolean {
  if (origin.protocol === 'https:') {
    return true;
  }
  const host = origin.hostname;
  return origin.protocol === 'http:' && (host === 'localhost' || host.endsWith('.localhost'));
}

/**
 * The relying party id for this origin, or `null` when the page may not claim it: it has to be the host of
 * the origin or a domain above it that is not a public suffix. The public suffix list is the one of `tldts`,
 * private suffixes (`github.io`) included.
 */
export function relyingPartyFor(origin: URL, requested: unknown): string | null {
  const host = origin.hostname.toLowerCase();
  const wanted = requested === undefined || requested === '' ? host : requested;
  if (
    typeof wanted !== 'string' ||
    wanted !== wanted.toLowerCase() ||
    domainToASCII(wanted) !== wanted
  ) {
    return null;
  }
  if (wanted === host) {
    return /^[0-9.]+$/.test(wanted) || wanted.includes(':') ? null : wanted;
  }
  if (!host.endsWith(`.${wanted}`)) {
    return null;
  }
  if (wanted === 'localhost') {
    return wanted;
  }
  return getDomain(wanted, { allowPrivateDomains: true }) === null ? null : wanted;
}

interface Descriptor {
  readonly id: string;
  readonly transports: readonly string[];
}

/** The credential descriptors of a request; `null` for a list that is not plainly valid. */
function descriptorsOf(value: unknown): Descriptor[] | null {
  if (value === undefined) {
    return [];
  }
  if (!Array.isArray(value) || value.length > MAX_CREDENTIALS) {
    return null;
  }
  const descriptors: Descriptor[] = [];
  for (const entry of value as unknown[]) {
    if (!isRecord(entry) || entry.type !== 'public-key') {
      return null;
    }
    const size = base64urlBytes(entry.id);
    if (size < 1 || size > MAX_CREDENTIAL_ID_BYTES) {
      return null;
    }
    const transports = Array.isArray(entry.transports)
      ? (entry.transports as unknown[]).filter((each): each is string => typeof each === 'string')
      : [];
    descriptors.push({ id: entry.id as string, transports });
  }
  return descriptors;
}

/** The time a request may wait, from the page's own number. */
export function timeoutOf(requested: unknown): number {
  if (typeof requested !== 'number' || !Number.isFinite(requested)) {
    return DEFAULT_TIMEOUT_MS;
  }
  return Math.min(MAX_TIMEOUT_MS, Math.max(MIN_TIMEOUT_MS, Math.round(requested)));
}

/** Whether the request names a way to reach a credential other than the phone's, and only those. */
function noPhone(credentials: readonly Descriptor[]): boolean {
  return (
    credentials.length > 0 &&
    credentials.every((each) => each.transports.length > 0 && !each.transports.includes('hybrid'))
  );
}

/**
 * What to do with one request of a page. `options` is what the page script sent (the page's options with
 * their binary parts as base64url), `origin` is the origin that the browser itself says the page has.
 */
export function planPasskeyRequest(
  operation: PasskeyOperation,
  id: string,
  rawOptions: unknown,
  origin: string,
): PasskeyPlan {
  let url: URL;
  try {
    url = new URL(origin);
  } catch {
    return fallback('the origin is not an address');
  }
  if (!isRecord(rawOptions) || !isSecureOrigin(url) || url.origin === 'null') {
    return fallback('not a request of a secure origin');
  }
  const options = rawOptions;
  const creating = operation === 'create';
  const rp = isRecord(options.rp) ? options.rp : {};
  const rpId = relyingPartyFor(url, creating ? rp.id : options.rpId);
  if (rpId === null) {
    return fallback('the page may not claim this relying party');
  }
  const challengeSize = base64urlBytes(options.challenge);
  if (challengeSize < 1 || challengeSize > MAX_CHALLENGE_BYTES) {
    return fallback('the challenge is not usable');
  }
  const credentials = descriptorsOf(
    creating ? options.excludeCredentials : options.allowCredentials,
  );
  if (credentials === null) {
    return fallback('the credential list is not usable');
  }
  const extensions = options.extensions;
  let credProps = false;
  if (extensions !== undefined) {
    // Apple's API gives the page nothing of the other extensions, and a site that depends on one must not be
    // told that it was evaluated.
    if (!isRecord(extensions) || Object.keys(extensions).some((key) => key !== 'credProps')) {
      return fallback('an extension that the system sheet does not serve');
    }
    credProps = extensions.credProps === true;
  }
  const selection = isRecord(options.authenticatorSelection) ? options.authenticatorSelection : {};
  const attestation = options.attestation === undefined ? 'none' : options.attestation;
  const kinds = ['none', 'indirect', 'direct'] as const;
  const attestationKind = oneOf(attestation, kinds);
  if (attestationKind === undefined) {
    // Enterprise attestation is for managed devices, which this sheet does not serve; and anything else is wrong.
    return fallback('the attestation is not one this sheet serves');
  }
  const attachment =
    oneOf(selection.authenticatorAttachment, ['platform', 'cross-platform'] as const) ?? null;
  const verification = oneOf(creating ? selection.userVerification : options.userVerification, [
    'required',
    'preferred',
    'discouraged',
  ] as const);
  const residentKey =
    oneOf(selection.residentKey, ['required', 'preferred', 'discouraged'] as const) ??
    (selection.requireResidentKey === true ? 'required' : 'preferred');

  let user: NativePasskeyRequest['user'];
  let algorithms: number[] = [];
  if (creating) {
    const raw = options.user;
    if (
      !isRecord(raw) ||
      typeof raw.name !== 'string' ||
      // The standard allows an empty name, which Apple's API does not take: Chromium's own WebAuthn serves it.
      raw.name.length === 0 ||
      typeof raw.displayName !== 'string' ||
      base64urlBytes(raw.id) < 1 ||
      base64urlBytes(raw.id) > MAX_USER_ID_BYTES
    ) {
      return fallback('the user is not usable');
    }
    user = { id: raw.id as string, name: raw.name, displayName: raw.displayName };
    const parameters: unknown = options.pubKeyCredParams;
    if (!Array.isArray(parameters)) {
      return fallback('no credential parameters');
    }
    // An empty list means ES256 and RS256, as the standard says.
    algorithms =
      parameters.length === 0
        ? [-7, -257]
        : (parameters as unknown[]).flatMap((each) =>
            isRecord(each) && each.type === 'public-key' && Number.isInteger(each.alg)
              ? [each.alg as number]
              : [],
          );
    if (algorithms.length === 0) {
      return fallback('no algorithm that the system can use');
    }
  }

  const request: NativePasskeyRequest = {
    id,
    operation,
    origin: url.origin,
    rpId,
    challenge: options.challenge as string,
    ...(user === undefined ? {} : { user }),
    algorithms,
    credentials,
    attachment,
    userVerification: verification ?? 'preferred',
    residentKey,
    attestation: attestationKind,
    // Where a new credential may be made is for the site's attachment to say; for an existing one, its transports.
    hybrid: attachment !== 'platform' && (creating || !noPhone(credentials)),
    crossOrigin: false,
  };
  return { kind: 'native', plan: { request, timeoutMs: timeoutOf(options.timeout), credProps } };
}

/** Parses the text of a message from the page; `null` when it is too long or not a JSON object. */
export function parseMessage(payload: unknown): Record<string, unknown> | null {
  if (typeof payload !== 'string' || payload.length > MAX_MESSAGE_CHARS) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(payload);
    return isRecord(parsed) && !Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/** The shape of a request id that the page script makes. */
export function isRequestId(value: unknown): value is string {
  return typeof value === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(value);
}

/* ------------------------------------------------------------------------------------------------ */
/* The answer of the native module                                                                    */
/* ------------------------------------------------------------------------------------------------ */

/** The name of the error that Apple's API gives when the new credential is one the site said it has. */
const AUTHORIZATION_DOMAIN = 'com.apple.AuthenticationServices.AuthorizationError';
const MATCHED_EXCLUDED_CREDENTIAL = 1006;

export type DomErrorName =
  | 'NotAllowedError'
  | 'InvalidStateError'
  | 'NotSupportedError'
  | 'AbortError';

export type PasskeyAnswer =
  | { readonly kind: 'credential'; readonly credential: PageCredential }
  | { readonly kind: 'error'; readonly name: DomErrorName; readonly message: string }
  /** The native module cannot serve it here (no entitlement, no window): the browser's own WebAuthn does. */
  | { readonly kind: 'fallback'; readonly reason: string };

/** The credential as the page script rebuilds it: every binary part is base64url. */
export interface PageCredential {
  readonly operation: PasskeyOperation;
  readonly id: string;
  readonly authenticatorAttachment: 'platform' | 'cross-platform';
  readonly clientDataJSON: string;
  readonly clientExtensionResults: Record<string, unknown>;
  /** A new credential. */
  readonly attestationObject?: string;
  readonly authenticatorData?: string;
  readonly publicKey?: string | null;
  readonly publicKeyAlgorithm?: number | null;
  readonly transports?: readonly string[];
  /** An existing one. */
  readonly signature?: string;
  readonly userHandle?: string | null;
}

const NOT_ALLOWED = 'The operation either timed out or was not allowed.';

/**
 * What the page gets for the answer of the native module (the JSON text it called back with). A failure of
 * Apple's API is mapped by its code and domain, never by its words: only "the credential is already on this
 * device" is told apart from every other refusal, which Chromium reports as one `NotAllowedError` too.
 */
export function answerFromNative(
  text: string,
  plan: Pick<PlannedPasskeyRequest, 'request' | 'credProps'>,
): PasskeyAnswer {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return { kind: 'error', name: 'NotAllowedError', message: NOT_ALLOWED };
  }
  if (!isRecord(parsed)) {
    return { kind: 'error', name: 'NotAllowedError', message: NOT_ALLOWED };
  }
  if (parsed.ok !== true) {
    const reason = parsed.reason;
    // What the system's sheet cannot serve, or the person does not want it to (the answer "no" to the question
    // whether this app may use the passkeys of the system), is left to Chromium's own WebAuthn: security keys
    // and Touch ID may still serve it, and if nothing does it says so in its own words.
    if (
      reason === 'unavailable' ||
      reason === 'no-window' ||
      reason === 'unsupported' ||
      reason === 'platform-denied'
    ) {
      return { kind: 'fallback', reason: String(reason) };
    }
    if (
      parsed.domain === AUTHORIZATION_DOMAIN &&
      parsed.code === MATCHED_EXCLUDED_CREDENTIAL &&
      plan.request.operation === 'create'
    ) {
      return {
        kind: 'error',
        name: 'InvalidStateError',
        message: 'The authenticator was previously registered.',
      };
    }
    return { kind: 'error', name: 'NotAllowedError', message: NOT_ALLOWED };
  }
  const credential = credentialFromNative(parsed.credential, plan);
  return credential === null
    ? { kind: 'error', name: 'NotAllowedError', message: NOT_ALLOWED }
    : { kind: 'credential', credential };
}

function credentialFromNative(
  raw: unknown,
  plan: Pick<PlannedPasskeyRequest, 'request' | 'credProps'>,
): PageCredential | null {
  if (!isRecord(raw)) {
    return null;
  }
  const { id, clientDataJSON } = raw;
  const attachment = raw.attachment === 'platform' ? 'platform' : 'cross-platform';
  if (base64urlBytes(id) < 1 || base64urlBytes(clientDataJSON) < 1) {
    return null;
  }
  const common = {
    id: id as string,
    authenticatorAttachment: attachment,
    clientDataJSON: clientDataJSON as string,
  } as const;
  if (plan.request.operation === 'create') {
    const attestationObject = raw.attestationObject;
    if (base64urlBytes(attestationObject) < 1) {
      return null;
    }
    const parsed = parseAttestation(attestationObject as string);
    // Without the authenticator data and the key no site can use the credential: it is not handed over made up.
    if (parsed === null || parsed.publicKeyAlgorithm === null) {
      return null;
    }
    // Only what is known is told: a security key does not say whether it keeps the credential on itself, but
    // a passkey of the system always does, and so does any credential that the site asked to be discoverable.
    const credProps =
      attachment === 'platform' || plan.request.residentKey === 'required' ? { rk: true } : {};
    const transports = Array.isArray(raw.transports)
      ? (raw.transports as unknown[]).filter((each): each is string => typeof each === 'string')
      : [];
    return {
      operation: 'create',
      ...common,
      attestationObject: attestationObject as string,
      authenticatorData: parsed.authenticatorData,
      publicKey: parsed.publicKey,
      publicKeyAlgorithm: parsed.publicKeyAlgorithm,
      // A passkey of the system is also reachable from the phone it was made on, which Apple does not
      // report; a security key's transports are what it says.
      transports: attachment === 'platform' ? ['hybrid', 'internal'] : transports,
      clientExtensionResults: plan.credProps ? { credProps } : {},
    };
  }
  const { authenticatorData, signature, userHandle } = raw;
  if (base64urlBytes(authenticatorData) < 1 || base64urlBytes(signature) < 1) {
    return null;
  }
  return {
    operation: 'get',
    ...common,
    authenticatorData: authenticatorData as string,
    signature: signature as string,
    userHandle:
      typeof userHandle === 'string' && base64urlBytes(userHandle) > 0 ? userHandle : null,
    clientExtensionResults: {},
  };
}

/* ------------------------------------------------------------------------------------------------ */
/* The attestation object                                                                             */
/* ------------------------------------------------------------------------------------------------ */

/** A CBOR value of the part of the format that an attestation uses. */
type Cbor = number | string | boolean | null | Buffer | Cbor[] | Map<Cbor, Cbor>;

/**
 * A reader of CBOR, of the definite-length subset that WebAuthn's authenticator data uses, with limits on the
 * depth and the size of what it reads: its input comes from an authenticator, but a bounded reader fails
 * soundly on a broken one.
 */
function readCbor(data: Buffer, start: number): { value: Cbor; end: number } {
  let cursor = start;
  const take = (length: number): Buffer => {
    if (!Number.isSafeInteger(length) || length < 0 || cursor + length > data.length) {
      throw new Error('truncated');
    }
    const bytes = data.subarray(cursor, cursor + length);
    cursor += length;
    return bytes;
  };
  const read = (depth: number): Cbor => {
    if (depth > 16) {
      throw new Error('too deep');
    }
    const header = take(1)[0] ?? 0;
    const major = header >> 5;
    const info = header & 31;
    if (major === 7) {
      if (info === 20) return false;
      if (info === 21) return true;
      if (info === 22) return null;
      throw new Error('unsupported simple value');
    }
    let length = info;
    if (info === 24) length = take(1).readUInt8();
    else if (info === 25) length = take(2).readUInt16BE();
    else if (info === 26) length = take(4).readUInt32BE();
    else if (info >= 27) throw new Error('unsupported length');
    if (major === 0) return length;
    if (major === 1) return -1 - length;
    if (major === 2) return Buffer.from(take(length));
    if (major === 3) return take(length).toString('utf8');
    if (length > data.length) {
      throw new Error('implausible length');
    }
    if (major === 4) {
      return Array.from({ length }, () => read(depth + 1));
    }
    if (major === 5) {
      const map = new Map<Cbor, Cbor>();
      for (let index = 0; index < length; index += 1) {
        map.set(read(depth + 1), read(depth + 1));
      }
      return map;
    }
    throw new Error('unsupported type');
  };
  const value = read(0);
  return { value, end: cursor };
}

export interface ParsedAttestation {
  /** The authenticator data of the new credential, base64url. */
  readonly authenticatorData: string;
  readonly publicKeyAlgorithm: number | null;
  /** The public key as the DER of a SubjectPublicKeyInfo, base64url; `null` for a key that is not one of the usual. */
  readonly publicKey: string | null;
}

const EC_CURVES: Readonly<Record<number, string>> = { 1: 'P-256', 2: 'P-384', 3: 'P-521' };

/** The key of a COSE key as the DER of a SubjectPublicKeyInfo; `null` for a kind that is not known. */
function spkiOf(cose: Map<Cbor, Cbor>): string | null {
  const bytes = (key: number): string => {
    const value = cose.get(key);
    if (!Buffer.isBuffer(value)) {
      throw new Error('a part of the key is missing');
    }
    return value.toString('base64url');
  };
  let jwk: Record<string, string>;
  const type = cose.get(1);
  const curve = cose.get(-1);
  if (type === 2 && typeof curve === 'number' && EC_CURVES[curve] !== undefined) {
    jwk = { kty: 'EC', crv: EC_CURVES[curve], x: bytes(-2), y: bytes(-3) };
  } else if (type === 3) {
    jwk = { kty: 'RSA', n: bytes(-1), e: bytes(-2) };
  } else if (type === 1 && curve === 6) {
    jwk = { kty: 'OKP', crv: 'Ed25519', x: bytes(-2) };
  } else {
    return null;
  }
  return createPublicKey({ key: jwk, format: 'jwk' })
    .export({ type: 'spki', format: 'der' })
    .toString('base64url');
}

/**
 * The authenticator data and the public key of a new credential, read from its attestation object. `null`
 * when the object is not one that can be read: the page then gets the object as it is and no key, which its
 * server can read from the object just the same.
 */
export function parseAttestation(attestationObject: string): ParsedAttestation | null {
  try {
    const object = readCbor(Buffer.from(attestationObject, 'base64url'), 0).value;
    const authData = object instanceof Map ? object.get('authData') : undefined;
    // 32 bytes of the hash of the relying party id, a byte of flags, 4 of the counter, then, when the flag for
    // attested data is set, the AAGUID (16), the length of the credential id (2) and the id itself.
    if (!Buffer.isBuffer(authData) || authData.length < 55 || ((authData[32] ?? 0) & 0x40) === 0) {
      return null;
    }
    const idLength = authData.readUInt16BE(53);
    const cose = readCbor(authData, 55 + idLength).value;
    const algorithm = cose instanceof Map ? cose.get(3) : undefined;
    return {
      authenticatorData: authData.toString('base64url'),
      publicKeyAlgorithm: typeof algorithm === 'number' ? algorithm : null,
      publicKey: cose instanceof Map ? safely(() => spkiOf(cose)) : null,
    };
  } catch {
    return null;
  }
}

function safely<T>(read: () => T): T | null {
  try {
    return read();
  } catch {
    return null;
  }
}
