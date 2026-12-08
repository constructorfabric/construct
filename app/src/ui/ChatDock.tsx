import {
  Button,
  InputGroup,
  InputGroupTextarea,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@gears-frontx/ui-kit';
import { MessageSquare, Maximize2, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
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
 * How long a held edge may rest before the width is given to the app. A button let go over a web
 * page, which is drawn over the window and does not tell it, then still ends with the width kept.
 */
const GRIP_REST_MS = 400;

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
  // The width a reader of the edge is told: the one the column has when the edge takes focus, and
  // after each move. The stored width may be cut by the room of the page, so it is measured.
  const [shown, setShown] = useState<number | null>(null);
  // The width the edge was dragged to and the app has not been told: while it is held, only the
  // column's own style follows the pointer, so nothing else is drawn again, or written down.
  const dragged = useRef<number | null>(null);
  const rest = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // The latest `onResize`: a width given after a rest or a change of mode is not the render's of the move.
  const resizeTo = useRef(onResize);
  resizeTo.current = onResize;
  const current = (): number => dock.current?.getBoundingClientRect().width ?? 0;
  const measure = (): void => {
    setShown(Math.round(current()));
  };
  const commit = (width: number): void => {
    resizeTo.current(width);
    // The column has its new width once the app has drawn it.
    requestAnimationFrame(measure);
  };
  /** Tells the app where the edge was let go, or has rested. */
  const drop = (): void => {
    clearTimeout(rest.current);
    const width = dragged.current;
    dragged.current = null;
    if (width !== null) {
      commit(width);
    }
  };
  // An edge that goes with the column (the chat became the page, or closed) while it is held has
  // no more events to tell: its width is given now, so the style it left is not the only place it is.
  useEffect(() => {
    if (mode !== 'side') {
      clearTimeout(rest.current);
      const width = dragged.current;
      dragged.current = null;
      if (width !== null) {
        resizeTo.current(width);
      }
    }
  }, [mode]);
  const drag = (event: PointerEvent<HTMLDivElement>): void => {
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) {
      return;
    }
    // `buttons` is 1 only while the edge is held, so a button let go over a web page, which does
    // not tell this window, ends the drag.
    if (event.buttons !== 1) {
      event.currentTarget.releasePointerCapture(event.pointerId);
      drop();
      return;
    }
    const edge = dock.current?.parentElement?.getBoundingClientRect().right ?? window.innerWidth;
    const width = clampDockWidth(edge - event.clientX);
    dragged.current = width;
    dock.current?.style.setProperty('--chat-width', `${String(width)}px`);
    clearTimeout(rest.current);
    rest.current = setTimeout(drop, GRIP_REST_MS);
  };
  const nudge = (event: KeyboardEvent<HTMLDivElement>): void => {
    const step =
      event.key === 'ArrowLeft' ? GRIP_STEP : event.key === 'ArrowRight' ? -GRIP_STEP : 0;
    if (step !== 0) {
      event.preventDefault();
      const drawn = current();
      // A column that the room of the page has cut cannot be made wider here, and what is stored
      // is not taken down by the key that was to widen it.
      if (step > 0 && width !== null && width > drawn + 1) {
        return;
      }
      commit(clampDockWidth(drawn + step));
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
          onPointerUp={(event) => {
            event.currentTarget.releasePointerCapture(event.pointerId);
            drop();
          }}
          onPointerCancel={drop}
          onLostPointerCapture={drop}
          onFocus={measure}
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
