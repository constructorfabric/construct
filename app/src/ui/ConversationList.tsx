import { SidebarGroup, SidebarGroupContent, SidebarMenu, Text } from '@gears-frontx/ui-kit';
import { MessageCircle, Plus, Trash2 } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { ListRow } from './components/ListRow';
import { MenuItem } from './components/MenuItem';
import { activeThread, answeringConversations } from './chat-state';
import type { Chat } from './useChat';

/** New chat and the recent conversations, in the sidebar on every page. */
export function ConversationList({
  chat,
  onNewChat,
  onOpenChat,
}: {
  readonly chat: Chat;
  /** Called after "New chat" is chosen, so the chat shows. */
  readonly onNewChat: () => void;
  /** Called after a recent chat is chosen, so the chat shows. */
  readonly onOpenChat: () => void;
}): ReactNode {
  const { conversations, notice } = chat.state;
  const active = activeThread(chat.state).conversation;
  const answering = answeringConversations(chat.state);

  return (
    <SidebarGroup aria-label={t('ConversationList.Title')}>
      <SidebarGroupContent className={styles.conversations}>
        <SidebarMenu>
          <MenuItem
            id="chat-new"
            icon={<Plus aria-hidden />}
            label={t('ConversationList.New')}
            onSelect={() => {
              chat.newChat();
              onNewChat();
            }}
          />
        </SidebarMenu>
        <SidebarMenu id="chat-conversations">
          {conversations.map((conversation) => {
            const title =
              conversation.title === '' ? t('ConversationList.Untitled') : conversation.title;
            return (
              <ListRow
                key={conversation.id}
                icon={<MessageCircle aria-hidden />}
                title={title}
                active={conversation.id === active}
                // The agent does not delete a conversation while it answers.
                status={answering.has(conversation.id) ? t('ConversationList.Answering') : undefined}
                actionDisabled={answering.has(conversation.id)}
                action={{
                  label: t('ConversationList.Delete', { title }),
                  icon: <Trash2 aria-hidden />,
                  onSelect: () => {
                    chat.remove(conversation.id);
                  },
                }}
                onSelect={() => {
                  chat.open(conversation.id);
                  onOpenChat();
                }}
              />
            );
          })}
        </SidebarMenu>
        {notice === null ? null : (
          <Text id="chat-notice" tone="muted" role="alert" className={styles.notice}>
            {t('ConversationList.Notice', { reason: notice })}
          </Text>
        )}
      </SidebarGroupContent>
    </SidebarGroup>
  );
}
