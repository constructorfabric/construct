import {
  Button,
  InputGroup,
  InputGroupTextarea,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@gears-frontx/ui-kit';
import { MessageSquare, Maximize2, X } from 'lucide-react';
import { useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent, PointerEvent, ReactNode } from 'react';
import { t } from '../translation';
import { MAX_DOCK_WIDTH, MIN_DOCK_WIDTH, clampDockWidth } from './chat-dock-prefs';
import styles from './chat-dock.module.css';

/** How the chat stands in the window: the whole page area, a column right of a page, or not shown. */
export type ChatMode = 'page' | 'side' | 'closed';

/** Whether the window runs on a Mac, where the chat's key is ⌘J and elsewhere Ctrl+J. */
export const onMac = (): boolean => navigator.platform.includes('Mac');

const shortcutLabel = (): string => (onMac() ? '⌘J' : 'Ctrl+J');

/** How far a key moves the edge of the column, in pixels. */
const GRIP_STEP = 24;

/**
 * The place of the chat. It is always in the tree, so the chat is never mounted again and an answer
 * goes on whatever the person is doing; a closed chat is only hidden. A column stands on the right
 * of every page, with a head that has the buttons that open it as a page and close it, and an edge
 * that is dragged (or moved with the arrow keys) to the width the person wants; as the page it has
 * neither, and the banner of the window sits above it.
 */
export function ChatDock({
  mode,
  width,
  banner,
  title,
  onExpand,
  onClose,
  onResize,
  children,
}: {
  readonly mode: ChatMode;
  /** The width in pixels the person chose for the column, or `null` for the default. */
  readonly width: number | null;
  readonly banner: ReactNode;
  /** The name of the open chat, for the head of the column. */
  readonly title: string;
  /** Opens the chat as the page. */
  readonly onExpand: () => void;
  readonly onClose: () => void;
  /** The person moved the edge of the column: the width it should have now. */
  readonly onResize: (width: number) => void;
  readonly children: ReactNode;
}): ReactNode {
  const dock = useRef<HTMLElement>(null);
  // The width a reader of the edge is told: measured when the edge takes focus, and what it was moved to after that.
  const [shown, setShown] = useState<number | null>(null);
  /** The room of the column and the page together: the area the column stands in. */
  const area = (): number => dock.current?.parentElement?.getBoundingClientRect().width ?? 0;
  const current = (): number => dock.current?.getBoundingClientRect().width ?? 0;
  const resize = (wanted: number): void => {
    const width = clampDockWidth(wanted, area());
    setShown(width);
    onResize(width);
  };
  const drag = (event: PointerEvent<HTMLDivElement>): void => {
    // `buttons` is 1 only while the edge is held, so a button let go over a web page, which does not tell this window, ends it.
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) {
      return;
    }
    if (event.buttons !== 1) {
      event.currentTarget.releasePointerCapture(event.pointerId);
      return;
    }
    const edge = dock.current?.parentElement?.getBoundingClientRect().right ?? window.innerWidth;
    resize(edge - event.clientX);
  };
  const nudge = (event: KeyboardEvent<HTMLDivElement>): void => {
    const step =
      event.key === 'ArrowLeft' ? GRIP_STEP : event.key === 'ArrowRight' ? -GRIP_STEP : 0;
    if (step !== 0) {
      event.preventDefault();
      resize(current() + step);
    }
  };
  const hint = t('ChatDock.Close', { shortcut: shortcutLabel() });
  const expandLabel = t('ChatDock.Expand');
  return (
    <section
      ref={dock}
      id="chat-dock"
      className={styles.dock}
      data-mode={mode}
      style={
        width === null ? undefined : ({ '--chat-width': `${String(width)}px` } as CSSProperties)
      }
      aria-label={t('ChatDock.Title')}
    >
      {mode === 'page' && banner ? <div className={styles.banner}>{banner}</div> : null}
      {mode === 'side' ? (
        <div
          id="chat-resize"
          className={styles.grip}
          role="separator"
          aria-orientation="vertical"
          aria-label={t('ChatDock.Resize')}
          aria-valuemin={MIN_DOCK_WIDTH}
          aria-valuemax={MAX_DOCK_WIDTH}
          aria-valuenow={shown ?? undefined}
          tabIndex={0}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
          }}
          onPointerMove={drag}
          onFocus={() => {
            setShown(Math.round(current()));
          }}
          onKeyDown={nudge}
        />
      ) : null}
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

/**
 * What a closed chat leaves on a page that draws a web page over the window, where the "Ask
 * Construct" bar would be under it: a narrow strip on the right, outside the page, with a button
 * that opens the chat again.
 */
export function ChatTab({ onOpen }: { readonly onOpen: () => void }): ReactNode {
  const label = t('ChatDock.Open', { shortcut: shortcutLabel() });
  return (
    <div id="chat-tab" className={styles.tab}>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              id="chat-open"
              variant="ghost"
              size="sm"
              icon={<MessageSquare />}
              aria-label={label}
              onClick={onOpen}
            />
          }
        />
        <TooltipContent side="bottom">{label}</TooltipContent>
      </Tooltip>
    </div>
  );
}
