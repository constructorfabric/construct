import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TEST_PORT_VARIABLE, openBrowserChatPort, startBrowserEndpoint } from '../src/browser-chat';
import type { BrowserSource } from '../src/browser-chat';
import { ACTIVE_PORT_FILE, ENDPOINT_DEBOUNCE_MS } from '../src/browser-endpoint';

let dir = '';
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), 'cb-browser-chat-'));
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  rmSync(dir, { recursive: true, force: true });
});

function commandLine(existing: string[] = []) {
  const switches = new Map<string, string | undefined>(existing.map((name) => [name, undefined]));
  return {
    switches,
    appendSwitch: (name: string, value?: string) => {
      switches.set(name, value);
    },
    hasSwitch: (name: string) => switches.has(name),
  };
}

describe('openBrowserChatPort', () => {
  it('asks for a port on any free port of the loopback address when the switch is on', () => {
    const line = commandLine();
    expect(openBrowserChatPort(line, true, {}, 'darwin')).toBe(true);
    expect(line.switches.get('remote-debugging-port')).toBe('0');
    // Chromium's debugging port listens on 127.0.0.1 only, and the app asks for no other address.
    expect([...line.switches.keys()]).toEqual(['remote-debugging-port']);
  });

  it('asks for nothing when the switch is off, or on Windows, where no agent would find the port', () => {
    for (const [wanted, platform] of [
      [false, 'darwin'],
      [false, 'linux'],
      [true, 'win32'],
    ] as const) {
      const line = commandLine();
      expect(openBrowserChatPort(line, wanted, {}, platform)).toBe(false);
      expect(line.switches.size).toBe(0);
    }
  });

  it('leaves a port that was asked for on the command line as it was', () => {
    const line = commandLine(['remote-debugging-port']);
    expect(openBrowserChatPort(line, true, {}, 'linux')).toBe(true);
    expect(line.switches.get('remote-debugging-port')).toBeUndefined();
  });

  it('opens none in a test run unless the run asks for it', () => {
    const run = { CONSTRUCT_TEST_RUN: '1' };
    const quiet = commandLine();
    expect(openBrowserChatPort(quiet, true, run, 'darwin')).toBe(false);
    expect(quiet.switches.size).toBe(0);
    const asked = commandLine();
    expect(openBrowserChatPort(asked, true, { ...run, [TEST_PORT_VARIABLE]: '1' }, 'darwin')).toBe(
      true,
    );
    expect(asked.switches.get('remote-debugging-port')).toBe('0');
  });
});

describe('startBrowserEndpoint', () => {
  const file = () => path.join(dir, 'run', 'construct', 'browser-endpoint.json');
  const read = (): unknown => JSON.parse(readFileSync(file(), 'utf8'));
  const WS = '/devtools/browser/abc-123';
  const portFile = (port: number, ws = WS) => `${port}\n${ws}`;
  /** A clock that the waits move, so that ten seconds of waiting take no time. */
  function clock() {
    let now = 0;
    return {
      now: () => now,
      sleep: (ms: number) => {
        now += ms;
        return Promise.resolve();
      },
    };
  }
  /** What the port says at `/json/version`, as Chromium's does. */
  const version = (port: number, ws = WS) =>
    Promise.resolve(
      new Response(JSON.stringify({ webSocketDebuggerUrl: `ws://127.0.0.1:${port}${ws}` })),
    );

  function source(first: { url: string; title: string } | null = null) {
    let active = first;
    const browser: BrowserSource = { activePage: () => active, onChange: null };
    return {
      browser,
      change: (next: { url: string; title: string } | null) => {
        active = next;
        browser.onChange?.();
      },
    };
  }

  it('removes a file an earlier run left, and writes none when no port was asked for', () => {
    mkdirSync(path.dirname(file()), { recursive: true });
    writeFileSync(file(), '{"port":1,"active":null}');
    const { browser } = source();
    expect(
      startBrowserEndpoint({ browser, file: file(), userData: dir, opened: false }),
    ).toBeNull();
    expect(existsSync(file())).toBe(false);
    expect(browser.onChange).toBeNull();
  });

  it('has nothing to do where there is no place for the file', () => {
    const { browser } = source();
    expect(startBrowserEndpoint({ browser, file: null, userData: dir, opened: true })).toBeNull();
  });

  it('writes the port, the browser path and the tab once the port answers, and follows the tab', async () => {
    vi.useFakeTimers();
    writeFileSync(path.join(dir, ACTIVE_PORT_FILE), portFile(40123));
    const asked: string[] = [];
    const ask = ((address: string) => {
      asked.push(address);
      return version(40123);
    }) as unknown as typeof fetch;
    const { browser, change } = source({ url: 'https://example.com/', title: 'Example' });
    const endpoint = startBrowserEndpoint({
      browser,
      file: file(),
      userData: dir,
      opened: true,
      wait: clock(),
      ask,
    });
    expect(endpoint).not.toBeNull();
    await vi.waitFor(() => expect(existsSync(file())).toBe(true));
    expect(asked).toEqual(['http://127.0.0.1:40123/json/version']);
    expect(read()).toEqual({
      port: 40123,
      ws: WS,
      active: { url: 'https://example.com/', title: 'Example' },
    });
    change({ url: 'https://example.com/two', title: 'Two' });
    change(null);
    vi.advanceTimersByTime(ENDPOINT_DEBOUNCE_MS);
    expect(read()).toEqual({ port: 40123, ws: WS, active: null });
    endpoint?.setPaused(true);
    expect(existsSync(file())).toBe(false);
    endpoint?.remove();
  });

  it('asks a slow port again, and reads the port file again, before it gives up', async () => {
    // The file of an earlier run is there first, with a port nothing answers on.
    writeFileSync(path.join(dir, ACTIVE_PORT_FILE), portFile(1111, '/devtools/browser/old'));
    let asks = 0;
    const ask = ((address: string) => {
      asks += 1;
      if (asks === 3) {
        // This run's port comes up and Chromium replaces the file.
        writeFileSync(path.join(dir, ACTIVE_PORT_FILE), portFile(2222));
      }
      return address.includes(':2222/') ? version(2222) : Promise.reject(new Error('slow'));
    }) as unknown as typeof fetch;
    const { browser } = source();
    startBrowserEndpoint({
      browser,
      file: file(),
      userData: dir,
      opened: true,
      wait: clock(),
      ask,
    });
    await vi.waitFor(() => expect(existsSync(file())).toBe(true));
    expect(read()).toEqual({ port: 2222, ws: WS, active: null });
  });

  it('does not take a port that answers but is not this run of the app', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    writeFileSync(path.join(dir, ACTIVE_PORT_FILE), portFile(3333));
    const { browser } = source();
    startBrowserEndpoint({
      browser,
      file: file(),
      userData: dir,
      opened: true,
      wait: clock(),
      ask: (() => version(3333, '/devtools/browser/somebody-else')) as unknown as typeof fetch,
    });
    await vi.waitFor(() => expect(warn).toHaveBeenCalledOnce());
    expect(existsSync(file())).toBe(false);
  });

  it('writes no file when the port never comes up, and says so once', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { browser } = source();
    startBrowserEndpoint({ browser, file: file(), userData: dir, opened: true, wait: clock() });
    await vi.waitFor(() => expect(warn).toHaveBeenCalledOnce());
    expect(existsSync(file())).toBe(false);
  });
});
