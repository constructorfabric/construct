import { Button, InputGroup, InputGroupTextarea, Tooltip, TooltipContent, TooltipTrigger } from '@gears-frontx/ui-kit';
import { Maximize2, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './chat-dock.module.css';

/** How the chat stands in the window: the whole page area, a column beside a page, or not shown. */
export type ChatMode = 'page' | 'side' | 'closed';

/** Whether the window runs on a Mac, where the chat's key is ⌘J and elsewhere Ctrl+J. */
export const onMac = (): boolean => navigator.platform.includes('Mac');

const shortcutLabel = (): string => (onMac() ? '⌘J' : 'Ctrl+J');

/**
 * The place of the chat. It is always in the tree, so the chat is never mounted again and an answer
 * goes on whatever the person is doing; a closed chat is only hidden. A column has a head with the
 * button that closes it; as the page it has none, and the banner of the window sits above it.
 */
export function ChatDock({
  mode,
  edge = 'start',
  banner,
  title,
  onExpand,
  onClose,
  children,
}: {
  readonly mode: ChatMode;
  /** Which side of the page the column stands on: before it, or after it. */
  readonly edge?: 'start' | 'end';
  readonly banner: ReactNode;
  /** The name of the open chat, for the head of the column. */
  readonly title: string;
  /** Opens the chat as the page. */
  readonly onExpand: () => void;
  readonly onClose: () => void;
  readonly children: ReactNode;
}): ReactNode {
  const hint = t('ChatDock.Close', { shortcut: shortcutLabel() });
  const expandLabel = t('ChatDock.Expand');
  return (
    <section
      id="chat-dock"
      className={styles.dock}
      data-mode={mode}
      data-edge={edge}
      aria-label={t('ChatDock.Title')}
    >
      {mode === 'page' && banner ? <div className={styles.banner}>{banner}</div> : null}
      {mode === 'side' ? (
        <header className={styles.head}>
          <span className={styles.title}>{title === '' ? t('ConversationList.New') : title}</span>
          <div className={styles.actions}>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    id="chat-expand"
                    variant="ghost"
                    size="sm"
                    icon={<Maximize2 />}
                    aria-label={expandLabel}
                    onClick={onExpand}
                  />
                }
              />
              <TooltipContent side="bottom">{expandLabel}</TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    id="chat-close"
                    variant="ghost"
                    size="sm"
                    icon={<X />}
                    aria-label={t('ChatDock.CloseLabel')}
                    onClick={onClose}
                  />
                }
              />
              <TooltipContent side="bottom">{hint}</TooltipContent>
            </Tooltip>
          </div>
        </header>
      ) : null}
      {children}
    </section>
  );
}

/**
 * The "Ask Construct…" bar a closed chat leaves at the foot of the page. Reaching it, by a click or
 * the keyboard, opens the chat with the cursor in its box.
 */
export function AskBar({ onOpen }: { readonly onOpen: () => void }): ReactNode {
  return (
    <div id="ask-bar" className={styles.askBar}>
      <InputGroup className={styles.askField} onClick={onOpen}>
        <InputGroupTextarea
          rows={1}
          readOnly
          placeholder={t('AskBar.Placeholder')}
          aria-label={t('AskBar.Label')}
          title={`${t('AskBar.Label')} (${shortcutLabel()})`}
          onFocus={onOpen}
        />
      </InputGroup>
    </div>
  );
}
