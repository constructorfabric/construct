import { callAgent, memoryClientLimits, failureText } from './agent-socket';
import type { Where } from './agent-socket';
import { memoryClientLine, isMemoryClient, parseMemoryClientReply } from './memory-client-protocol';
import type { MemoryClientAction, MemoryClientResult } from './memory-client-protocol';

export type MemoryClientHandlers = Readonly<
  Record<MemoryClientAction, (target: unknown) => Promise<MemoryClientResult>>
>;

/**
 * What the memory client channels do: each sends one fixed command of the client the window
 * names, and the window sends nothing else.
 */
export function createMemoryClientHandlers(where: Where): MemoryClientHandlers {
  const call =
    (action: MemoryClientAction) =>
    async (target: unknown): Promise<MemoryClientResult> => {
      if (!isMemoryClient(target)) {
        return { ok: false, error: 'there is no such client' };
      }
      try {
        return parseMemoryClientReply(
          await callAgent(
            where.env,
            where.platform,
            memoryClientLine(target, action),
            memoryClientLimits,
          ),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    };
  return { get: call('get'), connect: call('connect'), disconnect: call('disconnect') };
}
