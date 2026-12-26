import type { ReactNode } from 'react';
import styles from './components.module.css';

/**
 * The frame every page sits in, beside the chat in the window's `main`: one padding, one width, and a scroll of its own. A `page` scrolls
 * inside the frame, in a column of a set width; a `chat` fills the window and keeps its own
 * scrolling area, which takes the frame's padding from `--page-padding`.
 */
export function PageFrame({
  layout = 'page',
  spacing = 'normal',
  width = 'normal',
  underBar = false,
  banner,
  children,
}: {
  readonly layout?: 'page' | 'chat';
  /** The space between the blocks of a `page`: `wide` is for a page of larger parts. */
  readonly spacing?: 'normal' | 'wide';
  /** How far the column of a `page` reaches: `broad` is for a page of wide parts, as the tracker's. */
  readonly width?: 'normal' | 'broad';
  /** The "Ask Construct" bar floats over the foot of the `page`, which then ends above it. */
  readonly underBar?: boolean;
  /** A notice above the page, such as a warning that concerns the whole app. */
  readonly banner?: ReactNode;
  readonly children: ReactNode;
}): ReactNode {
  const chat = layout === 'chat';
  return (
    <div
      className={[styles.frame, chat ? styles.frameChat : underBar ? styles.frameUnderBar : '']
        .filter(Boolean)
        .join(' ')}
    >
      {banner ? <div className={styles.banner}>{banner}</div> : null}
      {chat ? (
        children
      ) : (
        <div
          className={[
            styles.column,
            spacing === 'wide' ? styles.columnWide : '',
            width === 'broad' ? styles.columnBroad : '',
          ]
            .filter(Boolean)
            .join(' ')}
        >
          {children}
        </div>
      )}
    </div>
  );
}
