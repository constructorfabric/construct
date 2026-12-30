import { execFileSync, spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import {
  appendFileSync,
  chmodSync,
  closeSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { isRecord } from '../src/agent-json';
import { agentSocketPath } from '../src/agent-socket';
import { _electron as electron, expect, test as base } from '@playwright/test';
import type { BrowserContext, ElectronApplication, Page } from '@playwright/test';

export { expect };

/** A promise that waits until `release` is called. */
export function gate(): { readonly promise: Promise<void>; readonly release: () => void } {
  let release = (): void => undefined;
  const promise = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { promise, release };
}

export const appDir = path.resolve(__dirname, '..');
export const agentBinary = path.resolve(appDir, '..', 'target', 'release', 'construct-agent');

// The production Mac binary always starts locked. Only the integration test
// executable can start a worker directly, and it verifies the parent's private
// directory layout before touching any files (agent/tests/common/service.rs).
function macTestWorker(): string {
  const output = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'construct-agent',
      '--test',
      'run_binary',
      '--no-run',
      '--message-format=json',
    ],
    { cwd: appDir, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 },
  );
  for (const line of output.trim().split('\n')) {
    const artifact: unknown = JSON.parse(line);
    if (
      isRecord(artifact) &&
      isRecord(artifact.target) &&
      artifact.target.name === 'run_binary' &&
      typeof artifact.executable === 'string'
    ) {
      return artifact.executable;
    }
  }
  throw new Error('Cargo did not produce the Mac test worker');
}

// Under a virtual display on a VPS the Chromium sandbox cannot start, and `--no-sandbox` turns it
// off for every process. `sandbox: true` on the window still keeps Node out of the renderer, which
// the tests check; the OS-level sandbox is not exercised by this run.
const launchArgs = ['--no-sandbox'];

export interface Session {
  /** The agent that runs now; `restartAgent` replaces it. Throws when none was started. */
  readonly agent: () => ChildProcess;
  readonly appArgs: readonly string[];
  readonly env: Record<string, string>;
  /** The agent's `HOME`, private to the test. */
  readonly homeDir: string;
  /** The agent's `XDG_CONFIG_HOME`, `CODEX_HOME` and `CLAUDE_CONFIG_DIR`. */
  readonly configHome: string;
  readonly codexHome: string;
  readonly claudeHome: string;
  /** The agent's settings file, which says the first-start question is answered. */
  readonly settingsFile: string;
  /** The agent's workspace folder, where the chat's file tools work. */
  readonly workspaceDir: string;
  /** Where the agent keeps its records, `records/<tool>/<session>.jsonl`. */
  readonly recordsDir: string;
  /** Everything the agent has written to its output and error streams, over all its runs. */
  readonly agentLog: () => string;
  readonly stopAgent: () => Promise<void>;
  readonly startAgent: () => Promise<void>;
  /** Starts the agent the first time the test needs it; one the test has stopped stays stopped. */
  readonly needAgent: () => Promise<void>;
}

export function stringEnv(extra: Record<string, string>): Record<string, string> {
  const merged: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined) {
      merged[key] = value;
    }
  }
  return { ...merged, ...extra };
}

const claudeSessionId = 'sess-1';

/** The session file of the fake Claude Code the agent reads. */
export function claudeFile(session: Session): string {
  return path.join(session.claudeHome, 'projects', '-w', `${claudeSessionId}.jsonl`);
}

export function writeLine(file: string, line: unknown): void {
  mkdirSync(path.dirname(file), { recursive: true });
  appendFileSync(file, `${JSON.stringify(line)}\n`);
}

/** One prompt of the user's own in the fake Claude Code session, stamped now. */
export function claudePrompt(session: Session, text: string): void {
  writeLine(claudeFile(session), {
    type: 'user',
    timestamp: new Date().toISOString(),
    cwd: '/w',
    sessionId: claudeSessionId,
    message: { content: text },
  });
}

/**
 * Writes an executable `name` that runs `script` (a shell script) into a directory of its own, and
 * returns the directory: put it first on the `PATH` of an app and the app runs the stand-in.
 */
export function writeStandInTool(name: string, script: string): string {
  const bin = mkdtempSync(path.join(tmpdir(), 'cb-tool-'));
  const tool = path.join(bin, name);
  writeFileSync(tool, `#!/bin/sh\n${script}\n`);
  chmodSync(tool, 0o755);
  return bin;
}

/** An app window that listens for policy violations from the first page load on. */
export interface OpenedApp {
  readonly app: ElectronApplication;
  readonly page: Page;
  /** What the main process has written to its output and error streams. */
  readonly output: () => string;
}

/** What a test may add to the launch of the window: a video of it, say. */
export type LaunchOptions = Pick<Parameters<typeof electron.launch>[0] & object, 'recordVideo'>;

// Kept in the test process so reloading or closing the renderer cannot erase its findings.
const policyViolations = new WeakMap<Page, string[]>();

/** Starts the app of the session, and before it the session's agent, unless the test has stopped it. */
export async function launchApp(
  session: Session,
  options: LaunchOptions = {},
): Promise<ElectronApplication> {
  await session.needAgent();
  return electron.launch({ args: [...session.appArgs], env: session.env, ...options });
}

export async function openApp(session: Session, options: LaunchOptions = {}): Promise<OpenedApp> {
  const app = await launchApp(session, options);
  return { app, ...(await prepareWindow(app)) };
}

/** The window is ready once its Settings button is there. */
async function settingsButton(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Settings', exact: true }).waitFor();
}

/**
 * Opens the app, waits for `ready` (by default the Settings button), runs `check` on its window
 * and closes the app, whatever the check does. Any `securitypolicyviolation` of the page fails the
 * check.
 */
export async function checkInApp(
  session: Session,
  check: (page: Page) => Promise<void>,
  { ready = settingsButton }: { readonly ready?: (page: Page) => Promise<void> } = {},
): Promise<void> {
  const { app, page } = await openApp(session);
  try {
    await ready(page);
    await check(page);
    await expectNoPolicyViolations(page);
  } finally {
    await app.close();
  }
}

/** The agent's own `status` reply, or undefined when it is not an object. */
export function agentStatus(session: Session): Record<string, unknown> | undefined {
  const status: unknown = JSON.parse(
    execFileSync(agentBinary, ['status'], { env: session.env, encoding: 'utf8' }),
  );
  return isRecord(status) ? status : undefined;
}

/** Whether the agent's own `status` shows `source` switched off; undefined when it lists no such source. */
export function offInAgent(session: Session, source: string): boolean | undefined {
  const connectors = agentStatus(session)?.connectors;
  const entry = isRecord(connectors) ? connectors[source] : undefined;
  return isRecord(entry) ? entry.off === true : undefined;
}

/** Stops the agent and starts it again, as a restart of the machine does. */
export async function restartAgent(session: Session): Promise<void> {
  await session.stopAgent();
  await session.startAgent();
}

async function prepareWindow(
  app: ElectronApplication,
): Promise<Pick<OpenedApp, 'page' | 'output'>> {
  let output = '';
  for (const stream of [app.process().stdout, app.process().stderr]) {
    stream?.on('data', (chunk: Buffer) => {
      output += chunk.toString();
    });
  }
  const page = await app.firstWindow();
  policyViolations.set(page, await listenForPolicyViolations(page));
  await page.reload();
  return { page, output: () => output };
}

/** Opens the Settings page, once the section with this heading is there. */
/** The settings tab that holds the section with each heading; Connection is the one shown first. */
const settingsTabs: Readonly<Record<string, string>> = {
  Connection: 'Connection',
  Chat: 'Model',
  Model: 'Model',
  Dashboard: 'Dashboard',
  'Your data': 'Your data',
};

/** Shows a tab of Settings that is already open. */
export async function openSettingsTab(page: Page, tab: string): Promise<void> {
  await page.getByRole('tab', { name: tab, exact: true }).click();
}

/** Opens Settings and, when the section of `heading` is on another tab, that tab. */
export async function openSettings(page: Page, heading: string): Promise<void> {
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  const tab = settingsTabs[heading];
  if (tab !== undefined) {
    await page.getByRole('tab', { name: tab, exact: true }).click();
  }
  await expect(page.getByRole('heading', { name: heading })).toBeVisible();
  if (heading === 'Connection') {
    await openToolGroups(page);
  }
}

/** The groups of tools start closed, as the design has them: this opens each one. */
export async function openToolGroups(page: Page): Promise<void> {
  const closed = page.locator(
    '[id^="collection-"][id$="-group"] button[aria-expanded="false"]:not([id$="-chats-toggle"])',
  );
  while ((await closed.count()) > 0) {
    await closed.first().click();
  }
}

/**
 * Reports every `securitypolicyviolation` event of the pages of `scope` (one page, or every page
 * of a context) from their next load on, into the list it returns.
 */
async function listenForPolicyViolations(scope: Page | BrowserContext): Promise<string[]> {
  const violations: string[] = [];
  await scope.exposeBinding('reportTestPolicyViolation', (_source, violation: string) => {
    violations.push(violation);
  });
  await scope.addInitScript(() => {
    const report = Reflect.get(window, 'reportTestPolicyViolation') as (
      violation: string,
    ) => Promise<void>;
    document.addEventListener('securitypolicyviolation', (event) => {
      void report(`${event.violatedDirective} ${event.blockedURI}`);
    });
  });
  return violations;
}

/**
 * Listens, in every window the app opens from now on (the first one reloaded under the listener),
 * for `securitypolicyviolation` events, and returns what they raised so far. A page-level listener
 * (`prepareWindow`) is the one that still reports while a window closes; this one also covers
 * windows the app opens later.
 */
export async function recordPolicyViolations(
  app: ElectronApplication,
): Promise<() => readonly string[]> {
  const violations = await listenForPolicyViolations(app.context());
  await (await app.firstWindow()).reload();
  return () => violations;
}

export async function expectNoPolicyViolations(page: Page): Promise<void> {
  expect(policyViolations.get(page), 'Content security policy violations').toEqual([]);
}

/** What this process writes to its output and error streams, from now until `stop`. */
export function captureTestOutput(): { text: () => string; stop: () => void } {
  let text = '';
  const [stdoutWrite, stderrWrite] = [process.stdout.write, process.stderr.write];
  const wrap = (original: typeof process.stdout.write): typeof process.stdout.write =>
    function (this: unknown, chunk: unknown, ...rest: unknown[]): boolean {
      text += String(chunk);
      return Reflect.apply(original, this, [chunk, ...rest]) as boolean;
    };
  process.stdout.write = wrap(process.stdout.write.bind(process.stdout));
  process.stderr.write = wrap(process.stderr.write.bind(process.stderr));
  return {
    text: () => text,
    stop: () => {
      process.stdout.write = stdoutWrite;
      process.stderr.write = stderrWrite;
    },
  };
}

/** Everything on the page that a person could read or a script could reach. */
export async function windowText(page: Page): Promise<string> {
  return page.evaluate(() => {
    const inputs = [...document.querySelectorAll('input')].map(
      (input) => `${input.value}|${input.placeholder}`,
    );
    return [
      document.documentElement.outerHTML,
      document.body.innerText,
      ...inputs,
      JSON.stringify({ ...localStorage }),
      JSON.stringify({ ...sessionStorage }),
    ].join('\n');
  });
}

/**
 * Puts a stand-in in the place of the real agent, which is stopped if it runs and is not started
 * if it does not: starting one unpacks a PostgreSQL. The stand-in answers each request line with
 * `answer` (a fixed reply, or a function of the line), and runs `check` on a new window; any
 * `securitypolicyviolation` of the page fails the check.
 */
export async function withStandIn(
  session: Session,
  answer: string | ((line: string, send: (text: string) => void) => string | Promise<string>),
  check: (page: Page, app: ElectronApplication) => Promise<void>,
  options: LaunchOptions & { readonly allowWindowClose?: boolean } = {},
): Promise<void> {
  const socketPath = agentSocketPath(session.env, process.platform);
  await session.stopAgent();
  mkdirSync(path.dirname(socketPath), { recursive: true });
  rmSync(socketPath, { force: true });
  const server = net.createServer((socket) => {
    socket.on('error', () => undefined);
    if (typeof answer === 'string') {
      socket.end(`${answer}\n`);
      return;
    }
    socket.setEncoding('utf8');
    socket.once('data', (data: string) => {
      // `send` writes a line now, for an answer of many lines that is still going on.
      const send = (text: string): void => {
        socket.write(`${text}\n`);
      };
      void Promise.resolve(answer(data.trim(), send)).then((reply) => {
        socket.end(`${reply}\n`);
      });
    });
  });
  await new Promise<void>((resolve) => server.listen(socketPath, resolve));
  const { allowWindowClose = false, ...launchOptions } = options;
  const { app, page } = await openApp(session, launchOptions);
  try {
    await check(page, app);
    if (!allowWindowClose) {
      expect(page.isClosed(), 'The stand-in window closed unexpectedly').toBe(false);
    }
  } finally {
    try {
      await app.close();
    } finally {
      server.close();
    }
  }
  await expectNoPolicyViolations(page);
}

export const test = base.extend<
  { session: Session; app: ElectronApplication; page: Page },
  { sessionBinary: string }
>({
  // Build once per worker. A cold Cargo build can outlast the first test's timeout.
  sessionBinary: [
    // oxlint-disable-next-line no-empty-pattern
    async ({}, use) => {
      await use(process.platform === 'darwin' ? macTestWorker() : agentBinary);
    },
    { scope: 'worker', timeout: 10 * 60_000 },
  ],
  // The place of a real agent from this repo, with its socket in a private runtime directory and its
  // settings in a private home directory. The agent starts when the app is opened, so a test with a
  // stand-in never starts one.
  session: async ({ sessionBinary }, use) => {
    const mac = process.platform === 'darwin';
    const root = mac
      ? path.join('/private/tmp', `agent-${randomUUID().slice(0, 8)}-${process.pid}`)
      : null;
    if (root) mkdirSync(root, { mode: 0o700 });
    const directory = (name: string): string => {
      if (!root) return mkdtempSync(path.join(tmpdir(), 'cb-' + name + '-'));
      const dir = path.join(root, name);
      mkdirSync(dir, { mode: 0o700 });
      return dir;
    };
    const runtimeDir = directory('run');
    const userDataDir = mkdtempSync(path.join(tmpdir(), 'cb-data-'));
    // The agent reads its settings and looks for its login service in the home directory: a
    // private one keeps a model or a service of the machine running the test out of the page
    // and its screenshots.
    const homeDir = directory('home');
    // The agent also starts its PostgreSQL; its data goes to a throw-away directory.
    const dataHome = directory('data');
    const logDir = mkdtempSync(path.join(tmpdir(), 'cb-log-'));
    // The tools' session files are fake and private, whatever the real ones say on this machine.
    const codexHome = mkdtempSync(path.join(tmpdir(), 'cb-codex-'));
    const claudeHome = mkdtempSync(path.join(tmpdir(), 'cb-claude-'));
    const configHome = root ? directory('config') : path.join(homeDir, '.config');
    const logPath = path.join(logDir, 'agent.log');
    // The person has answered the first-start question and kept the switches as they are: a
    // test that is about the question, or about collection being off, writes its own file.
    const settingsDir =
      process.platform === 'darwin'
        ? path.join(homeDir, 'Library', 'Application Support', 'construct')
        : path.join(configHome, 'construct');
    const settingsFile = path.join(settingsDir, 'settings.json');
    mkdirSync(settingsDir, { recursive: true, mode: 0o700 });
    writeFileSync(settingsFile, JSON.stringify({ version: 1, answered: true }), { mode: 0o600 });
    const env = stringEnv({
      XDG_RUNTIME_DIR: runtimeDir,
      TMPDIR: runtimeDir,
      XDG_DATA_HOME: dataHome,
      HOME: homeDir,
      XDG_CONFIG_HOME: configHome,
      CODEX_HOME: codexHome,
      CLAUDE_CONFIG_DIR: claudeHome,
      // The Browser page opens a site at start; a test that is not about it starts with a blank tab, and reaches no site.
      CONSTRUCT_BROWSER_URL: '',
    });
    let agent: ChildProcess | null = null;
    // Whether the test has started or stopped the agent, so that opening the app leaves it as it is.
    let decided = false;

    const startAgent = async (): Promise<void> => {
      decided = true;
      const log = openSync(logPath, 'a');
      const args = mac
        ? ['--exact', '--ignored', '--nocapture', 'service::worker::fixture']
        : ['run'];
      agent = spawn(sessionBinary, args, {
        env: mac
          ? { ...env, CONSTRUCT_FIXTURE_TMP: '/private/tmp', RUST_MIN_STACK: '8388608' }
          : env,
        stdio: ['ignore', log, log],
      });
      closeSync(log);
      await expect(() => {
        expect(existsSync(agentSocketPath(env, process.platform))).toBe(true);
        execFileSync(agentBinary, ['status'], { env, stdio: 'ignore' });
      }).toPass({ timeout: 10_000 });
    };
    const stopAgent = async (): Promise<void> => {
      decided = true;
      const running = agent;
      if (running === null) {
        return;
      }
      running.kill('SIGTERM');
      // Let the agent stop PostgreSQL before its directories go away.
      if (running.exitCode === null && running.signalCode === null) {
        await new Promise((resolve) => running.once('exit', resolve));
      }
    };

    try {
      await use({
        agent: () => {
          if (agent === null) {
            throw new Error('the agent was never started');
          }
          return agent;
        },
        env,
        homeDir,
        configHome,
        codexHome,
        claudeHome,
        settingsFile,
        workspaceDir: path.join(dataHome, 'construct', 'workspace'),
        recordsDir: path.join(dataHome, 'construct', 'records'),
        appArgs: [appDir, ...launchArgs, `--user-data-dir=${userDataDir}`],
        agentLog: () => (existsSync(logPath) ? readFileSync(logPath, 'utf8') : ''),
        stopAgent,
        startAgent,
        needAgent: async () => {
          if (!decided) {
            await startAgent();
          }
        },
      });
    } finally {
      await stopAgent();
      for (const dir of [
        runtimeDir,
        userDataDir,
        homeDir,
        dataHome,
        logDir,
        codexHome,
        claudeHome,
        ...(root ? [root] : []),
      ]) {
        // Chromium can finish a cache write while its temporary profile is being removed.
        rmSync(dir, { recursive: true, force: true, maxRetries: dir === userDataDir ? 10 : 0 });
      }
    }
  },
  app: async ({ session }, use) => {
    const app = await launchApp(session);
    try {
      await use(app);
    } finally {
      await app.close();
    }
  },
  page: async ({ app }, use) => {
    const { page } = await prepareWindow(app);
    await use(page);
    await expectNoPolicyViolations(page);
  },
});

/** Replaces `shell.openExternal` in the main process with a recorder, and returns what it saw: links and panes of System Settings alike. */
export async function recordOpenedLinks(
  app: ElectronApplication,
): Promise<() => Promise<string[]>> {
  await app.evaluate(({ shell }) => {
    const opened: string[] = [];
    Object.assign(globalThis, { openedLinks: opened });
    shell.openExternal = (address: string) => {
      opened.push(address);
      return Promise.resolve();
    };
  });
  return () => app.evaluate(() => Reflect.get(globalThis, 'openedLinks') as string[]);
}

/**
 * Stops every request of the link panel's page before it leaves the machine, and returns the
 * addresses the panel was asked to open.
 */
export async function recordPanelLinks(app: ElectronApplication): Promise<() => Promise<string[]>> {
  await app.evaluate(({ session }) => {
    const asked: string[] = [];
    Object.assign(globalThis, { panelLinks: asked });
    session.fromPartition('persist:links').webRequest.onBeforeRequest((details, callback) => {
      if (details.resourceType === 'mainFrame') {
        asked.push(details.url);
      }
      callback({ cancel: true });
    });
  });
  return () => app.evaluate(() => Reflect.get(globalThis, 'panelLinks') as string[]);
}

/** A navigation of a page, and whether the product's guard stopped it. */
export interface RecordedNavigation {
  readonly event: 'will-navigate' | 'will-redirect';
  readonly url: string;
  readonly prevented: boolean;
}

/**
 * Listens, after the product's own listeners, to the navigations of the page whose address starts
 * with `base`, and returns them: `prevented` says what the product's guard did.
 */
export async function recordNavigations(
  app: ElectronApplication,
  base: string,
): Promise<() => Promise<RecordedNavigation[]>> {
  await app.evaluate(({ webContents }, base) => {
    const seen: { event: string; url: string; prevented: boolean }[] = [];
    Object.assign(globalThis, { navigations: seen });
    const contents = webContents.getAllWebContents().find((c) => c.getURL().startsWith(base));
    if (contents === undefined) {
      throw new Error(`no page at ${base}`);
    }
    const record =
      (name: string) =>
      (event: { url: string; defaultPrevented: boolean }): void => {
        seen.push({ event: name, url: event.url, prevented: event.defaultPrevented });
      };
    contents.on('will-navigate', record('will-navigate'));
    contents.on('will-redirect', record('will-redirect'));
  }, base);
  return () => app.evaluate(() => Reflect.get(globalThis, 'navigations') as RecordedNavigation[]);
}

/**
 * Listens, after the product's own listener, to the downloads of the session of `partition`:
 * offers each a place in `dir` to save to, as a person's choice would, and returns whether each
 * was stopped.
 */
export async function recordDownloads(
  app: ElectronApplication,
  partition: string,
  dir: string,
): Promise<() => Promise<boolean[]>> {
  await app.evaluate(
    ({ session }, { partition, dir }) => {
      const seen: boolean[] = [];
      Object.assign(globalThis, { downloads: seen });
      session.fromPartition(partition).on('will-download', (event, item) => {
        seen.push(event.defaultPrevented);
        item.setSavePath(`${dir}/report.txt`);
      });
    },
    { partition, dir },
  );
  return () => app.evaluate(() => Reflect.get(globalThis, 'downloads') as boolean[]);
}

/** The line the agent answers on its socket when it runs, with `fields` added or replaced. */
export function runningReply(fields: Record<string, unknown>): string {
  return JSON.stringify({
    status: 'running',
    version: '0.1.0',
    pid: 42,
    model: 'example-model',
    ...fields,
  });
}

export function secondsAgo(seconds: number): string {
  return new Date(Date.now() - seconds * 1000).toISOString();
}

/**
 * The space, in pixels, between the last block of the open page, scrolled to its end, and the "Ask
 * Construct" bar that floats over its foot; less than zero when the bar covers the block.
 */
export async function roomOverAskBar(page: Page): Promise<number> {
  return page.evaluate(() => {
    const frame = document.querySelector('main > div > div');
    const blocks = [...(frame?.lastElementChild?.children ?? [])]
      .map((block) => block.getBoundingClientRect())
      .filter((box) => box.height > 0);
    const bar = document.querySelector('#ask-bar > *');
    if (frame === null || blocks.length === 0 || bar === null) {
      throw new Error('the page has no block, or no bar');
    }
    const below = frame.scrollHeight - frame.clientHeight - frame.scrollTop;
    const root = document.documentElement;
    const rest = root.scrollHeight - root.clientHeight - root.scrollTop;
    const end = Math.max(...blocks.map((box) => box.bottom)) - below - rest;
    return bar.getBoundingClientRect().top - end;
  });
}

/** Closes the chat column, for a test that looks at the room a page has. */
export async function closeChat(page: Page): Promise<void> {
  const dock = page.locator('#chat-dock');
  // A chat that was closed stays closed in the next window of the same profile, so a test that
  // opens the app again in its session finds it closed already.
  await expect(dock).toHaveAttribute('data-mode', /^(side|closed)$/);
  if ((await dock.getAttribute('data-mode')) === 'side') {
    await page.locator('#chat-close').click();
  }
  await expect(dock).toHaveAttribute('data-mode', 'closed');
  // The page takes the room back and its grid follows; measuring in the middle of that is noise.
  await page.waitForTimeout(500);
}
