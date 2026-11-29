import { useCallback, useEffect, useReducer, useRef } from 'react';
import { deleteAll } from '../chat-protocol';
import type { ChatEvent, ConversationSummary } from '../chat-protocol';
import { deleteAllChats } from './chat-delete';
import {
  activeThread,
  answeringConversations,
  canSend,
  chatReducer,
  initialChatState,
  listRetryMs,
} from './chat-state';
import type { ChatState } from './chat-state';

export interface Chat {
  readonly state: ChatState;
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
  readonly reload: () => void;
}

/**
 * The chat's state and what it does with the agent. It lives above the pages, so answers go on
 * while the person is on another page; only the app closing ends them, and so do Stop, Delete all
 * and the unmount of the hook. Any number of answers run at once, each under a name of its own.
 */
export function useChat(agentRunning: boolean): Chat {
  const [state, dispatch] = useReducer(chatReducer, initialChatState);
  // What the callbacks below read when they run, so they stay the same function.
  const latest = useRef(state);
  latest.current = state;
  // The answers that have not ended. It is changed at once, where the state waits for a render.
  const live = useRef(new Set<string>());
  // Callers waiting for every answer to end.
  const idleWaiters = useRef<(() => void)[]>([]);
  // Whether a read of the list has worked since the window opened.
  const listed = useRef(false);

  /** Reads the list into the state; gives it, or `null` when it could not be read. */
  const refresh = useCallback(async (): Promise<readonly ConversationSummary[] | null> => {
    const result = await window.constructAgent.listConversations();
    if (!result.ok) {
      dispatch({ type: 'notice', notice: result.error });
      return null;
    }
    listed.current = true;
    dispatch({ type: 'listed', conversations: result.conversations });
    return result.conversations;
  }, []);

  // The agent may not be ready when the window opens: a read that fails is tried again until one
  // works, and the agent saying it is running is a reason to read at once.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const readUntilListed = (): void => {
      if (listed.current) {
        return;
      }
      void refresh().then((conversations) => {
        if (conversations === null && !stopped) {
          timer = setTimeout(readUntilListed, listRetryMs);
        }
      });
    };
    readUntilListed();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [refresh]);

  useEffect(() => {
    if (agentRunning && !listed.current) {
      void refresh();
    }
  }, [agentRunning, refresh]);

  /** The answer `call` is over: whoever waits for all of them to end is told when none is left. */
  const ended = useCallback((call: string): void => {
    live.current.delete(call);
    if (live.current.size === 0) {
      idleWaiters.current.splice(0).forEach((resolve) => resolve());
    }
  }, []);

  useEffect(() => {
    return window.constructAgent.onChatEvent((event: ChatEvent) => {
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

  useEffect(
    () => () => {
      void window.constructAgent.stopAllAnswers();
    },
    [],
  );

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
      void window.constructAgent
        .sendMessage({ call, conversation: thread.conversation, message })
        .then((result) => {
          if (!result.ok) {
            dispatch({ type: 'send-refused', call, reason: result.error });
            ended(call);
          }
        });
      return true;
    },
    [ended],
  );

  const open = useCallback((conversation: string) => {
    const kept = latest.current.threads.find((thread) => thread.conversation === conversation);
    dispatch({ type: 'open', conversation });
    // A thread that is held already has its messages; one that failed to read is read again.
    if (kept !== undefined && kept.loadError === null) {
      return;
    }
    void window.constructAgent.getConversation(conversation).then((result) => {
      dispatch(
        result.ok
          ? { type: 'opened', conversation, messages: result.messages }
          : { type: 'open-failed', conversation, error: result.error },
      );
    });
  }, []);

  const remove = useCallback(
    (which: string) => {
      // The agent does not delete a conversation that answers.
      if (answeringConversations(latest.current).has(which)) {
        return;
      }
      void window.constructAgent.deleteConversation(which).then((result) => {
        if (!result.ok) {
          dispatch({ type: 'notice', notice: result.error });
          return;
        }
        dispatch({ type: 'deleted', conversation: which });
        void refresh();
      });
    },
    [refresh],
  );

  return {
    state,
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
        void window.constructAgent.stopAnswer(call.id);
      }
    }, []),
    remove,
    removeAll: useCallback(async () => {
      const result = await deleteAllChats({
        running: () => live.current.size > 0,
        stopAndWait: (ms) =>
          new Promise<void>((resolve) => {
            const timer = setTimeout(resolve, ms);
            idleWaiters.current.push(() => {
              clearTimeout(timer);
              resolve();
            });
            void window.constructAgent.stopAllAnswers();
          }),
        remove: () => window.constructAgent.deleteConversation(deleteAll),
      });
      if (!result.ok) {
        return result.error;
      }
      dispatch({ type: 'deleted-all' });
      await refresh();
      return null;
    }, [refresh]),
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
