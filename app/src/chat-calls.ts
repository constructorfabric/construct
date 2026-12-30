import {
  AgentSilentError,
  agentSocketPath,
  callAgent,
  callAgentLines,
  chatReadLimits,
  chatStreamLimits,
  failureText,
  isAgentAbsent,
  settingsLimits,
  streamAgent,
} from './agent-socket';
import type { AgentStream, StreamLimits, Where } from './agent-socket';
import {
  chatSendLine,
  deleteAll,
  isCallId,
  isConversationId,
  parseChatEvent,
  parseChatInput,
  parseDeleteReply,
  parseGetLines,
  parseListReply,
  reasonAgentAbsent,
  reasonUnreadable,
} from './chat-protocol';
import type {
  AnswerEvent,
  ChatEvent,
  DeleteResult,
  GetResult,
  ListResult,
  SendResult,
} from './chat-protocol';

const invalidInput = 'the window sent a chat request in a form the app does not accept';
/** After `chat-stop` the agent ends the answer at once; this is how long the app waits for it. */
const stopGraceMs = 1500;

export interface ChatHandlers {
  readonly list: () => Promise<ListResult>;
  readonly get: (value: unknown) => Promise<GetResult>;
  readonly remove: (value: unknown) => Promise<DeleteResult>;
  readonly send: (value: unknown) => SendResult;
  /** Stops the answers of the conversation that the call belongs to. */
  readonly stop: (call: unknown) => Promise<void>;
  /** Stops every answer. */
  readonly stopAll: () => Promise<void>;
  /** Closes the socket of every running answer, when the window goes away. */
  readonly close: () => void;
}

interface Running {
  readonly call: string;
  stream: AgentStream;
  /** Empty for a new chat, until the agent says `start`. */
  conversation: string;
  readonly guard: { timer: ReturnType<typeof setTimeout> | undefined };
}

/**
 * What the chat channels do. The window's input is checked here, since the window is not trusted.
 * Any number of answers run at once, each on a connection of its own: its lines go to `emit` as
 * they arrive, each with the call it belongs to, and the window never sees a socket. Nothing here
 * logs a message or an answer.
 */
export function createChatHandlers(
  where: Where,
  emit: (event: ChatEvent) => void,
  limits: { readonly stream: StreamLimits; readonly stopGraceMs: number } = {
    stream: chatStreamLimits,
    stopGraceMs,
  },
): ChatHandlers {
  const running = new Map<string, Running>();

  const tell = (current: Running, event: AnswerEvent): void => {
    emit({ ...event, call: current.call, conversation: current.conversation });
  };

  const end = (current: Running, event: AnswerEvent): void => {
    if (running.get(current.call) !== current) {
      return;
    }
    clearTimeout(current.guard.timer);
    running.delete(current.call);
    current.stream.close();
    tell(current, event);
  };

  /**
   * Asks the agent to stop the answers of `conversation`. The answer ends with the agent's `done`,
   * which comes after the part is stored. When it does not come soon, the socket is closed, which
   * the agent also takes as a stop.
   */
  const stopConversation = async (
    conversation: string,
    calls: readonly Running[],
  ): Promise<void> => {
    for (const current of calls) {
      current.guard.timer ??= setTimeout(() => {
        end(current, { event: 'done', stopped: true });
      }, limits.stopGraceMs);
    }
    try {
      await callAgent(where.env, where.platform, `chat-stop ${conversation}`, settingsLimits);
    } catch {
      // The guards above end the answers.
    }
  };

  /** Stops `calls`: a new chat that the agent has not named yet is simply let go. */
  const stopCalls = async (calls: readonly Running[]): Promise<void> => {
    const named = new Map<string, Running[]>();
    for (const current of calls) {
      if (current.conversation === '') {
        end(current, { event: 'done', stopped: true });
      } else {
        named.set(current.conversation, [...(named.get(current.conversation) ?? []), current]);
      }
    }
    await Promise.all(
      [...named].map(([conversation, group]) => stopConversation(conversation, group)),
    );
  };

  return {
    list: async () => {
      try {
        const lines = await callAgentLines(where.env, where.platform, 'chat-list', chatReadLimits);
        return parseListReply(lines[0] ?? '');
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    get: async (value) => {
      if (!isConversationId(value)) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseGetLines(
          await callAgentLines(where.env, where.platform, `chat-get ${value}`, chatReadLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    remove: async (value) => {
      if (value !== deleteAll && !isConversationId(value)) {
        return { ok: false, error: invalidInput };
      }
      try {
        return parseDeleteReply(
          await callAgent(where.env, where.platform, `chat-delete ${value}`, settingsLimits),
        );
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
    },
    send: (value) => {
      const input = parseChatInput(value);
      // A call that runs still has its name: a second answer under it would take its events.
      if (input === null || running.has(input.call)) {
        return { ok: false, error: invalidInput };
      }
      let path: string;
      try {
        path = agentSocketPath(where.env, where.platform);
      } catch (error) {
        return { ok: false, error: failureText(error) };
      }
      const current: Running = {
        call: input.call,
        stream: { close: () => undefined },
        conversation: input.conversation,
        guard: { timer: undefined },
      };
      // The stream is made first and put in `current` after: its callbacks run later, never inside
      // this call, so `current` is complete by then.
      const stream = streamAgent(
        path,
        chatSendLine(input),
        limits.stream,
        (line) => {
          let event: AnswerEvent | null;
          try {
            event = parseChatEvent(line);
          } catch {
            end(current, { event: 'error', reason: reasonUnreadable });
            return;
          }
          if (event === null) {
            return;
          }
          if (event.event === 'start') {
            current.conversation = event.conversation;
            tell(current, event);
          } else if (event.event === 'delta' || event.event === 'tool') {
            tell(current, event);
          } else {
            end(current, event);
          }
        },
        (error) => {
          // The agent closed the socket, or the call failed, before it said how the answer ended.
          let reason = 'cut';
          if (error instanceof AgentSilentError) {
            reason = 'timeout';
          } else if (isAgentAbsent(error)) {
            reason = reasonAgentAbsent;
          }
          end(current, { event: 'error', reason });
        },
      );
      current.stream = stream;
      running.set(current.call, current);
      return { ok: true };
    },
    stop: async (value) => {
      const current = isCallId(value) ? running.get(value) : undefined;
      if (current === undefined) {
        return;
      }
      // The agent stops by conversation, so the answers of the same conversation end together.
      await stopCalls(
        current.conversation === ''
          ? [current]
          : [...running.values()].filter((other) => other.conversation === current.conversation),
      );
    },
    stopAll: () => stopCalls([...running.values()]),
    close: () => {
      for (const current of running.values()) {
        clearTimeout(current.guard.timer);
        current.stream.close();
      }
      running.clear();
    },
  };
}
