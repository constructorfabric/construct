import { spawn } from 'node:child_process';
import path from 'node:path';

/** What the app does when the Windows installer (Squirrel) starts it with one of its events. */
export type SquirrelEvent = {
  /** The arguments for Squirrel's `Update.exe`, which makes and removes the shortcuts; `null` when it is not needed. */
  readonly update: readonly string[] | null;
};

/**
 * The installer starts the app to tell it that it was installed, updated or removed: the app sees to
 * its shortcuts and ends. `null` for any other start.
 */
export function squirrelEvent(
  platform: NodeJS.Platform,
  argv: readonly string[],
  execPath: string,
): SquirrelEvent | null {
  if (platform !== 'win32') {
    return null;
  }
  const program = path.win32.basename(execPath);
  switch (argv[1]) {
    case '--squirrel-install':
    case '--squirrel-updated':
      return { update: [`--createShortcut=${program}`] };
    case '--squirrel-uninstall':
      return { update: [`--removeShortcut=${program}`] };
    case '--squirrel-obsolete':
      return { update: null };
    default:
      return null;
  }
}

/** Does what the event asks for, and calls `quit` once that is done. */
export function handleSquirrelEvent(
  event: SquirrelEvent,
  execPath: string,
  quit: () => void,
): void {
  if (event.update === null) {
    quit();
    return;
  }
  // `Update.exe` is in the folder above the one of this version.
  const updater = path.resolve(path.dirname(execPath), '..', 'Update.exe');
  const child = spawn(updater, event.update, { detached: true });
  child.once('error', quit);
  child.once('close', quit);
}
