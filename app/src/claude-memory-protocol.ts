import { parseLine, replyError } from './agent-json';

/**
 * Where Construct is in the person's own Claude Code: one of its MCP servers for every folder, not
 * one, or there is no Claude Code on the computer.
 */
export type ClaudeMemoryState = 'connected' | 'not_connected' | 'no_claude_code';

export type ClaudeMemoryResult =
  | { readonly ok: true; readonly state: ClaudeMemoryState }
  | { readonly ok: false; readonly error: string };

export interface ClaudeMemoryApi {
  readonly getClaudeMemory: () => Promise<ClaudeMemoryResult>;
  readonly connectClaudeMemory: () => Promise<ClaudeMemoryResult>;
  readonly disconnectClaudeMemory: () => Promise<ClaudeMemoryResult>;
}

export const CLAUDE_MEMORY_GET_CHANNEL = 'claude-memory:get';
export const CLAUDE_MEMORY_CONNECT_CHANNEL = 'claude-memory:connect';
export const CLAUDE_MEMORY_DISCONNECT_CHANNEL = 'claude-memory:disconnect';

export const claudeMemoryGetLine = 'claude-memory-get';
export const claudeMemoryConnectLine = 'claude-memory-connect';
export const claudeMemoryDisconnectLine = 'claude-memory-disconnect';

const states: readonly ClaudeMemoryState[] = ['connected', 'not_connected', 'no_claude_code'];

function isState(value: unknown): value is ClaudeMemoryState {
  return states.some((state) => state === value);
}

/** Turns a reply of one of the three commands into a result; anything else is an error. */
export function parseClaudeMemoryReply(line: string): ClaudeMemoryResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!isState(reply.state)) {
    throw new Error('the agent reply says nothing of Claude Code');
  }
  return { ok: true, state: reply.state };
}
