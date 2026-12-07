import { callAgent, claudeMemoryLimits, failureText } from './agent-socket';
import type { Where } from './agent-socket';
import {
  claudeMemoryConnectLine,
  claudeMemoryDisconnectLine,
  claudeMemoryGetLine,
  parseClaudeMemoryReply,
} from './claude-memory-protocol';
import type { ClaudeMemoryResult } from './claude-memory-protocol';

export interface ClaudeMemoryHandlers {
  readonly get: () => Promise<ClaudeMemoryResult>;
  readonly connect: () => Promise<ClaudeMemoryResult>;
  readonly disconnect: () => Promise<ClaudeMemoryResult>;
}

/** What the Claude Code channels do: each sends one fixed command, so the window sends no argument. */
export function createClaudeMemoryHandlers(where: Where): ClaudeMemoryHandlers {
  const call = async (line: string): Promise<ClaudeMemoryResult> => {
    try {
      return parseClaudeMemoryReply(
        await callAgent(where.env, where.platform, line, claudeMemoryLimits),
      );
    } catch (error) {
      return { ok: false, error: failureText(error) };
    }
  };
  return {
    get: () => call(claudeMemoryGetLine),
    connect: () => call(claudeMemoryConnectLine),
    disconnect: () => call(claudeMemoryDisconnectLine),
  };
}
