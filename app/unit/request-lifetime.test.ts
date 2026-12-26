// @vitest-environment jsdom
import { useErasing } from '../src/ui/useErasing';
import { useSuggestions } from '../src/ui/useSuggestions';
import { createRendererClient } from '../src/ui/queries/client';
import { act } from 'react';
import { expect, it, vi } from 'vitest';
import type { NodeResult } from '../src/memory-protocol';
import type { ChatEvent } from '../src/chat-protocol';
import { useMemory } from '../src/ui/useMemory';
import { useChat } from '../src/ui/useChat';
import { deleteAllTiming } from '../src/ui/chat-delete';
import { mountHook } from './renderer-hook';

function cards() {
  const releases: (() => void)[] = [];
  const getMemoryNode = vi.fn(
    () =>
      new Promise<NodeResult>((resolve) => {
        releases.push(() => resolve({ ok: false, missing: true }));
      }),
  );
  const hook = mountHook(
    {
      getMemoryVersion: () => new Promise(() => {}),
      getMemoryNode,
      deleteMemoryFact: async () => ({ ok: true }),
    },
    useMemory,
  );
  const settled = vi.fn();
  const reads = Array.from({ length: 6 }, (_, i) =>
    hook.current().readNode(String(i)).then(settled),
  );
  expect(getMemoryNode).toHaveBeenCalledTimes(4);
  return { hook, releases, getMemoryNode, settled, reads };
}

it('settles waiting card reads when a deletion invalidates the profile', async () => {
  const { hook, releases, settled, reads } = cards();
  await act(async () => {
    await hook.current().remove('old', 'old');
  });
  releases.forEach((release) => release());
  await act(async () => {});
  expect(settled).toHaveBeenCalledTimes(6);
  await Promise.all(reads);
  hook.unmount();
});

it('does not start waiting cards when an active read finishes after unmount', async () => {
  const { hook, releases, getMemoryNode, settled } = cards();
  hook.unmount();
  releases.forEach((release) => release());
  await act(async () => {});
  expect(getMemoryNode).toHaveBeenCalledTimes(4);
  expect(settled).toHaveBeenCalledTimes(6);
});

async function chat(reject = false) {
  vi.useFakeTimers();
  let notify: (event: ChatEvent) => void;
  let id = '';
  const deleteConversation = vi.fn(async () => ({ ok: false as const, error: 'cannot delete' }));
  const stopAllAnswers = vi.fn(async () => {});
  const hook = mountHook(
    {
      listConversations: async () => ({ ok: true, conversations: [] }),
      onChatEvent: (listener) => {
        notify = listener;
        return () => {};
      },
      sendMessage: async ({ call }) => {
        id = call;
        if (reject) throw new Error('disconnected');
        return { ok: true };
      },
      deleteConversation,
      stopAllAnswers,
    },
    () => useChat(false),
  );
  await act(async () => {
    hook.current().send('message');
  });
  stopAllAnswers.mockClear();
  return {
    hook,
    deleteConversation,
    stopAllAnswers,
    end: () => notify({ event: 'done', conversation: 'test', call: id, stopped: true }),
  };
}

it('releases the live ID when send rejects', async () => {
  const { hook, stopAllAnswers } = await chat(true);
  expect(hook.current().state.threads[0]?.calls).toHaveLength(0);
  expect(hook.current().state.threads[0]?.failures).toHaveLength(1);
  await hook.current().removeAll();
  expect(stopAllAnswers).not.toHaveBeenCalled();
  hook.unmount();
});

it('drops timed-out delete waiters before a late terminal event', async () => {
  const { hook, end } = await chat();
  const timers = vi.spyOn(globalThis, 'setTimeout');
  const clear = vi.spyOn(globalThis, 'clearTimeout');
  for (let i = 0; i < 3; i++) {
    const deleting = hook.current().removeAll();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(deleteAllTiming.endWaitMs);
    });
    await deleting;
  }
  clear.mockClear();
  await act(async () => end());
  // Query may clear its own GC timeout when a terminal event refreshes the list.
  const waiters = timers.mock.calls.flatMap(([, delay], i) =>
    delay === deleteAllTiming.endWaitMs ? [timers.mock.results[i]?.value] : [],
  );
  expect(waiters).toHaveLength(3);
  for (const timer of waiters) expect(clear).not.toHaveBeenCalledWith(timer);
  hook.unmount();
});

it('abandons a pending delete when the workspace closes', async () => {
  const { hook, deleteConversation } = await chat();
  const deleting = hook.current().removeAll();
  hook.unmount();
  await vi.advanceTimersByTimeAsync(deleteAllTiming.endWaitMs);
  await deleting;
  expect(deleteConversation).not.toHaveBeenCalled();
});

it('a fresh detail supersedes its queued card without starting the obsolete read', async () => {
  const { hook, releases, getMemoryNode } = cards();
  const detail = hook.current().readNode('4', true);
  expect(getMemoryNode).toHaveBeenCalledTimes(5);
  releases.forEach((release) => release());
  await detail;
  await act(async () => {});
  expect(getMemoryNode).toHaveBeenCalledTimes(6);
  hook.unmount();
  releases.forEach((release) => release());
});

it('forgets local and cached content only after confirmed erasure, even if the list fails', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const key = ['memory', 'test', 'categories'];
  client.setQueryData(key, 'private');
  let refused = true;
  let erasing = false;
  const hook = mountHook(
    {
      getErasing: async () => ({ ok: true, erasing }),
      eraseEverything: async () =>
        refused ? { ok: false, error: 'refused' } : { ok: true, running: false },
      listConversations: async () => ({ ok: false, error: 'cannot read' }),
      onChatEvent: () => () => {},
      stopAllAnswers: async () => {},
      sendMessage: async () => ({ ok: true }),
      getSuggestions: async () => ({ ok: true, suggestions: [] }),
    },
    () => {
      const chat = useChat(false);
      const suggestions = useSuggestions({ owner: 1, replaced: null, asking: true });
      const erase = useErasing(chat.reload, () => {
        chat.clear();
        suggestions.clear();
      });
      return { chat, suggestions, erase };
    },
    client,
  );
  const tick = (ms: number) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });
  await tick(10);
  act(() => {
    hook.current().chat.send('private');
    hook.current().suggestions.setDraft('id', 'private');
  });
  await act(async () => hook.current().erase.start());
  await tick(10);
  expect(hook.current().erase.state.kind).toBe('failed');
  expect(hook.current().suggestions.drafts.id).toBe('private');
  refused = false;
  erasing = true;
  await act(async () => hook.current().erase.start());
  await tick(10);
  expect(hook.current().erase.state.kind).toBe('waiting');
  expect(client.getQueryData(key)).toBe('private');
  erasing = false;
  await tick(1100);
  expect(hook.current().erase.state.kind).toBe('done');
  expect(client.getQueryData(key)).toBeUndefined();
  expect(hook.current().suggestions.drafts).toEqual({});
  expect(JSON.stringify(hook.current().chat.state)).not.toContain('private');
  hook.unmount();
  client.clear();
});
