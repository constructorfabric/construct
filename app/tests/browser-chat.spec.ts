import { execFileSync, spawn } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { appDir, expect, openSettings, runningReply, test as base } from './fixtures';
import { settingsReply } from './dashboard-shared';
import { siteFixture } from './glasshouse-site';
import type { Site } from './glasshouse-site';

/**
 * The chat reaches the tabs of the Browser page through Chromium's debugging port, which the app
 * opens when the person has the switch on, and tells the agent where it is in a file that follows
 * the tab in front (src/browser-chat.ts). These tests start the app on a private data folder and
 * runtime folder, with no agent: the file is the app's own, and a local site stands for the web.
 */

/** A private place for one app: its data folder, and the runtime folder the endpoint file goes in. */
interface Place {
  readonly userData: string;
  readonly runtime: string;
  /** The endpoint file: `<runtime>/construct/browser-endpoint.json`. */
  readonly endpoint: string;
  readonly env: Record<string, string>;
}

const test = base.extend<{ site: Site; place: Place }>({
  site: siteFixture,
  // eslint-disable-next-line no-empty-pattern
  place: async ({}, use) => {
    const root = mkdtempSync(path.join(tmpdir(), 'cb-bchat-'));
    const [userData, runtime, home] = ['data', 'run', 'home'].map((name) => {
      const dir = path.join(root, name);
      mkdirSync(dir, { recursive: true });
      return dir;
    }) as [string, string, string];
    const env: Record<string, string> = {};
    for (const [key, value] of Object.entries(process.env)) {
      if (value !== undefined) {
        env[key] = value;
      }
    }
    Object.assign(env, {
      HOME: home,
      TMPDIR: runtime,
      XDG_RUNTIME_DIR: runtime,
      XDG_CONFIG_HOME: path.join(home, '.config'),
      XDG_DATA_HOME: path.join(home, 'share'),
      // A test run opens no debugging port unless it asks for one.
      CONSTRUCT_BROWSER_CHAT: '1',
      // The first tab opens no address on its own (as in the other specs), and no site is reached.
      CONSTRUCT_BROWSER_URL: '',
    });
    try {
      await use({
        userData,
        runtime,
        endpoint: path.join(runtime, 'construct', 'browser-endpoint.json'),
        env,
      });
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  },
});

interface Endpoint {
  readonly port: number;
  /** The browser's path on that port, the second line of `DevToolsActivePort`. */
  readonly ws: string;
  readonly active: { readonly url: string; readonly title: string } | null;
}

/** The endpoint file as it is now, or `null` when there is none (or it is being replaced). */
function endpointOf(place: Place): Endpoint | null {
  try {
    return JSON.parse(readFileSync(place.endpoint, 'utf8')) as Endpoint;
  } catch {
    return null;
  }
}

async function start(place: Place, site: Site): Promise<{ app: ElectronApplication; page: Page }> {
  const app = await electron.launch({
    args: [appDir, '--no-sandbox', `--user-data-dir=${place.userData}`, site.trustFlag],
    env: place.env,
  });
  const page = await app.firstWindow();
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
  return { app, page };
}

async function go(page: Page, address: string): Promise<void> {
  await page.locator('#browser-address').fill(address);
  await page.locator('#browser-address').press('Enter');
}

/** Runs `script` in the page of the Browser whose address starts with `base`, from the main process. */
async function inBrowserPage(
  app: ElectronApplication,
  base: string,
  script: string,
): Promise<void> {
  await app.evaluate(
    async ({ webContents }, { base, script }) => {
      const contents = webContents
        .getAllWebContents()
        .find((each) => each.getURL().startsWith(base));
      if (contents === undefined) {
        throw new Error('no such page');
      }
      await contents.executeJavaScript(script);
    },
    { base, script },
  );
}

test('writes the port and the tab in front once the port answers, for this user only', async ({
  place,
  site,
}) => {
  const { app, page } = await start(place, site);
  try {
    // With no page open in the tab, the file says so.
    await expect.poll(() => endpointOf(place)?.active).toBeNull();
    const { port, ws } = endpointOf(place) ?? { port: 0, ws: '' };
    expect(port).toBeGreaterThan(0);
    // The browser's path is the one Chromium wrote in the data folder, and the one the port answers with.
    expect(ws).toMatch(/^\/devtools\/browser\/\S+$/);
    expect(readFileSync(path.join(place.userData, 'DevToolsActivePort'), 'utf8')).toBe(
      `${port}\n${ws}`,
    );
    // It is Chromium's debugging port, on the loopback address and nowhere else.
    const version = await fetch(`http://127.0.0.1:${port}/json/version`);
    expect(version.ok).toBe(true);
    expect(
      ((await version.json()) as { webSocketDebuggerUrl: string }).webSocketDebuggerUrl,
    ).toMatch(new RegExp(`${ws}$`));
    await go(page, `${site.url}/`);
    await expect
      .poll(() => endpointOf(place))
      .toEqual({ port, ws, active: { url: `${site.url}/`, title: 'Test site' } });
    if (process.platform !== 'win32') {
      expect(statSync(place.endpoint).mode & 0o777).toBe(0o600);
      expect(statSync(path.dirname(place.endpoint)).mode & 0o777).toBe(0o700);
    }
  } finally {
    await app.close();
  }
  // The file goes with the app.
  expect(endpointOf(place)).toBeNull();
});

test('follows the tab in front, its address and its title, with the window hidden', async ({
  place,
  site,
}) => {
  const { app, page } = await start(place, site);
  try {
    await go(page, `${site.url}/`);
    await expect.poll(() => endpointOf(place)?.active?.url).toBe(`${site.url}/`);
    // A new tab has no page, and the tab in front is that one; the first tab is in front again
    // when the person picks it.
    await page.locator('#browser-tabs > li:last-child > button').click();
    await expect.poll(() => endpointOf(place)?.active).toBeNull();
    await page.locator('#browser-tabs > li:first-child > button:first-child').click();
    await expect.poll(() => endpointOf(place)?.active?.url).toBe(`${site.url}/`);

    // The window is hidden: the page goes on, and the file with it.
    await app.evaluate(({ BrowserWindow }) => {
      BrowserWindow.getAllWindows().forEach((window) => {
        window.hide();
      });
    });
    await inBrowserPage(app, site.url, `location.assign('/counter')`);
    await expect.poll(() => endpointOf(place)?.active?.url).toBe(`${site.url}/counter`);
    await inBrowserPage(app, site.url, `document.title = 'Renamed'`);
    await expect.poll(() => endpointOf(place)?.active?.title).toBe('Renamed');
  } finally {
    await app.close();
  }
});

test('is gone while the switch is off, and back when it is on again', async ({ place, site }) => {
  const { app, page } = await start(place, site);
  try {
    await go(page, `${site.url}/`);
    await expect.poll(() => endpointOf(place)?.active?.url).toBe(`${site.url}/`);
    const { port, ws } = endpointOf(place) ?? { port: 0, ws: '' };

    expect(await page.evaluate(() => window.constructAgent.setBrowserChat(false))).toBe(false);
    await expect.poll(() => endpointOf(place)).toBeNull();
    expect(await page.evaluate(() => window.constructAgent.getBrowserChat())).toBe(false);
    expect(
      JSON.parse(readFileSync(path.join(place.userData, 'browser-chat.json'), 'utf8')),
    ).toEqual({
      version: 1,
      enabled: false,
    });
    // The window sends a boolean or nothing changes.
    expect(await page.evaluate(() => window.constructAgent.setBrowserChat('yes' as never))).toBe(
      false,
    );

    expect(await page.evaluate(() => window.constructAgent.setBrowserChat(true))).toBe(true);
    await expect
      .poll(() => endpointOf(place))
      .toEqual({ port, ws, active: { url: `${site.url}/`, title: 'Test site' } });
  } finally {
    await app.close();
  }
});

test('leaves no file when the switch was saved off, and removes one an earlier run left', async ({
  place,
  site,
}) => {
  writeFileSync(
    path.join(place.userData, 'browser-chat.json'),
    JSON.stringify({ version: 1, enabled: false }),
  );
  // A file an earlier run left behind is not believed.
  mkdirSync(path.dirname(place.endpoint), { recursive: true });
  writeFileSync(place.endpoint, JSON.stringify({ port: 1, active: null }));
  const { app, page } = await start(place, site);
  try {
    await go(page, `${site.url}/`);
    await expect(page.locator('#browser-address')).toHaveValue(`${site.url}/`);
    await new Promise((resolve) => setTimeout(resolve, 1500));
    expect(endpointOf(place)).toBeNull();
    expect(await page.evaluate(() => window.constructAgent.getBrowserChat())).toBe(false);
  } finally {
    await app.close();
  }
});

/** The Electron program of this app's own `node_modules`. */
const electronProgram = execFileSync(process.execPath, ['-p', "require('electron')"], {
  cwd: appDir,
  encoding: 'utf8',
}).trim();

/**
 * The app started as a person starts it, not by Playwright, which asks for a debugging port of its
 * own: only the app's own request for one opens a port. Stopped by `stop`.
 */
function startPlain(place: Place, env: Record<string, string> = place.env) {
  const child = spawn(
    electronProgram,
    [appDir, '--no-sandbox', `--user-data-dir=${place.userData}`],
    { env, stdio: 'ignore' },
  );
  return {
    stop: async (): Promise<void> => {
      if (child.exitCode !== null || child.signalCode !== null) {
        return;
      }
      const gone = new Promise<void>((resolve) => child.once('exit', () => resolve()));
      child.kill('SIGTERM');
      const timer = setTimeout(() => child.kill('SIGKILL'), 5000);
      await gone;
      clearTimeout(timer);
    },
  };
}

test('opens the port by itself when the switch is on: the port answers and the file says where', async ({
  place,
}) => {
  const app = startPlain(place);
  try {
    await expect.poll(() => endpointOf(place)?.port, { timeout: 30_000 }).toBeGreaterThan(0);
    const { port, ws, active } = endpointOf(place) ?? { port: 0, ws: '', active: undefined };
    expect(active).toBeNull();
    const version = (await (await fetch(`http://127.0.0.1:${port}/json/version`)).json()) as {
      Browser: string;
    };
    expect(version.Browser).toMatch(/^Chrome\//);
    // The port Chromium wrote in the data folder is the port of the file.
    expect(readFileSync(path.join(place.userData, 'DevToolsActivePort'), 'utf8')).toBe(
      `${port}\n${ws}`,
    );
  } finally {
    await app.stop();
  }
});

test('opens no port when the switch was saved off, nor in a test run that did not ask for one', async ({
  place,
}) => {
  writeFileSync(
    path.join(place.userData, 'browser-chat.json'),
    JSON.stringify({ version: 1, enabled: false }),
  );
  const off = startPlain(place);
  try {
    await new Promise((resolve) => setTimeout(resolve, 4000));
    expect(existsSync(path.join(place.userData, 'DevToolsActivePort'))).toBe(false);
    expect(endpointOf(place)).toBeNull();
  } finally {
    await off.stop();
  }
  // On, but a test run that does not ask for it.
  rmSync(path.join(place.userData, 'browser-chat.json'));
  const quiet = { ...place.env };
  delete quiet.CONSTRUCT_BROWSER_CHAT;
  const unasked = startPlain(place, quiet);
  try {
    await new Promise((resolve) => setTimeout(resolve, 4000));
    expect(existsSync(path.join(place.userData, 'DevToolsActivePort'))).toBe(false);
    expect(endpointOf(place)).toBeNull();
  } finally {
    await unasked.stop();
  }
});

/** A stand-in agent on the socket of the place: the Settings page asks one for what it shows. */
async function standInAgent(place: Place): Promise<{ close: () => Promise<void> }> {
  const socket = path.join(place.runtime, 'construct', 'agent.sock');
  mkdirSync(path.dirname(socket), { recursive: true });
  const agent = net.createServer((connection) => {
    connection.on('error', () => undefined);
    connection.once('data', (data: Buffer) => {
      const line = data.toString().trim();
      connection.end(
        `${
          line === 'settings-get'
            ? settingsReply(true)
            : line === 'dashboard-setup-status'
              ? JSON.stringify({ state: 'idle', sessions: 0, text_bytes: 0, sent: 0, received: 0 })
              : runningReply({ model: 'not set', chat: { harness: 'model', label: 'my model' } })
        }\n`,
      );
    });
  });
  await new Promise<void>((resolve) => agent.listen(socket, resolve));
  return { close: () => new Promise((resolve) => agent.close(() => resolve())) };
}

const switchOf = (page: Page) =>
  page.getByRole('switch', { name: 'Let the chat use the Browser page' });

test('has a switch in Settings, on by default, that says it applies after a restart', async ({
  place,
  site,
}) => {
  const agent = await standInAgent(place);
  const { app, page } = await start(place, site);
  try {
    await openSettings(page, 'Chat');
    const row = switchOf(page);
    await expect(row).toBeChecked();
    const hint = page.locator('#browser-chat-enabled-hint');
    await expect(hint).toContainText('127.0.0.1');
    await expect(hint).toContainText('Any program on this computer can reach that port');
    await expect(page.locator('#browser-chat-restart')).toHaveCount(0);
    await row.click();
    await expect(row).not.toBeChecked();
    await expect(page.locator('#browser-chat-restart')).toHaveText(
      'The change applies when the app starts again.',
    );
    expect(await page.evaluate(() => window.constructAgent.getBrowserChat())).toBe(false);
    expect(
      JSON.parse(readFileSync(path.join(place.userData, 'browser-chat.json'), 'utf8')),
    ).toEqual({ version: 1, enabled: false });
    // The change is kept for the next start: the section shows it again.
    await page.reload();
    await openSettings(page, 'Chat');
    await expect(switchOf(page)).not.toBeChecked();
  } finally {
    await app.close();
    await agent.close();
  }
});

test('says in Settings that the chat has no Browser access when npx is not found', async ({
  place,
  site,
}) => {
  const agent = await standInAgent(place);
  const { app, page } = await start(place, site);
  const note = page.locator('#browser-chat-npx');
  /** What the app answers to "is npx here", whatever this computer has. */
  const answer = (found: boolean) =>
    app.evaluate(({ ipcMain }, found) => {
      ipcMain.removeHandler('browser-chat:npx');
      ipcMain.handle('browser-chat:npx', () => found);
    }, found);
  try {
    await answer(true);
    await page.reload();
    await openSettings(page, 'Chat');
    await expect(switchOf(page)).toBeChecked();
    await expect(note).toHaveCount(0);

    await answer(false);
    await page.reload();
    await openSettings(page, 'Chat');
    await expect(note).toHaveText(
      'The chat needs Node (npx) to run the browser tool; it was not found, so the chat has no Browser access until Node is installed.',
    );

    // With the switch off the chat has no Browser access anyway: nothing to say about Node.
    await switchOf(page).click();
    await expect(switchOf(page)).not.toBeChecked();
    await expect(note).toHaveCount(0);
  } finally {
    await app.close();
    await agent.close();
  }
});

test('finds npx where the agent looks for it, on a computer that has it on PATH', async ({
  place,
  site,
}) => {
  test.skip(process.platform === 'win32', 'the agent does not run on Windows yet');
  const bin = path.join(place.runtime, 'bin');
  mkdirSync(bin, { recursive: true });
  writeFileSync(path.join(bin, 'npx'), '#!/bin/sh\n', { mode: 0o755 });
  const { app, page } = await start(
    { ...place, env: { ...place.env, PATH: `${bin}:${place.env.PATH ?? ''}` } },
    site,
  );
  try {
    expect(await page.evaluate(() => window.constructAgent.hasNpx())).toBe(true);
  } finally {
    await app.close();
  }
});
