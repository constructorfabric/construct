import { createContext, useContext, useMemo, useState, type ReactNode } from 'react';
import { activeThread, answeringConversations } from './chat-state';
import { useChat, type Chat } from './useChat';

export type ChatNavigation = Pick<
  Chat,
  'open' | 'newChat' | 'remove' | 'removeAll' | 'reload' | 'clear'
> & {
  readonly conversations: Chat['state']['conversations'];
  readonly notice: string | null;
  readonly active: string;
  readonly activeKey: string;
  readonly answering: ReadonlySet<string>;
};

const Navigation = createContext<ChatNavigation | null>(null);
const Detail = createContext<Chat | null>(null);

export function useChatNavigation() {
  const navigation = useContext(Navigation);
  if (!navigation) throw new Error('Missing ChatProvider');
  return navigation;
}

export function useChatDetail() {
  const chat = useContext(Detail);
  if (!chat) throw new Error('Missing ChatProvider');
  return chat;
}

/** The stream stays alive while the user changes pages. Only chat consumes token updates. */
export function ChatProvider({
  running,
  children,
}: {
  readonly running: boolean;
  readonly children: ReactNode;
}) {
  const chat = useChat(running);
  const { state, open, newChat, remove, removeAll, reload, clear } = chat;
  const { conversations, notice, active: activeKey } = state;
  const active = activeThread(state).conversation;
  const next = answeringConversations(state);
  const [answering, setAnswering] = useState(next);
  if (next.size !== answering.size || [...next].some((id) => !answering.has(id)))
    setAnswering(next);
  const navigation = useMemo(
    () => ({
      conversations,
      notice,
      active,
      activeKey,
      answering,
      open,
      newChat,
      remove,
      removeAll,
      reload,
      clear,
    }),
    [
      conversations,
      notice,
      active,
      activeKey,
      answering,
      open,
      newChat,
      remove,
      removeAll,
      reload,
      clear,
    ],
  );
  return (
    <Navigation.Provider value={navigation}>
      <Detail.Provider value={chat}>{children}</Detail.Provider>
    </Navigation.Provider>
  );
}
