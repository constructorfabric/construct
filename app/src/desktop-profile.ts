import { existsSync, mkdirSync } from 'node:fs';
import path from 'node:path';

/**
 * Reuse the pre-rename Electron profile in place, including bookmarks and browser sessions.
 * For new installs keep Chromium's files separate from the agent's "construct" settings,
 * which share the same parent on case-insensitive Macs.
 */
export function desktopProfile(appData: string): string {
  const current = path.join(appData, 'Construct', 'Desktop');
  const previous = path.join(appData, 'Construct Browser');
  if (!existsSync(current) && existsSync(previous)) return previous;
  mkdirSync(current, { recursive: true });
  return current;
}
