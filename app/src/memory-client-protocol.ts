import { parseLine, replyError } from './agent-json';

/** Which client reads Construct's memory: Claude Code, the Claude desktop app, or Codex. */
export type MemoryClient = 'claude-code' | 'claude-app' | 'codex';

/**
 * Where Construct is in that client: one of its MCP servers (for Claude Code, of every folder), not
 * one, or that client is not on the computer.
 */
export type MemoryClientState = 'connected' | 'not_connected' | 'not_installed';

export type MemoryClientResult =
  | { readonly ok: true; readonly state: MemoryClientState }
  | { readonly ok: false; readonly error: string };

export interface MemoryClientApi {
  readonly getMemoryClient: (target: MemoryClient) => Promise<MemoryClientResult>;
  readonly connectMemoryClient: (target: MemoryClient) => Promise<MemoryClientResult>;
  readonly disconnectMemoryClient: (target: MemoryClient) => Promise<MemoryClientResult>;
}

export const MEMORY_CLIENT_GET_CHANNEL = 'memory-client:get';
export const MEMORY_CLIENT_CONNECT_CHANNEL = 'memory-client:connect';
export const MEMORY_CLIENT_DISCONNECT_CHANNEL = 'memory-client:disconnect';

export type MemoryClientAction = 'get' | 'connect' | 'disconnect';

const commands: Readonly<Record<MemoryClient, string>> = {
  'claude-code': 'claude-memory',
  'claude-app': 'claude-app-memory',
  codex: 'codex-memory',
};

/** The agent command of `action` for `target`. */
export function memoryClientLine(target: MemoryClient, action: MemoryClientAction): string {
  return `${commands[target]}-${action}`;
}

export function isMemoryClient(value: unknown): value is MemoryClient {
  return typeof value === 'string' && Object.hasOwn(commands, value);
}

const states: readonly MemoryClientState[] = ['connected', 'not_connected', 'not_installed'];

function isState(value: unknown): value is MemoryClientState {
  return states.some((state) => state === value);
}

/** Turns a reply of one of the commands into a result; anything else is an error. */
export function parseMemoryClientReply(line: string): MemoryClientResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isState(reply.state)) {
    throw new Error('the agent reply says no state of the client');
  }
  return { ok: true, state: reply.state };
}
