import { createHash, createPublicKey, randomBytes, verify } from 'node:crypto';
import { createServer } from 'node:http';
import type { IncomingMessage, Server, ServerResponse } from 'node:http';

/**
 * A stand-in relying party: a site with a sign-in page that asks for a passkey, and a server that checks what
 * comes back the way a real one does (WebAuthn level 2, section 7): the client data names the type, the
 * challenge it issued and its own origin; the authenticator data starts with the hash of its relying party id,
 * says the user was present; and the signature over the authenticator data and the hash of the client data is
 * good for the public key it stored at registration. A page of a test calls `window.rp.register()` and
 * `window.rp.signIn()` and gets the verdict of the server.
 */

export interface Verdict {
  readonly ok: boolean;
  readonly error?: string;
  readonly id?: string;
  readonly counter?: number;
}

const page = (body: string): string =>
  `<!doctype html><meta charset="utf-8"><title>Stand-in site</title>${body}`;

/** What the page script does: both calls return the server's verdict, or the name of the error the call ended with. */
const script = `
const b64 = (buffer) => btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/\\+/g, '-').replace(/\\//g, '_').replace(/=+$/, '');
const bytes = (text) => Uint8Array.from(atob(text.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
const post = async (path, body) => (await fetch(path, { method: 'POST', body: JSON.stringify(body) })).json();
const challenge = async () => (await (await fetch('/challenge')).json()).challenge;
window.rp = {
  async register(extra = {}) {
    const issued = await challenge();
    const credential = await navigator.credentials.create({ publicKey: {
      challenge: bytes(issued),
      rp: { name: 'Stand-in site' },
      user: { id: new Uint8Array([1, 2, 3, 4]), name: 'ada', displayName: 'Ada' },
      pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
      authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
      ...extra,
    } });
    return post('/register', {
      challenge: issued,
      id: credential.id,
      rawId: b64(credential.rawId),
      clientDataJSON: b64(credential.response.clientDataJSON),
      attestationObject: b64(credential.response.attestationObject),
      authenticatorData: b64(credential.response.getAuthenticatorData()),
      publicKey: b64(credential.response.getPublicKey()),
      publicKeyAlgorithm: credential.response.getPublicKeyAlgorithm(),
      transports: credential.response.getTransports(),
      attachment: credential.authenticatorAttachment,
      extensions: credential.getClientExtensionResults(),
    });
  },
  async signIn(extra = {}, signal = undefined) {
    const issued = await challenge();
    const credential = await navigator.credentials.get({ signal, publicKey: { challenge: bytes(issued), ...extra } });
    return post('/login', {
      challenge: issued,
      id: credential.id,
      clientDataJSON: b64(credential.response.clientDataJSON),
      authenticatorData: b64(credential.response.authenticatorData),
      signature: b64(credential.response.signature),
      userHandle: credential.response.userHandle ? b64(credential.response.userHandle) : null,
    });
  },
  /** What a call ended with: its verdict, or the name and message of its error. */
  async attempt(kind, ...args) {
    try {
      return { verdict: await window.rp[kind](...args) };
    } catch (error) {
      return { error: error.name, message: String(error.message) };
    }
  },
};
`;

export interface RelyingParty {
  /** `http://localhost:<port>`: the origin of the site, under a name that WebAuthn accepts. */
  readonly origin: string;
  /** The same site under another port: another origin, for a frame. */
  readonly framed: string;
  /** The verdicts it gave, in order. */
  readonly verdicts: Verdict[];
  readonly close: () => Promise<void>;
}

const sha256 = (data: Buffer): Buffer => createHash('sha256').update(data).digest();

async function body(request: IncomingMessage): Promise<Record<string, string | number | null>> {
  const chunks: Buffer[] = [];
  for await (const chunk of request) {
    chunks.push(chunk as Buffer);
  }
  return JSON.parse(Buffer.concat(chunks).toString('utf8')) as Record<
    string,
    string | number | null
  >;
}

function listen(server: Server): Promise<number> {
  return new Promise((resolve) => {
    server.listen(0, () => {
      const address = server.address();
      resolve(typeof address === 'object' && address !== null ? address.port : 0);
    });
  });
}

export async function startRelyingParty(): Promise<RelyingParty> {
  const issued = new Set<string>();
  const stored = new Map<string, { spki: Buffer; counter: number }>();
  const verdicts: Verdict[] = [];
  let origin = '';

  const checkClient = (
    message: Record<string, string | number | null>,
    type: string,
    authData: Buffer,
    flags: number,
  ): string | null => {
    const challenge = String(message.challenge);
    if (!issued.delete(challenge)) {
      return 'the challenge was not issued';
    }
    const clientData = Buffer.from(String(message.clientDataJSON), 'base64url');
    const parsed = JSON.parse(clientData.toString('utf8')) as Record<string, unknown>;
    if (parsed.type !== type) return `the type is ${String(parsed.type)}`;
    if (parsed.challenge !== challenge) return 'the challenge is not the one issued';
    if (parsed.origin !== origin) return `the origin is ${String(parsed.origin)}, not ${origin}`;
    if (parsed.crossOrigin === true) return 'the request came from another origin';
    if (!authData.subarray(0, 32).equals(sha256(Buffer.from(new URL(origin).hostname)))) {
      return 'the hash of the relying party id is not the one of this site';
    }
    if (((authData[32] ?? 0) & flags) !== flags) return 'the flags are not the ones needed';
    return null;
  };

  const answer = (request: IncomingMessage, response: ServerResponse): void => {
    void (async () => {
      const send = (verdict: Verdict | { challenge: string }): void => {
        if ('ok' in verdict) verdicts.push(verdict);
        response.writeHead(200, { 'content-type': 'application/json' });
        response.end(JSON.stringify(verdict));
      };
      const route = request.url?.split('?')[0] ?? '/';
      if (route === '/challenge') {
        const challenge = randomBytes(32).toString('base64url');
        issued.add(challenge);
        send({ challenge });
      } else if (route === '/register') {
        const message = await body(request);
        const authData = Buffer.from(String(message.authenticatorData), 'base64url');
        const failure = checkClient(message, 'webauthn.create', authData, 0x41);
        if (failure !== null) {
          send({ ok: false, error: failure });
        } else if (
          Buffer.from(String(message.rawId), 'base64url').toString('base64url') !== message.id
        ) {
          send({ ok: false, error: 'id and rawId differ' });
        } else if (message.publicKeyAlgorithm !== -7) {
          send({ ok: false, error: `algorithm ${String(message.publicKeyAlgorithm)}` });
        } else {
          stored.set(String(message.id), {
            spki: Buffer.from(String(message.publicKey), 'base64url'),
            counter: 0,
          });
          send({ ok: true, id: String(message.id) });
        }
      } else if (route === '/login') {
        const message = await body(request);
        const authData = Buffer.from(String(message.authenticatorData), 'base64url');
        const failure = checkClient(message, 'webauthn.get', authData, 0x01);
        const known = stored.get(String(message.id));
        if (failure !== null) {
          send({ ok: false, error: failure });
        } else if (known === undefined) {
          send({ ok: false, error: 'no such credential' });
        } else {
          const signed = Buffer.concat([
            authData,
            sha256(Buffer.from(String(message.clientDataJSON), 'base64url')),
          ]);
          const good = verify(
            'sha256',
            signed,
            createPublicKey({ key: known.spki, format: 'der', type: 'spki' }),
            Buffer.from(String(message.signature), 'base64url'),
          );
          const counter = authData.readUInt32BE(33);
          if (!good) {
            send({ ok: false, error: 'the signature is not good for the stored key' });
          } else if (counter <= known.counter) {
            send({ ok: false, error: 'the counter did not grow' });
          } else {
            known.counter = counter;
            send({ ok: true, id: String(message.id), counter });
          }
        }
      } else if (route === '/') {
        response.writeHead(200, { 'content-type': 'text/html' });
        response.end(page(`<h1>Stand-in site</h1><script>${script}</script>`));
      } else if (route === '/frame') {
        // A page that asks from inside a frame of another origin.
        response.writeHead(200, { 'content-type': 'text/html' });
        response.end(page(`<script>${script}</script>`));
      } else if (route === '/framing') {
        response.writeHead(200, { 'content-type': 'text/html' });
        response.end(page(`<iframe id="frame" src="${framedOrigin}/frame"></iframe>`));
      } else {
        response.writeHead(404);
        response.end();
      }
    })();
  };

  let framedOrigin = '';
  const server = createServer(answer);
  const framedServer = createServer(answer);
  const [port, framedPort] = await Promise.all([listen(server), listen(framedServer)]);
  origin = `http://localhost:${port}`;
  framedOrigin = `http://localhost:${framedPort}`;
  return {
    origin,
    framed: framedOrigin,
    verdicts,
    close: async () => {
      server.closeAllConnections();
      framedServer.closeAllConnections();
      await Promise.all([
        new Promise((done) => server.close(done)),
        new Promise((done) => framedServer.close(done)),
      ]);
    },
  };
}
