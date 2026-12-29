import { events, reads, unavailable } from './queries/bridge';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { currentClient } from './queries/client';
import { useShownError } from './queries/failure';
import { useCommands } from './queries/commands';
import { useCallback, useEffect, useReducer, useRef } from 'react';
import { deleteAll } from '../chat-protocol';
import type { ChatEvent, ChatMessage, ConversationSummary } from '../chat-protocol';
import { deleteAllChats } from './chat-delete';
import {
  activeThread,
  answeringConversations,
  canReread,
  canSend,
  chatReducer,
  initialChatState,
  listLookMs,
  listRetryMs,
} from './chat-state';
import type { ChatState } from './chat-state';

const emptyList: readonly ConversationSummary[] = [];

function sameList(
  held: readonly ConversationSummary[] | undefined,
  now: readonly ConversationSummary[],
): boolean {
  return JSON.stringify(held) === JSON.stringify(now);
}

export interface Chat {
  readonly state: ChatState & { readonly conversations: readonly ConversationSummary[] };
  readonly newChat: () => void;
  readonly open: (conversation: string) => void;
  /** Whether the message went out: not while the open conversation is being read. */
  readonly send: (message: string) => boolean;
  /** Sends again the message of the answer `call` that failed or was stopped. */
  readonly retry: (call: string) => void;
  /** Stops the answers of the open conversation. */
  readonly stop: () => void;
  readonly remove: (conversation: string) => void;
  /** Deletes every conversation; resolves with the agent's reason when it could not. */
  readonly removeAll: () => Promise<string | null>;
  /** Shows what the agent holds now: the list, and a new chat when the open one is gone. */
  readonly clear: () => void;
  readonly reload: () => void;
}

/**
 * The chat's state and what it does with the agent. It lives above the pages, so answers go on
 * while the person is on another page; only the app closing ends them, and so do Stop, Delete all
 * and the unmount of the hook. Any number of answers run at once, each under a name of its own.
 */
export function useChat(agentRunning: boolean): Chat {
  const commands = useCommands();
  const [state, dispatch] = useReducer(chatReducer, initialChatState);
  // What the callbacks below read when they run, so they stay the same function.
  const latest = useRef(state);
  latest.current = state;
  // The answers that have not ended. It is changed at once, where the state waits for a render.
  const live = useRef(new Set<string>());
  // Callers waiting for every answer to end.
  const idleWaiters = useRef(new Set<() => void>());
  const closed = useRef(false);
  const client = useQueryClient();
  const list = useQuery({
    queryKey: ['chat', 'list'],
    queryFn: async () => {
      const result = await reads()
        .listConversations()
        .catch(() => unavailable);
      if (!result.ok) throw new Error(result.error);
      return result.conversations;
    },
    refetchInterval: (query) => (query.state.data === undefined ? listRetryMs : false),
    gcTime: 0,
  });
  const { data: conversations, refetch } = list;
  const error = useShownError(list);
  // An event may arrive after the agent built a snapshot but before it reached this window.
  // Each refresh cancels the one before, which then answers with the newer list, not the old one.
  const newest = useRef<Promise<readonly ConversationSummary[] | null>>(null);
  const refresh = useCallback(() => {
    const read = async (): Promise<readonly ConversationSummary[] | null> => {
      if (closed.current || !currentClient(client)) return null;
      await client.cancelQueries({ queryKey: ['chat', 'list'] });
      if (closed.current || !currentClient(client)) return null;
      const result = await refetch({ cancelRefetch: false });
      if (newest.current !== mine) return newest.current;
      if (result.isError || closed.current) return null;
      dispatch({ type: 'notice', notice: null });
      return result.data ?? null;
    };
    const mine = read();
    newest.current = mine;
    return mine;
  }, [client, refetch]);
  // A read started before the agent ran may still fail, so this one replaces it, not joins it.
  useEffect(() => {
    if (agentRunning && !conversations) void refresh();
  }, [agentRunning, conversations, refresh]);

  // The last look that read the open conversation: the time of its last message, and what the thread
  // may hold after it. A thread that holds anything else changed during the read: it is read again.
  const lastRead = useRef<{ time: string; held: readonly (readonly ChatMessage[])[] }>({
    time: '',
    held: [],
  });
  /**
   * A paired phone changes the chats too, and the agent does not tell the window. So while the
   * window is on screen it looks at the list, reads it again only when it changed, and reads the
   * open conversation again when that has a newer message. A look that fails says nothing.
   */
  useQuery({
    queryKey: ['chat', 'look'],
    enabled: agentRunning && conversations !== undefined,
    initialData: null,
    staleTime: listLookMs,
    refetchInterval: listLookMs,
    refetchOnWindowFocus: true,
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const look = await reads()
        .listConversations()
        .catch(() => unavailable);
      if (!look.ok || signal.aborted) return null;
      let now = look.conversations;
      if (!sameList(client.getQueryData(['chat', 'list']), now)) {
        const next = await refresh();
        if (next === null || signal.aborted) return null;
        dispatch({ type: 'reloaded', conversations: next });
        now = next;
      }
      const thread = activeThread(latest.current);
      const { conversation, messages: shown } = thread;
      const time = now.find((entry) => entry.id === conversation)?.time;
      const known = lastRead.current.time === time && lastRead.current.held.includes(shown);
      if (time === undefined || known || !canReread(thread)) return null;
      const result = await reads()
        .getConversation(conversation)
        .catch(() => unavailable);
      if (!result.ok || signal.aborted) return null;
      dispatch({ type: 'reread', conversation, shown, messages: result.messages });
      lastRead.current = { time, held: [shown, result.messages] };
      return null;
    },
  });

  /** The answer `call` is over: whoever waits for all of them to end is told when none is left. */
  const ended = useCallback((call: string): void => {
    live.current.delete(call);
    if (live.current.size === 0) {
      idleWaiters.current.forEach((finish) => finish());
    }
  }, []);

  useEffect(() => {
    return events().onChatEvent((event: ChatEvent) => {
      switch (event.event) {
        case 'start':
          dispatch({ type: 'started', call: event.call, conversation: event.conversation });
          // The conversation is stored now: it joins the list while it answers.
          void refresh();
          break;
        case 'delta':
          dispatch({ type: 'delta', call: event.call, text: event.text });
          break;
        case 'tool':
          dispatch({ type: 'tool', call: event.call, line: event.line });
          break;
        case 'done':
          dispatch({ type: 'done', call: event.call, stopped: event.stopped });
          ended(event.call);
          void refresh();
          break;
        case 'error':
          dispatch({ type: 'failed', call: event.call, reason: event.reason });
          ended(event.call);
          void refresh();
          break;
      }
    });
  }, [refresh, ended]);

  useEffect(() => {
    closed.current = false;
    return () => {
      closed.current = true;
      idleWaiters.current.forEach((finish) => finish());
      live.current.clear();
      // Main also stops the streams on lock or renderer loss.
      void commands.stopAllAnswers().catch(() => undefined);
    };
  }, [commands]);

  /** Sends `message` in the open thread; `retry` is the failed call whose message it is again. */
  const submit = useCallback(
    (message: string, retry: string | null): boolean => {
      const thread = activeThread(latest.current);
      if (!canSend(thread) || message.trim() === '') {
        return false;
      }
      const call = crypto.randomUUID();
      live.current.add(call);
      dispatch({ type: 'sending', call, message, retry });
      void commands
        .sendMessage({ call, conversation: thread.conversation, message })
        .catch(() => ({ ok: false as const, error: 'unreachable' }))
        .then((result) => {
          if (!result.ok) {
            dispatch({ type: 'send-refused', call, reason: result.error });
            ended(call);
          }
        });
      return true;
    },
    [commands, ended],
  );

  const open = useCallback(
    (conversation: string) => {
      const kept = latest.current.threads.find((thread) => thread.conversation === conversation);
      dispatch({ type: 'open', conversation });
      // A thread that is held shows its messages at once. It is read again behind them, because a
      // paired phone may have gone on in it.
      const reread = kept !== undefined && kept.loadError === null;
      if (reread && !canReread(kept)) {
        return;
      }
      void client
        .fetchQuery({
          queryKey: ['chat', 'thread', conversation],
          queryFn: () => reads().getConversation(conversation),
          gcTime: 0,
        })
        .catch(() => unavailable)
        .then((result) => {
          if (reread) {
            if (result.ok) {
              const { messages } = result;
              dispatch({ type: 'reread', conversation, shown: kept.messages, messages });
            }
            return;
          }
          dispatch(
            result.ok
              ? { type: 'opened', conversation, messages: result.messages }
              : { type: 'open-failed', conversation, error: result.error },
          );
        });
    },
    [client],
  );

  const remove = useCallback(
    (which: string) => {
      // The agent does not delete a conversation that answers.
      if (answeringConversations(latest.current).has(which)) {
        return;
      }
      void commands.deleteConversation(which).then((result) => {
        if (!result.ok) {
          dispatch({ type: 'notice', notice: result.error });
          return;
        }
        dispatch({ type: 'deleted', conversation: which });
        void refresh();
      });
    },
    [commands, refresh],
  );

  return {
    state: {
      ...state,
      conversations: conversations ?? emptyList,
      notice: state.notice ?? error?.message ?? null,
    },
    newChat: useCallback(() => {
      dispatch({ type: 'new-chat' });
    }, []),
    open,
    send: useCallback((message: string) => submit(message, null), [submit]),
    retry: useCallback(
      (call: string) => {
        const failed = activeThread(latest.current).failures.find((entry) => entry.call === call);
        if (failed !== undefined) {
          submit(failed.message, call);
        }
      },
      [submit],
    ),
    stop: useCallback(() => {
      const { calls } = activeThread(latest.current);
      // The agent stops by conversation: one call stops the answers of all of its conversation. A
      // new chat that has no conversation yet has one answer.
      for (const call of calls.slice(0, 1)) {
        void commands.stopAnswer(call.id);
      }
    }, [commands]),
    remove,
    removeAll: useCallback(async () => {
      const result = await deleteAllChats({
        running: () => live.current.size > 0,
        stopAndWait: (ms) =>
          new Promise<void>((resolve) => {
            const finish = (): void => {
              idleWaiters.current.delete(finish);
              clearTimeout(timer);
              resolve();
            };
            const timer = setTimeout(finish, ms);
            idleWaiters.current.add(finish);
            void commands.stopAllAnswers().catch(finish);
          }),
        remove: async () => {
          if (closed.current) return { ok: false, error: 'unreachable' };
          return commands
            .deleteConversation(deleteAll)
            .catch(() => ({ ok: false as const, error: 'unreachable' }));
        },
      });
      if (!result.ok) {
        return result.error;
      }
      if (closed.current) return null;
      dispatch({ type: 'deleted-all' });
      await refresh();
      return null;
    }, [commands, refresh]),
    clear: useCallback(() => {
      live.current.clear();
      idleWaiters.current.forEach((finish) => finish());
      dispatch({ type: 'deleted-all' });
    }, []),
    reload: useCallback(() => {
      void refresh().then((conversations) => {
        // The open conversation stays unless the agent no longer has it.
        if (conversations !== null) {
          dispatch({ type: 'reloaded', conversations });
        }
      });
    }, [refresh]),
  };
}
