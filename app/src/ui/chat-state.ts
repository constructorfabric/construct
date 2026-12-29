import type { ChatMessage, ConversationSummary } from '../chat-protocol';

/** Why an answer did not come out whole: the agent's reason, or the user's Stop. */
export type Failure =
  | { readonly kind: 'reason'; readonly reason: string }
  | { readonly kind: 'stopped' };

/** An answer that is on its way. Its text goes into the messages of its own thread only. */
export interface Call {
  readonly id: string;
  /** What Try again sends should it fail. */
  readonly message: string;
  /** Whether the agent has stored the message: it said `start` for it. */
  readonly stored: boolean;
  /** The place in the thread's messages of the last one this answer added; `null` before any. */
  readonly last: number | null;
}

/** An answer that did not come out whole, with what its Try again sends. */
export interface Failed {
  readonly call: string;
  readonly failure: Failure;
  readonly message: string;
  readonly stored: boolean;
}

/**
 * What the thread of one conversation shows. Any number of answers may run in it, and in the
 * threads beside it, at the same time.
 */
export interface Thread {
  /** The thread's own name; the conversation of a new chat has none until the agent names it. */
  readonly key: string;
  /** The conversation it shows; empty for a new chat until the agent says `start`. */
  readonly conversation: string;
  readonly messages: readonly ChatMessage[];
  /** Whether the conversation is being read from the agent. */
  readonly loading: boolean;
  readonly loadError: string | null;
  /** The answers that have not ended. */
  readonly calls: readonly Call[];
  readonly failures: readonly Failed[];
}

export interface ChatState {
  /** A text for the sidebar when the list or a delete did not work. */
  readonly notice: string | null;
  /** The `key` of the open thread. */
  readonly active: string;
  /**
   * The open thread, and each other one that still has an answer running or a failure the person
   * has not seen. Any other thread is read from the agent again when it is opened.
   */
  readonly threads: readonly Thread[];
  /** How many threads were made: the next key. */
  readonly made: number;
}

function blank(key: string): Thread {
  return {
    key,
    conversation: '',
    messages: [],
    loading: false,
    loadError: null,
    calls: [],
    failures: [],
  };
}

export const initialChatState: ChatState = {
  notice: null,
  active: 'chat-0',
  threads: [blank('chat-0')],
  made: 1,
};

export type ChatAction =
  /** A list that is the agent's word now: a thread of a conversation it no longer has goes. */
  | { readonly type: 'reloaded'; readonly conversations: readonly ConversationSummary[] }
  | { readonly type: 'notice'; readonly notice: string | null }
  | { readonly type: 'new-chat' }
  | { readonly type: 'open'; readonly conversation: string }
  | {
      readonly type: 'opened';
      readonly conversation: string;
      readonly messages: readonly ChatMessage[];
    }
  /** What the agent holds now of a conversation that showed `shown` when it was read again. */
  | {
      readonly type: 'reread';
      readonly conversation: string;
      readonly shown: readonly ChatMessage[];
      readonly messages: readonly ChatMessage[];
    }
  | { readonly type: 'open-failed'; readonly conversation: string; readonly error: string }
  | { readonly type: 'deleted'; readonly conversation: string }
  | { readonly type: 'deleted-all' }
  /** The user sends `message` as `call`; `retry` is the call whose Try again it is. */
  | {
      readonly type: 'sending';
      readonly call: string;
      readonly message: string;
      readonly retry: string | null;
    }
  | { readonly type: 'send-refused'; readonly call: string; readonly reason: string }
  | { readonly type: 'started'; readonly call: string; readonly conversation: string }
  | { readonly type: 'delta'; readonly call: string; readonly text: string }
  | { readonly type: 'tool'; readonly call: string; readonly line: string }
  | { readonly type: 'done'; readonly call: string; readonly stopped: boolean }
  | { readonly type: 'failed'; readonly call: string; readonly reason: string };

/** The open thread. */
export function activeThread(state: ChatState): Thread {
  return state.threads.find((thread) => thread.key === state.active) ?? blank(state.active);
}

/** Whether an answer of the thread is on its way. */
export function isAnswering(thread: Thread): boolean {
  return thread.calls.length > 0;
}

/** The conversations that have an answer on its way. */
export function answeringConversations(state: ChatState): ReadonlySet<string> {
  return new Set(
    state.threads
      .filter((thread) => thread.conversation !== '' && isAnswering(thread))
      .map((thread) => thread.conversation),
  );
}

/**
 * Whether the person may send in the thread: not while it is being read. A new chat takes one
 * message until the agent has named its conversation, or the second would start another one.
 */
export function canSend(thread: Thread): boolean {
  return !thread.loading && (thread.conversation !== '' || !isAnswering(thread));
}

/**
 * Whether the thread can take what the agent holds now, such as what a paired phone added: not
 * while it is read or answers, nor while it shows a failure, which the agent does not keep.
 */
export function canReread(thread: Thread): boolean {
  return (
    !thread.loading &&
    thread.loadError === null &&
    !isAnswering(thread) &&
    thread.failures.length === 0
  );
}

function sameMessages(a: readonly ChatMessage[], b: readonly ChatMessage[]): boolean {
  return (
    a.length === b.length &&
    a.every((message, i) => message.role === b[i]?.role && message.text === b[i]?.text)
  );
}

/** Whether an answer has written nothing yet, so the thread shows that it waits. */
export function isWaiting(thread: Thread): boolean {
  return thread.calls.some((call) => call.last === null);
}

/** Whether the message at `index` is the newest of an answer that goes on. */
export function isMoving(thread: Thread, index: number): boolean {
  return thread.calls.some((call) => call.last === index);
}

/** A place in the thread: one message, or the tool lines from `first` to `last` in a row. */
export type Row =
  | { readonly kind: 'message'; readonly index: number; readonly message: ChatMessage }
  | {
      readonly kind: 'tools';
      readonly first: number;
      readonly last: number;
      readonly lines: readonly string[];
    };

/**
 * The rows the thread shows: two or more tool lines in a row are one row, every other message is
 * its own. The messages keep one line per call; only the showing puts them together.
 */
export function threadRows(messages: readonly ChatMessage[]): readonly Row[] {
  const rows: Row[] = [];
  messages.forEach((message, index) => {
    const previous = rows.at(-1);
    if (message.role === 'tool' && previous?.kind === 'tools') {
      rows[rows.length - 1] = {
        ...previous,
        last: index,
        lines: [...previous.lines, message.text],
      };
    } else if (
      message.role === 'tool' &&
      previous?.kind === 'message' &&
      previous.message.role === 'tool'
    ) {
      rows[rows.length - 1] = {
        kind: 'tools',
        first: previous.index,
        last: index,
        lines: [previous.message.text, message.text],
      };
    } else {
      rows.push({ kind: 'message', index, message });
    }
  });
  return rows;
}

function isBlank(thread: Thread): boolean {
  return (
    thread.conversation === '' &&
    thread.messages.length === 0 &&
    !thread.loading &&
    thread.loadError === null &&
    !isAnswering(thread) &&
    thread.failures.length === 0
  );
}

/** What stays of the threads once the person leaves the open one: it is gone unless it answers. */
function leave(state: ChatState): readonly Thread[] {
  return state.threads.flatMap((thread) => {
    if (thread.key !== state.active) {
      return [thread];
    }
    // Its failures have been seen.
    return isAnswering(thread) ? [{ ...thread, failures: [] }] : [];
  });
}

/** Opens `thread`, which is new. */
function enter(state: ChatState, thread: Thread): ChatState {
  return {
    ...state,
    threads: [...leave(state), thread],
    active: thread.key,
    made: state.made + 1,
  };
}

/** Keeps `threads`; when the open one is not among them, a new chat is open. */
function keep(state: ChatState, threads: readonly Thread[]): ChatState {
  if (threads.some((thread) => thread.key === state.active)) {
    return { ...state, threads };
  }
  const next = blank(`chat-${String(state.made)}`);
  return { ...state, threads: [...threads, next], active: next.key, made: state.made + 1 };
}

/** The threads that stay: the open one, and those that answer or hold a failure not yet seen. */
function tidy(state: ChatState): ChatState {
  const threads = state.threads.filter(
    (thread) => thread.key === state.active || isAnswering(thread) || thread.failures.length > 0,
  );
  return threads.length === state.threads.length ? state : { ...state, threads };
}

/** Changes the thread that has `call`; any other call than a known one changes nothing. */
function onCall(
  state: ChatState,
  call: string,
  change: (thread: Thread, call: Call) => Thread,
): ChatState {
  for (const thread of state.threads) {
    const found = thread.calls.find((candidate) => candidate.id === call);
    if (found !== undefined) {
      const changed = change(thread, found);
      return tidy({
        ...state,
        threads: state.threads.map((other) => (other === thread ? changed : other)),
      });
    }
  }
  return state;
}

function onActive(state: ChatState, change: (thread: Thread) => Thread): ChatState {
  return {
    ...state,
    threads: state.threads.map((thread) => (thread.key === state.active ? change(thread) : thread)),
  };
}

/** The thread of the conversation that is being read. */
function onLoading(
  state: ChatState,
  conversation: string,
  change: (thread: Thread) => Thread,
): ChatState {
  return {
    ...state,
    threads: state.threads.map((thread) =>
      thread.conversation === conversation && thread.loading ? change(thread) : thread,
    ),
  };
}

function replaceCall(thread: Thread, id: string, change: (call: Call) => Call): Thread {
  return { ...thread, calls: thread.calls.map((call) => (call.id === id ? change(call) : call)) };
}

/** The user sends `message`. One the agent refused before it stored it is on screen already. */
function sending(
  state: ChatState,
  { call, message, retry }: { call: string; message: string; retry: string | null },
): ChatState {
  return onActive(state, (thread) => {
    const retried = retry === null ? undefined : thread.failures.find((f) => f.call === retry);
    const shown = retried !== undefined && !retried.stored;
    return {
      ...thread,
      messages: shown ? thread.messages : [...thread.messages, { role: 'user', text: message }],
      calls: [...thread.calls, { id: call, message, stored: false, last: null }],
      failures: thread.failures.filter((failed) => failed !== retried),
    };
  });
}

/** A piece of the answer: it grows the message that the call is writing, the first one starts it. */
function delta(thread: Thread, call: Call, text: string): Thread {
  const own = call.last === null ? undefined : thread.messages[call.last];
  if (call.last !== null && own?.role === 'assistant') {
    return {
      ...thread,
      messages: thread.messages.map((message, index) =>
        index === call.last ? { role: 'assistant', text: message.text + text } : message,
      ),
    };
  }
  return {
    ...replaceCall(thread, call.id, (c) => ({ ...c, last: thread.messages.length })),
    messages: [...thread.messages, { role: 'assistant', text }],
  };
}

/** A tool call starts: its line goes after the messages so far, and the next text starts a new one. */
function tool(thread: Thread, call: Call, line: string): Thread {
  return {
    ...replaceCall(thread, call.id, (c) => ({ ...c, last: thread.messages.length })),
    messages: [...thread.messages, { role: 'tool', text: line }],
  };
}

/** The answer ends: whole, stopped by the user, or with the agent's reason. */
function ended(thread: Thread, call: Call, failure: Failure | null): Thread {
  return {
    ...thread,
    calls: thread.calls.filter((other) => other.id !== call.id),
    failures:
      failure === null
        ? thread.failures
        : [
            ...thread.failures,
            { call: call.id, failure, message: call.message, stored: call.stored },
          ],
  };
}

/** The reducer of the chat page: every change of what the window shows goes through it. */
export function chatReducer(state: ChatState, action: ChatAction): ChatState {
  switch (action.type) {
    case 'reloaded': {
      const known = new Set(action.conversations.map((entry) => entry.id));
      return keep(
        { ...state, notice: null },
        state.threads.filter(
          (thread) =>
            thread.conversation === '' || known.has(thread.conversation) || isAnswering(thread),
        ),
      );
    }
    case 'notice':
      return { ...state, notice: action.notice };
    case 'new-chat':
      return isBlank(activeThread(state))
        ? state
        : enter(state, blank(`chat-${String(state.made)}`));
    case 'open': {
      const kept = state.threads.find((thread) => thread.conversation === action.conversation);
      if (kept === undefined) {
        return enter(state, {
          ...blank(`chat-${String(state.made)}`),
          conversation: action.conversation,
          loading: true,
        });
      }
      // A thread whose read failed is read again.
      const reread = kept.loadError === null ? kept : { ...kept, loading: true, loadError: null };
      if (reread === kept && kept.key === state.active) {
        return state;
      }
      const others = kept.key === state.active ? state.threads : leave(state);
      return {
        ...state,
        threads: others.map((thread) => (thread.key === kept.key ? reread : thread)),
        active: kept.key,
      };
    }
    case 'opened':
      // A slow read of a conversation the user has left changes nothing: its thread is gone.
      return onLoading(state, action.conversation, (thread) => ({
        ...thread,
        messages: action.messages,
        loading: false,
      }));
    case 'reread':
      // A message sent since then is newer than this read, and so is its answer.
      return action.messages.length === 0
        ? state
        : {
            ...state,
            threads: state.threads.map((thread) =>
              thread.conversation === action.conversation &&
              thread.messages === action.shown &&
              canReread(thread) &&
              !sameMessages(thread.messages, action.messages)
                ? { ...thread, messages: action.messages }
                : thread,
            ),
          };
    case 'open-failed':
      return onLoading(state, action.conversation, (thread) => ({
        ...thread,
        loading: false,
        loadError: action.error,
      }));
    case 'deleted':
      return keep(
        state,
        state.threads.filter((thread) => thread.conversation !== action.conversation),
      );
    case 'deleted-all':
      return keep(state, []);
    case 'sending':
      return sending(state, action);
    case 'send-refused':
    case 'failed':
      return onCall(state, action.call, (thread, call) =>
        ended(thread, call, { kind: 'reason', reason: action.reason }),
      );
    case 'started':
      return onCall(state, action.call, (thread) =>
        replaceCall({ ...thread, conversation: action.conversation }, action.call, (call) => ({
          ...call,
          stored: true,
        })),
      );
    case 'delta':
      return onCall(state, action.call, (thread, call) => delta(thread, call, action.text));
    case 'tool':
      return onCall(state, action.call, (thread, call) => tool(thread, call, action.line));
    case 'done':
      return onCall(state, action.call, (thread, call) =>
        ended(thread, call, action.stopped ? { kind: 'stopped' } : null),
      );
  }
}

/** How long the window waits before it reads the list again after a read that failed. */
export const listRetryMs = 2000;

/** How often the window looks whether a paired phone changed the chats, while it is on screen. */
export const listLookMs = 5000;
