import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ACTIVE_PORT_FILE,
  ENDPOINT_DEBOUNCE_MS,
  ENDPOINT_FILE,
  ENDPOINT_MAX_WAIT_MS,
  EndpointFile,
  MAX_TITLE_CHARS,
  MAX_URL_CHARS,
  capText,
  endpointPath,
  parseActivePort,
  portAnswers,
  readActivePort,
  waitForEndpoint,
} from '../src/browser-endpoint';
import type { ActiveTab, EndpointWait } from '../src/browser-endpoint';

let dir = '';
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), 'cb-endpoint-'));
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  rmSync(dir, { recursive: true, force: true });
});

const WS = '/devtools/browser/0a1b2c3d-4e5f-6789-abcd-ef0123456789';

describe('endpointPath', () => {
  it('is next to the agent socket, in its runtime folder', () => {
    expect(endpointPath({ TMPDIR: '/var/run/u/' }, 'darwin')).toBe(
      path.join('/var/run/u', 'construct', ENDPOINT_FILE),
    );
    expect(endpointPath({ XDG_RUNTIME_DIR: '/run/user/1000' }, 'linux')).toBe(
      path.join('/run/user/1000', 'construct', ENDPOINT_FILE),
    );
  });

  it('is nowhere on Windows, or without a runtime folder', () => {
    expect(endpointPath({ TMPDIR: '/t', XDG_RUNTIME_DIR: '/r' }, 'win32')).toBeNull();
    expect(endpointPath({}, 'linux')).toBeNull();
    expect(endpointPath({ XDG_RUNTIME_DIR: 'relative' }, 'linux')).toBeNull();
  });
});

describe('parseActivePort', () => {
  it('is the port of the first line and the browser path of the second, the file Chromium writes', () => {
    expect(parseActivePort(`54321\n${WS}`)).toEqual({ port: 54321, ws: WS });
    expect(parseActivePort(`9222\r\n${WS}\r\n`)).toEqual({ port: 9222, ws: WS });
  });

  it('is nothing for a file that is not both lines yet, or not a port and a browser path', () => {
    for (const text of [
      '',
      '5432',
      '5432\n',
      `0\n${WS}`,
      `70000\n${WS}`,
      `abc\n${WS}`,
      `-1\n${WS}`,
      `123456\n${WS}`,
      ` 80\n${WS}`,
      '80\n/devtools/page/x',
      '80\n/devtools/browser/',
      '80\n/devtools/browser/a/b',
      '80\n/devtools/browser/a b',
      `${WS}\n80`,
    ]) {
      expect(parseActivePort(text), text).toBeNull();
    }
  });
});

describe('capText', () => {
  it('leaves a text that fits, and cuts a longer one to the cap, the dots included', () => {
    expect(capText('short', 10)).toBe('short');
    expect(capText('x'.repeat(10), 10)).toBe('x'.repeat(10));
    const cut = capText('x'.repeat(9000), MAX_TITLE_CHARS);
    expect(cut).toHaveLength(MAX_TITLE_CHARS);
    expect(cut.endsWith('...')).toBe(true);
    expect(cut.startsWith('x'.repeat(MAX_TITLE_CHARS - 3))).toBe(true);
  });

  it('counts code points, so a character of two units is never cut in half', () => {
    // 4 code points of 2 UTF-16 units each: 8 units, which a count of units would cut.
    expect(capText('😀😀😀😀', 4)).toBe('😀😀😀😀');
    const cut = capText('😀'.repeat(50), 10);
    expect(Array.from(cut)).toHaveLength(10);
    expect(cut).toBe(`${'😀'.repeat(7)}...`);
    expect(cut).not.toMatch(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])/);
  });
});

describe('waitForEndpoint', () => {
  /** Waits on a clock the sleeps move. */
  function waiting(reads: (string | null)[], probes: boolean[], totalMs = 10_000) {
    let now = 0;
    const slept: number[] = [];
    const probed: [number, string][] = [];
    const wait: EndpointWait = {
      read: () => reads.shift() ?? null,
      probe: (port, ws) => {
        probed.push([port, ws]);
        return Promise.resolve(probes.shift() ?? false);
      },
      sleep: (ms) => {
        slept.push(ms);
        now += ms;
        return Promise.resolve();
      },
      now: () => now,
      totalMs,
      delayMs: 250,
    };
    return { wait, slept, probed };
  }

  it('waits until the file says a port that answers', async () => {
    const { wait, slept, probed } = waiting([null, '', `77\n${WS}`], [true]);
    expect(await waitForEndpoint(wait)).toEqual({ port: 77, ws: WS });
    expect(slept).toEqual([250, 250]);
    expect(probed).toEqual([[77, WS]]);
  });

  it('tries a slow or refused answer again, and reads the file again each time', async () => {
    const other = '/devtools/browser/new-run';
    const { wait, probed } = waiting([`5\n${WS}`, `5\n${WS}`, `6\n${other}`], [false, false, true]);
    expect(await waitForEndpoint(wait)).toEqual({ port: 6, ws: other });
    expect(probed).toEqual([
      [5, WS],
      [5, WS],
      [6, other],
    ]);
  });

  it('gives up after the time it was given, and not before', async () => {
    const { wait, slept } = waiting([], [], 10_000);
    expect(await waitForEndpoint(wait)).toBeNull();
    expect(slept.reduce((sum, ms) => sum + ms, 0)).toBe(10_000);
  });

  it('reads the file of the data folder', () => {
    expect(readActivePort(dir)).toBeNull();
    writeFileSync(path.join(dir, ACTIVE_PORT_FILE), `4242\n${WS}`);
    expect(parseActivePort(readActivePort(dir) ?? '')).toEqual({ port: 4242, ws: WS });
  });
});

describe('portAnswers', () => {
  it('is true for the debugging port of this run, false for any other that answers, and for none', async () => {
    const seen: string[] = [];
    const server = createServer((request, response) => {
      seen.push(request.url ?? '');
      if (request.url === '/json/version') {
        const { port } = server.address() as AddressInfo;
        response.writeHead(200, { 'content-type': 'application/json' }).end(
          JSON.stringify({
            Browser: 'Chrome/1',
            webSocketDebuggerUrl: `ws://127.0.0.1:${port}${WS}`,
          }),
        );
      } else {
        response.writeHead(404).end('{}');
      }
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address() as AddressInfo;
    try {
      expect(await portAnswers(port, WS)).toBe(true);
      expect(seen).toEqual(['/json/version']);
      // Another run's browser path, or a program that answers with something else.
      expect(await portAnswers(port, '/devtools/browser/other')).toBe(false);
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
    expect(await portAnswers(port, WS, fetch, 500)).toBe(false);
    const answers = (reply: Response) =>
      portAnswers(1, WS, (() => Promise.resolve(reply)) as unknown as typeof fetch);
    expect(await answers(new Response('', { status: 500 }))).toBe(false);
    expect(await answers(new Response('not json'))).toBe(false);
    expect(await answers(new Response('{}'))).toBe(false);
    expect(await answers(new Response('{"webSocketDebuggerUrl": 5}'))).toBe(false);
  });
});

describe('EndpointFile', () => {
  const file = () => path.join(dir, 'run', 'construct', ENDPOINT_FILE);
  const read = (): unknown => JSON.parse(readFileSync(file(), 'utf8'));
  const tab = (title: string): ActiveTab => ({ url: `https://example.com/${title}`, title });
  const found = { port: 4321, ws: WS };

  /** A file whose tab in front is whatever `front.tab` is when it is written. */
  function following(initial: ActiveTab | null = null) {
    const front = { tab: initial };
    const endpoint = new EndpointFile(file(), () => front.tab);
    return { endpoint, front };
  }

  it('writes nothing before the port is known, and then the port, the path and the tab at once', () => {
    const { endpoint, front } = following(tab('a'));
    endpoint.notify();
    expect(existsSync(file())).toBe(false);
    endpoint.start(found);
    expect(read()).toEqual({ port: 4321, ws: WS, active: tab('a') });
    front.tab = null;
  });

  it('writes the whole file with a mode only this user can read, in a folder only this user can enter', () => {
    following().endpoint.start({ port: 1234, ws: WS });
    expect(read()).toEqual({ port: 1234, ws: WS, active: null });
    if (process.platform !== 'win32') {
      expect(statSync(file()).mode & 0o777).toBe(0o600);
      expect(statSync(path.dirname(file())).mode & 0o777).toBe(0o700);
    }
    // The temporary file is gone: the write was a rename.
    expect(readdirSync(path.dirname(file()))).toEqual([ENDPOINT_FILE]);
  });

  it('cuts the address and the title, so the file stays small whatever the page says', () => {
    const { endpoint, front } = following({
      url: `https://example.com/${'a'.repeat(5000)}`,
      title: 'T'.repeat(9000),
    });
    endpoint.start(found);
    const { active } = read() as { active: ActiveTab };
    expect(Array.from(active.url)).toHaveLength(MAX_URL_CHARS);
    expect(active.url.endsWith('...')).toBe(true);
    expect(Array.from(active.title)).toHaveLength(MAX_TITLE_CHARS);
    expect(active.title.endsWith('...')).toBe(true);
    expect(statSync(file()).size).toBeLessThan(1500);
    front.tab = tab('short');
  });

  it('writes once the changes have stopped, with the tab in front at that moment', () => {
    vi.useFakeTimers();
    const { endpoint, front } = following();
    endpoint.start(found);
    for (const title of ['a', 'b', 'c']) {
      front.tab = tab(title);
      endpoint.notify();
    }
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS - 1);
    expect(read()).toEqual({ port: 4321, ws: WS, active: null });
    vi.advanceTimersByTime(1);
    expect(read()).toEqual({ port: 4321, ws: WS, active: tab('c') });
  });

  it('is written at the latest a second after the first change, whatever keeps changing', () => {
    vi.useFakeTimers();
    const { endpoint, front } = following(tab('first'));
    endpoint.start(found);
    // A page in the background changes its title every 100 ms; the tab in front changes once.
    front.tab = tab('second');
    for (let at = 0; at < ENDPOINT_MAX_WAIT_MS; at += 100) {
      endpoint.notify();
      vi.advanceTimersByTime(100);
    }
    expect(read()).toEqual({ port: 4321, ws: WS, active: tab('second') });
    // And the changes after it are followed the same way.
    front.tab = tab('third');
    for (let at = 0; at < ENDPOINT_MAX_WAIT_MS + 100; at += 100) {
      endpoint.notify();
      vi.advanceTimersByTime(100);
    }
    expect(read()).toEqual({ port: 4321, ws: WS, active: tab('third') });
  });

  it('does not rewrite a file that already says the same', () => {
    vi.useFakeTimers();
    const { endpoint, front } = following(tab('a'));
    endpoint.start(found);
    rmSync(file());
    endpoint.notify();
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS);
    // The file was not written again: what it said was what was to be said.
    expect(existsSync(file())).toBe(false);
    front.tab = null;
    endpoint.notify();
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS);
    expect(read()).toEqual({ port: 4321, ws: WS, active: null });
  });

  it('is gone while paused and back when it is not, and goes for good with remove', () => {
    vi.useFakeTimers();
    const { endpoint, front } = following();
    endpoint.start({ port: 5, ws: WS });
    endpoint.setPaused(true);
    expect(existsSync(file())).toBe(false);
    front.tab = tab('a');
    endpoint.notify();
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS * 2);
    expect(existsSync(file())).toBe(false);
    endpoint.setPaused(false);
    expect(read()).toEqual({ port: 5, ws: WS, active: tab('a') });
    front.tab = tab('b');
    endpoint.notify();
    endpoint.remove();
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS * 2);
    expect(existsSync(file())).toBe(false);
    front.tab = tab('c');
    endpoint.notify();
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS * 2);
    expect(existsSync(file())).toBe(false);
  });

  it('is not written before the port when it is unpaused, and a failed write is only reported', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const { endpoint } = following();
    endpoint.setPaused(false);
    expect(existsSync(file())).toBe(false);
    // A file where the folder should be: nothing can be written under it.
    mkdirSync(path.join(dir, 'run'), { recursive: true });
    writeFileSync(path.join(dir, 'run', 'construct'), 'x');
    endpoint.start({ port: 6, ws: WS });
    expect(error).toHaveBeenCalledOnce();
  });
});
