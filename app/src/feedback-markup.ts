import { execFile } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, watch, writeFileSync } from 'node:fs';
import type { FSWatcher } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const fileName = 'screenshot.png';

/** How long after the last change of the file it is read: a save is several writes. */
const settleMs = 300;

/** The ways the markup reaches the system; the tests put their own in. */
export interface MarkupSystem {
  /** A new empty folder for the picture, as its path. */
  readonly makeFolder: () => string;
  readonly removeFolder: (folder: string) => void;
  readonly write: (file: string, png: Buffer) => void;
  readonly read: (file: string) => Buffer;
  /** Opens the file in the system's markup tool. */
  readonly open: (file: string) => Promise<void>;
  /**
   * Calls `listener` with the name of whatever changes in `folder`. The folder is watched and not
   * the file: a tool that saves by replacing the file would leave a watch on the file behind.
   */
  readonly watch: (folder: string, listener: (name: string | null) => void) => () => void;
}

export interface Markup {
  /** Saves the picture (a PNG in base64), opens it in Preview and starts watching it. */
  readonly start: (png: string) => Promise<void>;
  /** Stops watching and removes the file. */
  readonly stop: () => void;
}

const openInPreview = (file: string): Promise<void> =>
  new Promise((resolve, reject) => {
    execFile('/usr/bin/open', ['-a', 'Preview', file], (error) => {
      if (error === null) {
        resolve();
      } else {
        reject(error);
      }
    });
  });

export const systemMarkup: MarkupSystem = {
  makeFolder: () => mkdtempSync(path.join(tmpdir(), 'construct-feedback-')),
  removeFolder: (folder) => {
    rmSync(folder, { recursive: true, force: true });
  },
  write: (file, png) => {
    writeFileSync(file, png, { mode: 0o600 });
  },
  read: (file) => readFileSync(file),
  open: openInPreview,
  watch: (folder, listener) => {
    const watcher: FSWatcher = watch(folder, (_event, name) => {
      listener(name);
    });
    // A folder that is gone ends the watch; it is no error to the person.
    watcher.on('error', () => {
      watcher.close();
    });
    return () => {
      watcher.close();
    };
  },
};

/** One picture opened for markup: its folder, its watch and the pending read of the file. */
interface Session {
  folder: string | null;
  unwatch: (() => void) | null;
  timer: NodeJS.Timeout | null;
}

/**
 * Lets the person mark a picture up in Preview. The picture is saved to a file of its own; each time
 * the file changes, `changed` gets what it now holds (a PNG in base64). Only one picture is open at
 * a time: starting again replaces the earlier one, and whatever the earlier one still does (a failed
 * open, a late read) leaves the new one alone.
 */
export function createMarkup(
  changed: (png: string) => void,
  failed: (error: unknown) => void,
  system: MarkupSystem = systemMarkup,
): Markup {
  let current: Session | null = null;

  const end = (session: Session): void => {
    if (session.timer !== null) {
      clearTimeout(session.timer);
      session.timer = null;
    }
    session.unwatch?.();
    session.unwatch = null;
    if (session.folder !== null) {
      system.removeFolder(session.folder);
      session.folder = null;
    }
    if (current === session) {
      current = null;
    }
  };

  const stop = (): void => {
    if (current !== null) {
      end(current);
    }
  };

  const start = async (png: string): Promise<void> => {
    stop();
    const session: Session = { folder: null, unwatch: null, timer: null };
    current = session;
    let file = '';
    try {
      const folder = system.makeFolder();
      session.folder = folder;
      file = path.join(folder, fileName);
      let last = png;
      system.write(file, Buffer.from(png, 'base64'));
      session.unwatch = system.watch(folder, (name) => {
        if (current !== session || (name !== null && name !== fileName)) {
          return;
        }
        if (session.timer !== null) {
          clearTimeout(session.timer);
        }
        session.timer = setTimeout(() => {
          session.timer = null;
          try {
            const now = system.read(file).toString('base64');
            // Opening the file, or a save that changed nothing, is not a change.
            if (now !== last && now !== '' && current === session) {
              last = now;
              changed(now);
            }
          } catch (error) {
            // The file is gone or half written: the next change reads it again.
            failed(error);
          }
        }, settleMs);
      });
      await system.open(file);
    } catch (error) {
      // A picture opened since owns the folder and the watch now; its person is not told of this one.
      if (current !== session) {
        return;
      }
      end(session);
      throw error;
    }
  };

  return { start, stop };
}
