import { readFile } from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';
import { isRecord } from './agent-json';
import { agentSocketPath, callAgent, failureText } from './agent-socket';
import type { CallLimits, Where } from './agent-socket';
import {
  eraseLine,
  isDeletableFactId,
  matchLine,
  parseMatchReply,
  parseMatchRequest,
  parseEraseReply,
  parseErasing,
  parseProfile,
  parseProfileNode,
  parseVersionPage,
  reasonAgentNotRunning,
  reasonNotReady,
} from './memory-protocol';
import type {
  EraseResult,
  MatchResult,
  ErasingResult,
  FactDeleteResult,
  NodeResult,
  ProfileResult,
  VersionResult,
} from './memory-protocol';

/** The person the agent's host serves: the one identity of a desktop. */
const personId = '11111111-6a88-4768-9dfc-6bcd5187d9ed';
const connectionFile = 'connection.json';

/**
 * How the calls to the gear are bounded: the wait for one answer, the wait for a forget, and an
 * answer's size. A forget has more time than a read: the gear's delete has a write budget of 20 s
 * and is not cancel-safe, so the app does not cut it short.
 */
export interface MemoryLimits {
  readonly deadlineMs: number;
  readonly deleteDeadlineMs: number;
  readonly maxBodyBytes: number;
}

export const memoryLimits: MemoryLimits = {
  deadlineMs: 5000,
  deleteDeadlineMs: 30_000,
  maxBodyBytes: 8 * 1024 * 1024,
};

/**
 * `memory-erase` waits for what the agent holds (a running answer up to 30 s, the setup run up to
 * 60 s) and makes two calls of up to 15 s to the host, so it takes about 120 s when nothing else
 * holds the agent. The app waits 3 minutes; an answer later than that is shown as a failure
 * with the app's own reason, and the page then looks at the gear.
 */
export const eraseLimits: CallLimits = { deadlineMs: 180_000, maxReplyChars: 4096 };

/** `memory-match` answers at once: what it keeps, or that it asks the model. */
export const matchLimits: CallLimits = { deadlineMs: 5000, maxReplyChars: 256 * 1024 };

export interface MemoryHandlers {
  readonly profile: () => Promise<ProfileResult>;
  /** The id comes from the window, so it is checked here before it is put in a route. */
  readonly node: (factId: unknown) => Promise<NodeResult>;
  readonly version: () => Promise<VersionResult>;
  /** The id comes from the window, so it is checked here before it is put in a route. */
  readonly remove: (factId: unknown) => Promise<FactDeleteResult>;
  /** Has the agent erase everything about the person; the end is read with `erasing`. */
  readonly erase: () => Promise<EraseResult>;
  /** Whether the gear still reports an erasure that runs. */
  readonly erasing: () => Promise<ErasingResult>;
  /** The request comes from the window, so it is checked here before it goes to the agent. */
  readonly match: (request: unknown) => Promise<MatchResult>;
}

/** A failure whose text is one of the app's fixed reasons: it never holds a token or an answer. */
class MemoryFailure extends Error {}

const notRunning = (): MemoryFailure => new MemoryFailure(reasonAgentNotRunning);
const notReady = (): MemoryFailure => new MemoryFailure(reasonNotReady);

interface Connection {
  readonly port: number;
  readonly token: string;
}

const tokenShape = /^[\w.~+/=-]{1,256}$/;

/**
 * What the agent's host announced: its port and token, read on every call, since the host can
 * come back on another port. No file is an agent that is not running; a file that says nothing
 * usable is a gear that is not ready.
 */
async function readConnection(where: Where): Promise<Connection> {
  let file: string;
  try {
    file = path.join(path.dirname(agentSocketPath(where.env, where.platform)), connectionFile);
  } catch {
    throw notRunning();
  }
  let text: string;
  try {
    text = await readFile(file, 'utf8');
  } catch {
    throw notRunning();
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw notReady();
  }
  if (!isRecord(parsed)) {
    throw notReady();
  }
  const { port, token } = parsed;
  if (
    typeof port !== 'number' ||
    !Number.isInteger(port) ||
    port < 1 ||
    port > 65_535 ||
    typeof token !== 'string' ||
    !tokenShape.test(token)
  ) {
    throw notReady();
  }
  return { port, token };
}

/**
 * One request to the host on the loopback address, with the token. It succeeds on a status in
 * `accepted`, and answers it with the status and the JSON body: the body is read when `readBody`
 * says so for the status, else it is not read. Any other status, or a body that is too large or not
 * JSON, is a gear that is not ready.
 */
interface Answer {
  readonly status: number;
  readonly body: unknown;
}

function send(
  connection: Connection,
  method: 'GET' | 'DELETE',
  route: string,
  limits: MemoryLimits,
  accepted: readonly number[],
  readBody: (status: number) => boolean,
): Promise<Answer> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const settle = (finish: () => void): void => {
      if (!settled) {
        settled = true;
        clearTimeout(deadline);
        finish();
      }
    };
    const request = http.request(
      {
        host: '127.0.0.1',
        port: connection.port,
        path: route,
        method,
        headers: { Authorization: `Bearer ${connection.token}`, Accept: 'application/json' },
      },
      (response) => {
        if (!accepted.includes(response.statusCode ?? 0)) {
          response.resume();
          settle(() => {
            request.destroy();
            reject(notReady());
          });
          return;
        }
        const status = response.statusCode ?? 0;
        if (!readBody(status)) {
          response.resume();
          settle(() => {
            request.destroy();
            resolve({ status, body: undefined });
          });
          return;
        }
        const chunks: Buffer[] = [];
        let size = 0;
        response.on('data', (chunk: Buffer) => {
          size += chunk.length;
          if (size > limits.maxBodyBytes) {
            settle(() => {
              request.destroy();
              reject(notReady());
            });
            return;
          }
          chunks.push(chunk);
        });
        response.on('end', () => {
          settle(() => {
            try {
              resolve({ status, body: JSON.parse(Buffer.concat(chunks).toString('utf8')) });
            } catch {
              reject(notReady());
            }
          });
        });
        response.on('error', () => {
          settle(() => {
            reject(notReady());
          });
        });
      },
    );
    // The deadline is for the whole request, whatever the host writes meanwhile.
    const deadline = setTimeout(() => {
      settle(() => {
        request.destroy();
        reject(notReady());
      });
    }, limits.deadlineMs);
    request.on('error', (error: NodeJS.ErrnoException) => {
      settle(() => {
        reject(error.code === 'ECONNREFUSED' ? notRunning() : notReady());
      });
    });
    request.end();
  });
}

function subjectRoute(tail: string): string {
  return `/construct/v1/subjects/${personId}/${tail}`;
}

const always = (): boolean => true;
const never = (): boolean => false;

function failure(error: unknown): { readonly ok: false; readonly error: string } {
  return { ok: false, error: error instanceof MemoryFailure ? error.message : reasonNotReady };
}

/**
 * The calls of the Memory page to the gear's own routes for the person. The window asks for
 * "the profile", "this node", "the version" and "forget this node"; the port and the token stay here,
 * and every failure is answered as a value with a fixed reason.
 */
export function createMemoryHandlers(
  where: Where,
  limits: MemoryLimits = memoryLimits,
): MemoryHandlers {
  return {
    profile: async () => {
      try {
        const connection = await readConnection(where);
        const { body } = await send(
          connection,
          'GET',
          subjectRoute('profile'),
          limits,
          [200],
          always,
        );
        const categories = parseProfile(body);
        if (categories === null) {
          throw notReady();
        }
        return { ok: true, categories };
      } catch (error) {
        return failure(error);
      }
    },
    node: async (factId) => {
      try {
        if (typeof factId !== 'string' || !isDeletableFactId(factId)) {
          throw notReady();
        }
        const connection = await readConnection(where);
        const { status, body } = await send(
          connection,
          'GET',
          subjectRoute(`profile/nodes/${encodeURIComponent(factId)}`),
          limits,
          [200, 404],
          (answered) => answered === 200,
        );
        if (status === 404) {
          return { ok: false, missing: true };
        }
        const node = parseProfileNode(body);
        if (node === null) {
          throw notReady();
        }
        return { ok: true, node };
      } catch (error) {
        return failure(error);
      }
    },
    remove: async (factId) => {
      try {
        if (typeof factId !== 'string' || !isDeletableFactId(factId)) {
          throw notReady();
        }
        const connection = await readConnection(where);
        // A 204 and a 404 both mean the fact is gone; the body is never read.
        await send(
          connection,
          'DELETE',
          subjectRoute(`facts/${encodeURIComponent(factId)}`),
          { ...limits, deadlineMs: limits.deleteDeadlineMs },
          [204, 404],
          never,
        );
        return { ok: true };
      } catch (error) {
        return failure(error);
      }
    },
    match: async (value) => {
      const request = parseMatchRequest(value);
      if (request === null) {
        return {
          ok: false,
          error: 'the window sent a match request in a form the app does not accept',
        };
      }
      try {
        return parseMatchReply(
          await callAgent(where.env, where.platform, matchLine(request), matchLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    erase: async () => {
      try {
        return parseEraseReply(await callAgent(where.env, where.platform, eraseLine, eraseLimits));
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    erasing: async () => {
      try {
        const connection = await readConnection(where);
        const erasing = parseErasing(
          (await send(connection, 'GET', subjectRoute('settings'), limits, [200], always)).body,
        );
        if (erasing === null) {
          throw notReady();
        }
        return { ok: true, erasing };
      } catch (error) {
        return failure(error);
      }
    },
    version: async () => {
      try {
        const connection = await readConnection(where);
        const { body } = await send(
          connection,
          'GET',
          subjectRoute('facts?limit=1'),
          limits,
          [200],
          always,
        );
        const version = parseVersionPage(body);
        if (version === undefined) {
          throw notReady();
        }
        return { ok: true, version };
      } catch (error) {
        return failure(error);
      }
    },
  };
}
