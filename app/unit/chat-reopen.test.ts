// @vitest-environment jsdom
import { act } from 'react';
import { expect, it, vi } from 'vitest';
import type { ChatEvent, ChatMessage, GetResult } from '../src/chat-protocol';
import { useChat } from '../src/ui/useChat';
import { mountHook } from './renderer-hook';

const asked: ChatMessage = { role: 'user', text: 'Plan the release day' };
const added: ChatMessage = { role: 'user', text: 'Added on the phone' };

/** The window with the conversation `c1` open; `saved` is what the agent holds of it. */
async function opened() {
  const agent: { saved: readonly ChatMessage[]; read: () => Promise<GetResult> } = {
    saved: [asked],
    read: async () => ({ ok: true, messages: agent.saved }),
  };
  const sent: string[] = [];
  let notify: (event: ChatEvent) => void = () => {};
  const getConversation = vi.fn(() => agent.read());
  const hook = mountHook(
    {
      listConversations: async () => ({ ok: true, conversations: [] }),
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
    () => useChat(false),
  );
  const open = () => act(async () => hook.current().open('c1'));
  const shown = () => hook.current().state.threads.find((t) => t.conversation === 'c1');
  await open();
  expect(shown()?.messages).toEqual([asked]);
  return { agent, getConversation, hook, notify: () => notify, open, sent, shown };
}

it('shows what the phone added when the open conversation is chosen again', async () => {
  const { agent, hook, open, shown } = await opened();
  agent.saved = [asked, added];
  await open();
  expect(shown()?.messages).toEqual([asked, added]);
  hook.unmount();
});

it('shows no loader and keeps the messages when the second read fails or finds nothing', async () => {
  const { agent, hook, open, shown } = await opened();
  let answer: (result: GetResult) => void = () => {};
  agent.read = () =>
    new Promise((resolve) => {
      answer = resolve;
    });
  await open();
  expect(shown()?.loading).toBe(false);
  await act(async () => answer({ ok: false, error: 'unreachable' }));
  expect(shown()).toMatchObject({ messages: [asked], loadError: null });
  await open();
  await act(async () => answer({ ok: true, messages: [] }));
  expect(shown()?.messages).toEqual([asked]);
  hook.unmount();
});

it('does not read a conversation again while it answers', async () => {
  const { getConversation, hook, open } = await opened();
  await act(async () => {
    hook.current().send('A question');
  });
  getConversation.mockClear();
  await open();
  expect(getConversation).not.toHaveBeenCalled();
  hook.unmount();
});

it('drops a second read that a new message overtook, also when its answer has ended', async () => {
  const { agent, hook, notify, open, sent, shown } = await opened();
  let answer: (result: GetResult) => void = () => {};
  agent.read = () =>
    new Promise((resolve) => {
      answer = resolve;
    });
  await open();
  await act(async () => {
    hook.current().send('A question');
  });
  const call = sent[0] ?? '';
  await act(async () => {
    notify()({ event: 'start', conversation: 'c1', call });
    notify()({ event: 'delta', conversation: 'c1', call, text: 'The answer' });
    notify()({ event: 'done', conversation: 'c1', call, stopped: false });
  });
  await act(async () => answer({ ok: true, messages: [asked] }));
  expect(shown()?.messages.map((message) => message.text)).toEqual([
    asked.text,
    'A question',
    'The answer',
  ]);
  hook.unmount();
});
