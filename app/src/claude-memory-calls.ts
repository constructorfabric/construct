import { callAgent, claudeMemoryLimits, failureText } from './agent-socket';
import type { Where } from './agent-socket';
import { claudeMemoryLine, isClaudeTarget, parseClaudeMemoryReply } from './claude-memory-protocol';
import type { ClaudeMemoryAction, ClaudeMemoryResult } from './claude-memory-protocol';

export type ClaudeMemoryHandlers = Readonly<
  Record<ClaudeMemoryAction, (target: unknown) => Promise<ClaudeMemoryResult>>
>;

/**
 * What the Claude channels do: each sends one fixed command of the Claude the window names, and
 * the window sends nothing else.
 */
export function createClaudeMemoryHandlers(where: Where): ClaudeMemoryHandlers {
  const call =
    (action: ClaudeMemoryAction) =>
    async (target: unknown): Promise<ClaudeMemoryResult> => {
      if (!isClaudeTarget(target)) {
        return { ok: false, error: 'there is no such Claude' };
      }
      try {
        return parseClaudeMemoryReply(
          await callAgent(
            where.env,
            where.platform,
            claudeMemoryLine(target, action),
            claudeMemoryLimits,
          ),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    };
  return { get: call('get'), connect: call('connect'), disconnect: call('disconnect') };
}
