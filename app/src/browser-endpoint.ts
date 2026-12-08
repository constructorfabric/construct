import { mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { isRecord } from './agent-json';
import { agentSocketPath } from './agent-socket';

/** The file that tells the agent where the Browser page's debugging port is. */
export const ENDPOINT_FILE = 'browser-endpoint.json';
/** Chromium writes the port it chose here, in the app's data folder. */
export const ACTIVE_PORT_FILE = 'DevToolsActivePort';

/** The tab of the Browser page that the person has in front of them. */
export interface ActiveTab {
  readonly url: string;
  readonly title: string;
}

/**
 * Where the endpoint file goes: the runtime folder of the agent's socket, which only this user can
 * enter. `null` where the agent does not run (Windows) or the folder is not known.
 */
export function endpointPath(env: NodeJS.ProcessEnv, platform: NodeJS.Platform): string | null {
  try {
    return path.join(path.dirname(agentSocketPath(env, platform)), ENDPOINT_FILE);
  } catch {
    return null;
  }
}

/** Chromium's own word for where its browser endpoint is: `/devtools/browser/<id>`. */
const BROWSER_PATH = /^\/devtools\/browser\/[^\s/]+$/;

/** The port and the browser path Chromium chose, as it writes them to `DevToolsActivePort`. */
export interface ActivePort {
  readonly port: number;
  /** The second line of the file: the browser's WebSocket path, which only this run of the app has. */
  readonly ws: string;
}

/**
 * What Chromium wrote to `DevToolsActivePort`: the port on the first line and the browser's path
 * on the second. `null` when it is not both, as a file that is being written is not.
 */
export function parseActivePort(text: string): ActivePort | null {
  const [first = '', second = ''] = text.split(/\r?\n/);
  const port = /^\d{1,5}$/.test(first) ? Number(first) : 0;
  return port > 0 && port < 65536 && BROWSER_PATH.test(second) ? { port, ws: second } : null;
}

/** What is in `DevToolsActivePort` of this data folder, or `null` when there is no such file. */
export function readActivePort(userData: string): string | null {
  try {
    return readFileSync(path.join(userData, ACTIVE_PORT_FILE), 'utf8');
  } catch {
    return null;
  }
}

/**
 * Whether a debugging port answers on this machine's loopback address, and is the one of the run
 * whose browser path is `ws`: the port file of Chromium can be one that an earlier run left behind,
 * and its port may belong to another program by now.
 */
export async function portAnswers(
  port: number,
  ws: string,
  ask: typeof fetch = fetch,
  timeoutMs = 1500,
): Promise<boolean> {
  try {
    const reply = await ask(`http://127.0.0.1:${port}/json/version`, {
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!reply.ok) {
      return false;
    }
    const body: unknown = await reply.json();
    return (
      isRecord(body) &&
      typeof body.webSocketDebuggerUrl === 'string' &&
      body.webSocketDebuggerUrl.endsWith(ws)
    );
  } catch {
    return false;
  }
}

/** What waiting for the port needs, and how long it waits. */
export interface EndpointWait {
  readonly read: () => string | null;
  readonly probe: (port: number, ws: string) => Promise<boolean>;
  readonly sleep: (ms: number) => Promise<void>;
  readonly now: () => number;
  /** Gives up when this long has passed since the first try. */
  readonly totalMs: number;
  readonly delayMs: number;
}

/**
 * The port of this run of the app, once Chromium wrote it and it answers: the file is read again
 * on each try, as an old one is replaced, and a slow answer is tried again. `null` after `totalMs`.
 */
export async function waitForEndpoint(wait: EndpointWait): Promise<ActivePort | null> {
  const end = wait.now() + wait.totalMs;
  for (;;) {
    const text = wait.read();
    const found = text === null ? null : parseActivePort(text);
    if (found !== null && (await wait.probe(found.port, found.ws))) {
      return found;
    }
    if (wait.now() >= end) {
      return null;
    }
    await wait.sleep(wait.delayMs);
  }
}

/** The longest address and title the file holds, in characters. The file is small whatever a page says. */
export const MAX_URL_CHARS = 500;
export const MAX_TITLE_CHARS = 200;

/** `text` cut to at most `max` characters, counted by code points, with `...` where it was cut. */
export function capText(text: string, max: number): string {
  // A string of at most `max` UTF-16 units has at most `max` code points.
  if (text.length <= max) {
    return text;
  }
  const points = Array.from(text);
  return points.length <= max ? text : `${points.slice(0, max - 3).join('')}...`;
}

/** How long a burst of changes of the tab waits before the file is written. */
export const ENDPOINT_DEBOUNCE_MS = 300;
/** The longest a change waits, whatever follows it: a tab that never stops changing is still followed. */
export const ENDPOINT_MAX_WAIT_MS = 1000;

/**
 * The endpoint file: `{"port": N, "ws": "/devtools/browser/<id>", "active": {"url": "...",
 * "title": "..."} | null}`, written whole and atomically (a temporary file, then a rename) with a
 * mode only this user can read, in a folder only this user can enter. The address and the title are
 * cut (see [`capText`]). Nothing is written before the port is known. After a change the file is
 * written once the changes have stopped for [`ENDPOINT_DEBOUNCE_MS`], or at the latest
 * [`ENDPOINT_MAX_WAIT_MS`] after the first of them, with the tab in front at that moment, and
 * only when that differs from the file. The file goes with `remove`, and while paused.
 */
export class EndpointFile {
  private found: ActivePort | null = null;
  private paused = false;
  private written: string | null = null;
  private timer: NodeJS.Timeout | null = null;
  /** When the first change since the last write came. */
  private pendingSince: number | null = null;

  constructor(
    private readonly file: string,
    /** The tab in front, asked for when the file is written. */
    private readonly active: () => ActiveTab | null,
    private readonly delayMs = ENDPOINT_DEBOUNCE_MS,
    private readonly maxWaitMs = ENDPOINT_MAX_WAIT_MS,
  ) {}

  /** The port is known: the file is written now. */
  start(found: ActivePort): void {
    this.found = found;
    this.flush();
  }

  /** The tab in front, its address or its title may have changed: the file is written soon. */
  notify(): void {
    if (this.found === null || this.paused) {
      return;
    }
    const now = Date.now();
    this.pendingSince ??= now;
    const wait = Math.min(this.delayMs, Math.max(0, this.pendingSince + this.maxWaitMs - now));
    this.stopTimer();
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flush();
    }, wait);
    this.timer.unref();
  }

  /** While paused the file is not there: the switch is off, and the agent must not find the port. */
  setPaused(paused: boolean): void {
    this.paused = paused;
    this.cancel();
    if (paused) {
      this.erase();
    } else {
      this.flush();
    }
  }

  /** The app is quitting, or the port is gone: the file goes. */
  remove(): void {
    this.cancel();
    this.found = null;
    this.erase();
  }

  private stopTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }

  /** Forgets the change that was waiting to be written. */
  private cancel(): void {
    this.pendingSince = null;
    this.stopTimer();
  }

  private erase(): void {
    this.written = null;
    try {
      rmSync(this.file, { force: true });
    } catch (error) {
      console.error('the endpoint of the Browser could not be removed', error);
    }
  }

  private flush(): void {
    this.pendingSince = null;
    if (this.found === null || this.paused) {
      return;
    }
    const tab = this.active();
    const text = JSON.stringify({
      port: this.found.port,
      ws: this.found.ws,
      active:
        tab === null
          ? null
          : { url: capText(tab.url, MAX_URL_CHARS), title: capText(tab.title, MAX_TITLE_CHARS) },
    });
    if (text === this.written) {
      return;
    }
    try {
      mkdirSync(path.dirname(this.file), { recursive: true, mode: 0o700 });
      const temporary = `${this.file}.${process.pid}.tmp`;
      writeFileSync(temporary, text, { mode: 0o600 });
      renameSync(temporary, this.file);
      this.written = text;
    } catch (error) {
      console.error('the endpoint of the Browser could not be written', error);
    }
  }
}
