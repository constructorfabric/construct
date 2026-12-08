/**
 * What the app remembers about the chat column between runs: whether it is open, and how wide it
 * is. Kept in the window's own storage, so each person's window keeps its own; where the storage
 * cannot be read or written (a private window, blocked site data), the column keeps its defaults.
 */

export interface DockPrefs {
  /** `false` when the person closed the column; it comes back closed. */
  readonly open: boolean;
  /** The width in pixels the person dragged the column to, or `null` for the default width. */
  readonly width: number | null;
}

export const defaultDockPrefs: DockPrefs = { open: true, width: null };

/**
 * The narrowest and widest the column is dragged to. The room the page keeps is the stylesheet's
 * business at the time of drawing, so a width is stored as the person asked for it and a narrower
 * page does not take it down.
 */
export const MIN_DOCK_WIDTH = 288;
export const MAX_DOCK_WIDTH = 720;

/** Below this window width the open column is the whole page: beside a page it would leave it no room. */
export const NARROW_QUERY = '(max-width: 52rem)';

const KEY = 'construct.chat-dock';

/** Keeps `width` between the least and the most the column may be. */
export function clampDockWidth(width: number): number {
  return Math.round(Math.min(MAX_DOCK_WIDTH, Math.max(MIN_DOCK_WIDTH, width)));
}

/** What a stored text says; anything that is not a valid record leaves the defaults. */
export function parseDockPrefs(raw: string | null): DockPrefs {
  if (raw === null) {
    return defaultDockPrefs;
  }
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return defaultDockPrefs;
  }
  if (typeof value !== 'object' || value === null) {
    return defaultDockPrefs;
  }
  const { open, width } = value as { open?: unknown; width?: unknown };
  return {
    open: open !== false,
    width:
      typeof width === 'number' && Number.isFinite(width) && width >= MIN_DOCK_WIDTH
        ? Math.min(Math.round(width), MAX_DOCK_WIDTH)
        : null,
  };
}

export function readDockPrefs(): DockPrefs {
  try {
    return parseDockPrefs(window.localStorage.getItem(KEY));
  } catch {
    return defaultDockPrefs;
  }
}

export function writeDockPrefs(prefs: DockPrefs): void {
  try {
    window.localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // The column works without remembering.
  }
}

/** Whether the window is narrow now. */
export function isNarrow(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia(NARROW_QUERY).matches;
}
