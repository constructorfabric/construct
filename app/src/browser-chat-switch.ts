import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { isRecord } from './agent-json';

/** The switch's file, in the app's own data folder. */
export const BROWSER_CHAT_FILE = 'browser-chat.json';

/** What the file holds, checked: only an explicit `false` turns the chat's use of the Browser off. */
export function parseBrowserChat(raw: unknown): boolean {
  return !(isRecord(raw) && raw.enabled === false);
}

/**
 * Whether the chat may use the Browser page, kept in one small file of the app's data folder. It is
 * on until the person turns it off. The file is read once, when it is first asked for, and it is
 * read at the start of the app because the debugging port is opened (or not) then; a missing,
 * unreadable or wrong file is "on", the default, and the next change replaces it. A change that
 * cannot be written does not hold: the switch stays as it was, and the failure is logged.
 */
export class FileBrowserChat {
  private value: boolean | null = null;
  private readonly listeners: ((enabled: boolean) => void)[] = [];

  constructor(private readonly file: string) {}

  enabled(): boolean {
    if (this.value === null) {
      try {
        this.value = parseBrowserChat(JSON.parse(readFileSync(this.file, 'utf8')));
      } catch {
        this.value = true;
      }
    }
    return this.value;
  }

  /**
   * Saves what the window asked for; anything but a boolean changes nothing. Answers what is
   * stored: when the file cannot be written (a profile that is read only, a full disk) that is what
   * it was, and the window shows the switch as it was.
   */
  set(raw: unknown): boolean {
    const before = this.enabled();
    if (typeof raw !== 'boolean' || raw === before) {
      return before;
    }
    this.value = raw;
    if (!this.save()) {
      this.value = before;
      return before;
    }
    for (const listener of this.listeners) {
      listener(raw);
    }
    return raw;
  }

  /** Calls `listener` whenever the switch changes. */
  listen(listener: (enabled: boolean) => void): void {
    this.listeners.push(listener);
  }

  private save(): boolean {
    try {
      mkdirSync(path.dirname(this.file), { recursive: true });
      const temporary = `${this.file}.tmp`;
      writeFileSync(temporary, JSON.stringify({ version: 1, enabled: this.value }), {
        mode: 0o600,
      });
      renameSync(temporary, this.file);
      return true;
    } catch (error) {
      console.error('the switch of the chat in the Browser could not be saved', error);
      return false;
    }
  }
}
