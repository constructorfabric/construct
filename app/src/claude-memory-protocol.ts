import { parseLine, replyError } from './agent-json';

/** Which Claude reads Construct's memory: Claude Code, or the Claude desktop app. */
export type ClaudeTarget = 'code' | 'app';

/**
 * Where Construct is in that Claude: one of its MCP servers (for Claude Code, of every folder), not
 * one, or that Claude is not on the computer.
 */
export type ClaudeMemoryState = 'connected' | 'not_connected' | 'not_installed';

export type ClaudeMemoryResult =
  | { readonly ok: true; readonly state: ClaudeMemoryState }
  | { readonly ok: false; readonly error: string };

export interface ClaudeMemoryApi {
  readonly getClaudeMemory: (target: ClaudeTarget) => Promise<ClaudeMemoryResult>;
  readonly connectClaudeMemory: (target: ClaudeTarget) => Promise<ClaudeMemoryResult>;
  readonly disconnectClaudeMemory: (target: ClaudeTarget) => Promise<ClaudeMemoryResult>;
}

export const CLAUDE_MEMORY_GET_CHANNEL = 'claude-memory:get';
export const CLAUDE_MEMORY_CONNECT_CHANNEL = 'claude-memory:connect';
export const CLAUDE_MEMORY_DISCONNECT_CHANNEL = 'claude-memory:disconnect';

export type ClaudeMemoryAction = 'get' | 'connect' | 'disconnect';

const commands: Readonly<Record<ClaudeTarget, string>> = {
  code: 'claude-memory',
  app: 'claude-app-memory',
};

/** The agent command of `action` for `target`. */
export function claudeMemoryLine(target: ClaudeTarget, action: ClaudeMemoryAction): string {
  return `${commands[target]}-${action}`;
}

export function isClaudeTarget(value: unknown): value is ClaudeTarget {
  return typeof value === 'string' && Object.hasOwn(commands, value);
}

const states: readonly ClaudeMemoryState[] = ['connected', 'not_connected', 'not_installed'];

function isState(value: unknown): value is ClaudeMemoryState {
  return states.some((state) => state === value);
}

/** Turns a reply of one of the commands into a result; anything else is an error. */
export function parseClaudeMemoryReply(line: string): ClaudeMemoryResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isState(reply.state)) {
    throw new Error('the agent reply says nothing of Claude');
  }
  return { ok: true, state: reply.state };
}
