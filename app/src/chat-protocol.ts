import { isRecord, parseLine, replyError } from './agent-json';

/** One conversation of the sidebar. */
export interface ConversationSummary {
  readonly id: string;
  /** The first message, cut by the agent; it never holds more than the user typed. */
  readonly title: string;
  readonly time: string;
}

/**
 * A message of the thread. A `tool` message is the short line of one tool call, which the agent
 * writes; it never holds the call's arguments or result.
 */
export interface ChatMessage {
  readonly role: 'user' | 'assistant' | 'tool';
  readonly text: string;
}

/** What the agent says while it answers, line by line. `reason` is one of its fixed texts. */
export type AnswerEvent =
  | { readonly event: 'start'; readonly conversation: string }
  | { readonly event: 'delta'; readonly text: string }
  | { readonly event: 'tool'; readonly line: string }
  | { readonly event: 'done'; readonly stopped: boolean }
  | { readonly event: 'error'; readonly reason: string };

/**
 * What the window hears of an answer: the agent's event, with the call it belongs to and the
 * conversation of that call. The conversation of a new chat is empty until its `start`.
 */
export type ChatEvent = AnswerEvent & {
  readonly call: string;
  readonly conversation: string;
};

export interface ChatInput {
  /** The window's own name for this answer; its events carry it. Never the same for two answers. */
  readonly call: string;
  /** An id, or empty for a new conversation. */
  readonly conversation: string;
  readonly message: string;
}

export type ListResult =
  | { readonly ok: true; readonly conversations: readonly ConversationSummary[] }
  | { readonly ok: false; readonly error: string };

export type GetResult =
  | { readonly ok: true; readonly messages: readonly ChatMessage[] }
  | { readonly ok: false; readonly error: string };

export type DeleteResult = { readonly ok: true } | { readonly ok: false; readonly error: string };

/** Whether an answer was started. Its events come through `onChatEvent`. */
export type SendResult = { readonly ok: true } | { readonly ok: false; readonly error: string };

export interface ChatApi {
  readonly listConversations: () => Promise<ListResult>;
  readonly getConversation: (conversation: string) => Promise<GetResult>;
  /** One conversation, or `all`. */
  readonly deleteConversation: (which: string) => Promise<DeleteResult>;
  /** Starts an answer, whatever other answers run. Each answer has a connection of its own. */
  readonly sendMessage: (input: ChatInput) => Promise<SendResult>;
  /**
   * Asks the agent to end the answers of the conversation that this call belongs to; the ends
   * come as events. The answers of any other conversation go on.
   */
  readonly stopAnswer: (call: string) => Promise<void>;
  /** The same for every answer that runs. */
  readonly stopAllAnswers: () => Promise<void>;
  /** Returns the function that removes the listener. */
  readonly onChatEvent: (listener: (event: ChatEvent) => void) => () => void;
}

export const CHAT_LIST_CHANNEL = 'chat:list';
export const CHAT_GET_CHANNEL = 'chat:get';
export const CHAT_DELETE_CHANNEL = 'chat:delete';
export const CHAT_SEND_CHANNEL = 'chat:send';
export const CHAT_STOP_CHANNEL = 'chat:stop';
export const CHAT_STOP_ALL_CHANNEL = 'chat:stop-all';
export const CHAT_EVENT_CHANNEL = 'chat:event';

/** What the app says itself, next to the agent's reasons. */
export const reasonAgentAbsent = 'agent not running';
export const reasonUnreadable = 'unreadable answer';

/** The `all` that `chat-delete` takes; a conversation id is a UUID, so the two never meet. */
export const deleteAll = 'all';

const conversationId = /^[0-9a-f-]{1,64}$/i;
const callId = /^[0-9a-z-]{1,64}$/i;

/** The input of a bridge call, which comes from the window and so is checked. */
export function parseChatInput(value: unknown): ChatInput | null {
  if (!isRecord(value)) {
    return null;
  }
  const { call, conversation, message } = value;
  if (
    typeof call !== 'string' ||
    typeof conversation !== 'string' ||
    typeof message !== 'string'
  ) {
    return null;
  }
  if (!isCallId(call) || (conversation !== '' && !conversationId.test(conversation))) {
    return null;
  }
  return { call, conversation, message };
}

/** Whether `value`, which comes from the window, can name a call. */
export function isCallId(value: unknown): value is string {
  return typeof value === 'string' && callId.test(value);
}

/** Whether `value`, which comes from the window, can go into a `chat-get` or `chat-delete` line. */
export function isConversationId(value: unknown): value is string {
  return typeof value === 'string' && conversationId.test(value);
}

/** `chat-send {...}`; the message is JSON-encoded, so it cannot end the line. */
export function chatSendLine(input: Pick<ChatInput, 'conversation' | 'message'>): string {
  return `chat-send ${JSON.stringify({ conversation: input.conversation, message: input.message })}`;
}

/**
 * One line of a `chat-send` answer: `null` for an event the window does not know, an error for
 * anything else.
 */
export function parseChatEvent(line: string): AnswerEvent | null {
  const reply = parseLine(line);
  switch (reply.event) {
    case 'start':
      if (typeof reply.conversation !== 'string') {
        throw new Error('the agent event has no conversation');
      }
      return { event: 'start', conversation: reply.conversation };
    case 'delta':
      if (typeof reply.text !== 'string') {
        throw new Error('the agent event has no text');
      }
      return { event: 'delta', text: reply.text };
    case 'tool':
      if (typeof reply.line !== 'string') {
        throw new Error('the agent event has no line');
      }
      return { event: 'tool', line: reply.line };
    case 'done':
      return { event: 'done', stopped: reply.stopped === true };
    case 'error':
      if (typeof reply.reason !== 'string') {
        throw new Error('the agent event has no reason');
      }
      return { event: 'error', reason: reply.reason };
    default:
      if (typeof reply.event !== 'string') {
        throw new Error('the agent sent a line that is no event');
      }
      return null;
  }
}

/** Turns a `chat-list` reply into a result. The agent sends the newest first. */
export function parseListReply(line: string): ListResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (!Array.isArray(reply.conversations)) {
    throw new Error('the agent reply has no conversations');
  }
  const conversations = (reply.conversations as unknown[]).map((entry): ConversationSummary => {
    if (
      !isRecord(entry) ||
      typeof entry.conversation !== 'string' ||
      typeof entry.title !== 'string' ||
      typeof entry.time !== 'string'
    ) {
      throw new Error('the agent listed a conversation in a form the app does not accept');
    }
    return { id: entry.conversation, title: entry.title, time: entry.time };
  });
  return { ok: true, conversations };
}

/**
 * Turns the lines of `chat-get` into a result: the turns of the user, the assistant and the tool
 * lines, without the tool records and without turns of a role the window does not know.
 */
export function parseGetLines(lines: readonly string[]): GetResult {
  const messages: ChatMessage[] = [];
  for (const line of lines) {
    const record = parseLine(line);
    const error = replyError(record);
    if (error !== null) {
      return { ok: false, error };
    }
    if (record.kind !== 'turn') {
      continue;
    }
    if (typeof record.role !== 'string' || typeof record.text !== 'string') {
      throw new Error('the agent sent a turn in a form the app does not accept');
    }
    if (record.role === 'user' || record.role === 'assistant' || record.role === 'tool') {
      messages.push({ role: record.role, text: record.text });
    }
  }
  return { ok: true, messages };
}

/** Turns a `chat-delete` reply into a result. */
export function parseDeleteReply(line: string): DeleteResult {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  if (typeof reply.deleted !== 'number') {
    throw new Error('the agent reply has no count');
  }
  return { ok: true };
}
