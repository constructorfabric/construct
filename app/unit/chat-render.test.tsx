// @vitest-environment jsdom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { QueryClientProvider } from '@tanstack/react-query';
import { expect, it, vi } from 'vitest';
import type { ChatEvent } from '../src/chat-protocol';
import { activeThread } from '../src/ui/chat-state';
import { ChatProvider, useChatNavigation, useChatDetail } from '../src/ui/ChatProvider';
import { createRendererClient } from '../src/ui/queries/client';

it('renders streamed text without committing the rest of the workspace', async () => {
  const client = createRendererClient();
  let call = '';
  let notify!: (value: ChatEvent) => void;
  const listConversations = vi.fn(async () => ({ ok: true, conversations: [] }));
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('constructAgent', {
    listConversations,
    onChatEvent: (receive: typeof notify) => {
      notify = receive;
      return () => {};
    },
    stopAllAnswers: async () => {},
    sendMessage: async (input: { call: string }) => {
      call = input.call;
      return { ok: true };
    },
  });
  const el = document.createElement('div');
  const root = createRoot(el);
  let send!: (text: string) => boolean;
  const render = vi.fn();
  function Detail() {
    const chat = useChatDetail();
    send = chat.send;
    return <span>{activeThread(chat.state).messages.at(-1)?.text}</span>;
  }
  function Workspace() {
    const sidebar = useChatNavigation();
    render(sidebar.active);
    return <Detail />;
  }
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <ChatProvider running>
            <Workspace />
          </ChatProvider>
        </QueryClientProvider>,
      ),
    );
    await act(async () => {
      send('message');
    });
    const conversation = 'fixture';
    await act(async () => notify({ call, event: 'start', conversation }));
    expect(render).toHaveBeenLastCalledWith(conversation);
    render.mockClear();
    listConversations.mockClear();
    for (const text of ['First', ' second', ' third'])
      await act(async () => notify({ call, event: 'delta', text, conversation }));
    expect(el.textContent).toContain('First second third');
    expect(render).not.toHaveBeenCalled();
    expect(listConversations).not.toHaveBeenCalled();
  } finally {
    act(() => root.unmount());
    client.clear();
    vi.unstubAllGlobals();
  }
});
