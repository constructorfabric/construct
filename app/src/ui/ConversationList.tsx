import {
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarMenu,
  Text,
} from '@gears-frontx/ui-kit';
import { MessageCircle, Trash2 } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { ListRow } from './components/ListRow';
import { activeThread, answeringConversations } from './chat-state';
import type { Chat } from './useChat';

/** How many recent conversations show before "Show more". */
const recentCount = 5;

/** The recent conversations, in the sidebar on every page; New chat is above the pages. */
export function ConversationList({
  chat,
  onOpenChat,
}: {
  readonly chat: Chat;
  /** Called after a recent chat is chosen, so the chat shows. */
  readonly onOpenChat: () => void;
}): ReactNode {
  const { conversations, notice } = chat.state;
  const active = activeThread(chat.state).conversation;
  const answering = answeringConversations(chat.state);
  const [showAll, setShowAll] = useState(false);
  // The open conversation and the ones that answer stay in the list when it is cut.
  const shown = showAll
    ? conversations
    : conversations.filter(
        (conversation, index) =>
          index < recentCount || conversation.id === active || answering.has(conversation.id),
      );

  if (conversations.length === 0 && notice === null) {
    return null;
  }

  return (
    <SidebarGroup aria-label={t('ConversationList.Title')}>
      <SidebarGroupContent className={styles.conversations}>
        <SidebarGroupLabel className={styles.recents}>{t('ConversationList.Recents')}</SidebarGroupLabel>
        <SidebarMenu id="chat-conversations">
          {shown.map((conversation) => {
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
        {conversations.length > shown.length || showAll ? (
          <button
            id="chat-show-more"
            type="button"
            className={styles.showMore}
            aria-expanded={showAll}
            onClick={() => {
              setShowAll(!showAll);
            }}
          >
            {t(showAll ? 'ConversationList.ShowLess' : 'ConversationList.ShowMore')}
          </button>
        ) : null}
        {notice === null ? null : (
          <Text id="chat-notice" tone="muted" role="alert" className={styles.notice}>
            {t('ConversationList.Notice', { reason: notice })}
          </Text>
        )}
      </SidebarGroupContent>
    </SidebarGroup>
  );
}
