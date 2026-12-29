// @vitest-environment jsdom
import { act } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { ChatEvent, ChatMessage, ConversationSummary } from '../src/chat-protocol';
import { listLookMs } from '../src/ui/chat-state';
import { useChat } from '../src/ui/useChat';
import { mountHook } from './renderer-hook';

const asked: ChatMessage = { role: 'user', text: 'Plan the release day' };
const added: ChatMessage = { role: 'user', text: 'Added on the phone' };

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

/** The window with the conversation `c1` open, over an agent that a paired phone writes to. */
async function opened() {
  const chats = new Map<string, { time: string; messages: readonly ChatMessage[] }>([
    ['c1', { time: '1', messages: [asked] }],
  ]);
  const sent: string[] = [];
  const agent = { up: true };
  let notify: (event: ChatEvent) => void = () => {};
  const getConversation = vi.fn(async (id: string) => {
    const chat = chats.get(id);
    return chat
      ? { ok: true as const, messages: [...chat.messages] }
      : { ok: false as const, error: 'unknown conversation' };
  });
  const listConversations = vi.fn(async () => {
    if (!agent.up) return { ok: false as const, error: 'unreachable' };
    const conversations: ConversationSummary[] = [...chats].map(([id, { time, messages }]) => ({
      id,
      time,
      title: messages[0]?.text ?? '',
    }));
    return { ok: true as const, conversations };
  });
  const hook = mountHook(
    {
      listConversations,
      getConversation,
      onChatEvent: (listener) => {
        notify = listener;
        return () => {};
      },
      sendMessage: async ({ call }) => {
        sent.push(call);
        return { ok: true };
      },
      stopAllAnswers: async () => {},
    },
    () => useChat(true),
  );
  await tick(10);
  await act(async () => hook.current().open('c1'));
  await tick(listLookMs + 10);
  const shown = () => hook.current().state.threads.find((t) => t.conversation === 'c1');
  expect(shown()?.messages).toEqual([asked]);
  getConversation.mockClear();
  return { agent, chats, getConversation, hook, notify: () => notify, sent, shown };
}

it('shows what the phone adds to the conversation that is open', async () => {
  const { chats, hook, shown } = await opened();
  chats.set('c1', { time: '2', messages: [asked, added] });
  await tick(listLookMs + 10);
  expect(shown()?.messages).toEqual([asked, added]);
  hook.unmount();
});

it('lists a chat that began on the phone', async () => {
  const { chats, hook } = await opened();
  chats.set('c2', { time: '2', messages: [added] });
  await tick(listLookMs + 10);
  expect(hook.current().state.conversations.map(({ id }) => id)).toEqual(['c1', 'c2']);
  hook.unmount();
});

it('closes the open conversation when the phone deleted it', async () => {
  const { chats, hook, shown } = await opened();
  chats.delete('c1');
  await tick(listLookMs + 10);
  expect(shown()).toBeUndefined();
  expect(hook.current().state.conversations).toEqual([]);
  hook.unmount();
});

it('reads no conversation and keeps the thread as it is while nothing changes', async () => {
  const { getConversation, hook, shown } = await opened();
  const before = shown()?.messages;
  await tick(4 * listLookMs);
  expect(getConversation).not.toHaveBeenCalled();
  expect(shown()?.messages).toBe(before);
  hook.unmount();
});

it('leaves a conversation alone while it answers and catches up when the answer has ended', async () => {
  const { chats, hook, notify, sent, shown } = await opened();
  await act(async () => {
    hook.current().send('A question');
  });
  const call = sent[0] ?? '';
  await act(async () => {
    notify()({ event: 'start', conversation: 'c1', call });
    notify()({ event: 'delta', conversation: 'c1', call, text: 'The an' });
  });
  const question: ChatMessage = { role: 'user', text: 'A question' };
  chats.set('c1', { time: '2', messages: [asked, added, question] });
  await tick(2 * listLookMs);
  expect(shown()?.messages.at(-1)?.text).toBe('The an');

  const answer: ChatMessage = { role: 'assistant', text: 'The answer' };
  chats.set('c1', { time: '3', messages: [asked, added, question, answer] });
  await act(async () => {
    notify()({ event: 'delta', conversation: 'c1', call, text: 'swer' });
    notify()({ event: 'done', conversation: 'c1', call, stopped: false });
  });
  await tick(listLookMs + 10);
  expect(shown()?.messages).toEqual([asked, added, question, answer]);
  hook.unmount();
});

it('says nothing when a look misses the agent, and goes on when it is back', async () => {
  const { agent, chats, hook, shown } = await opened();
  agent.up = false;
  await tick(2 * listLookMs);
  expect(hook.current().state.notice).toBeNull();
  expect(hook.current().state.conversations).toHaveLength(1);
  agent.up = true;
  chats.set('c1', { time: '2', messages: [asked, added] });
  await tick(listLookMs + 10);
  expect(shown()?.messages).toEqual([asked, added]);
  hook.unmount();
});

it('looks again when the thread changed while the conversation was read', async () => {
  const { chats, getConversation, hook, shown } = await opened();
  const late: ChatMessage = { role: 'assistant', text: 'Answered on the phone' };
  chats.set('c1', { time: '3', messages: [asked, added, late] });
  // The person chooses the conversation during the look, and that read has less than the look has.
  let finish = () => {};
  getConversation.mockImplementationOnce(async () => {
    await new Promise<void>((done) => (finish = done));
    return { ok: true, messages: [asked, added, late] };
  });
  await tick(listLookMs + 10);
  getConversation.mockResolvedValueOnce({ ok: true, messages: [asked, added] });
  await act(async () => hook.current().open('c1'));
  await tick(10);
  expect(shown()?.messages).toEqual([asked, added]);
  await act(async () => finish());
  await tick(listLookMs + 10);
  await tick(listLookMs + 10);
  expect(shown()?.messages).toEqual([asked, added, late]);
  hook.unmount();
});
