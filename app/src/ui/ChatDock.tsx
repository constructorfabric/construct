import { Button, InputGroup, InputGroupTextarea, Tooltip, TooltipContent, TooltipTrigger } from '@gears-frontx/ui-kit';
import { PanelLeftClose } from 'lucide-react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './chat-dock.module.css';

/** How the chat stands in the window: the whole page area, a column left of a page, or not shown. */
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
  banner,
  onClose,
  children,
}: {
  readonly mode: ChatMode;
  readonly banner: ReactNode;
  readonly onClose: () => void;
  readonly children: ReactNode;
}): ReactNode {
  const label = t('ChatDock.Close', { shortcut: shortcutLabel() });
  return (
    <section
      id="chat-dock"
      className={styles.dock}
      data-mode={mode}
      aria-label={t('ChatDock.Title')}
    >
      {mode === 'page' && banner ? <div className={styles.banner}>{banner}</div> : null}
      {mode === 'side' ? (
        <header className={styles.head}>
          <span className={styles.title}>{t('ChatDock.Title')}</span>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  id="chat-close"
                  variant="ghost"
                  size="sm"
                  icon={<PanelLeftClose />}
                  aria-label={label}
                  onClick={onClose}
                />
              }
            />
            <TooltipContent side="bottom">{label}</TooltipContent>
          </Tooltip>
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
