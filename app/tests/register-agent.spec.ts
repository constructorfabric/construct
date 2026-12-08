import { execFileSync } from 'node:child_process';
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { _electron as electron, expect, test } from '@playwright/test';
import { TEST_RUN_VARIABLE, agentBinaryPath, shouldRegisterAgent } from '../src/agent-service';
import { screenshotBothThemes } from './screenshots';

const appDir = path.resolve(__dirname, '..');
const agentBinary = path.resolve(appDir, '..', 'target', 'release', 'construct-agent');
const launchArgs = ['--no-sandbox'];

function stringEnv(extra: Record<string, string>): Record<string, string> {
  const merged: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined) {
      merged[key] = value;
    }
  }
  return { ...merged, ...extra };
}

test.describe('where the agent is', () => {
  test('an installed app uses the binary in its resources', () => {
    expect(
      agentBinaryPath({ packaged: true, resourcesPath: '/opt/App/resources', appPath: '/x' }),
    ).toBe(path.join('/opt/App/resources', 'construct-agent'));
  });

  test('a development run uses the cargo output', () => {
    expect(
      agentBinaryPath({ packaged: false, resourcesPath: '/x', appPath: '/src/construct/app' }),
    ).toBe(path.join('/src/construct', 'target', 'release', 'construct-agent'));
  });

  test('only an installed app, or a development run that asks, registers the agent', () => {
    expect(shouldRegisterAgent(true, {})).toBe(true);
    expect(shouldRegisterAgent(false, {})).toBe(false);
    expect(shouldRegisterAgent(false, { CONSTRUCT_AGENT_REGISTER: '1' })).toBe(true);
  });
});

const onMac = process.platform === 'darwin';

type Sandbox = {
  /** What the stand-in service tool was asked, one call a line. */
  readonly toolLog: string;
  readonly runtimeDir: string;
  /** The file a registration writes: the systemd unit, or on a Mac the `LaunchAgent` plist. */
  readonly registration: string;
  readonly env: Record<string, string>;
};

// Nothing a run does reaches the person's own login service. `HOME` is a private directory, so the
// plist lands in its `Library/LaunchAgents` and the unit in its `XDG_CONFIG_HOME`; the service
// tool, `launchctl` on a Mac and `systemctl` elsewhere, is a script that only writes down its
// arguments. The app refuses to register in a test run that is set up any other way.
function makeSandbox(startAgentOnEnable = false): Sandbox {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-reg-'));
  const bin = path.join(root, 'bin');
  const toolLog = path.join(root, 'service-tool.log');
  const home = path.join(root, 'home');
  const configHome = path.join(root, 'config');
  const runtimeDir = path.join(root, 'run');
  execFileSync('mkdir', [bin, runtimeDir, home]);
  // Like a first install: nothing is loaded yet (`print` and `bootout` fail) and `bootstrap` loads the job.
  const launchctl = `case "$1" in bootstrap) exit 0 ;; *) exit 1 ;; esac\n`;
  // Like systemd, `enable --now` starts the agent as a process of its own, not a child of the caller
  // and without the caller's open files (Playwright waits for the app's pipes to close, and
  // Electron leaves many of them open in its children).
  const systemctl = startAgentOnEnable
    ? `case "$*" in *"enable --now"*) ( for f in /proc/self/fd/*; do n=\${f##*/}; [ "$n" -gt 2 ] && eval "exec $n>&-"; done; exec setsid "${agentBinary}" run ) </dev/null >/dev/null 2>&1 & ;; esac\n`
    : '';
  const tool = path.join(bin, onMac ? 'launchctl' : 'systemctl');
  writeFileSync(tool, `#!/bin/bash\necho "$@" >> "${toolLog}"\n${onMac ? launchctl : systemctl}`);
  chmodSync(tool, 0o755);
  return {
    toolLog,
    runtimeDir,
    registration: onMac
      ? path.join(home, 'Library', 'LaunchAgents', 'cf.construct.agent.plist')
      : path.join(configHome, 'systemd', 'user', 'construct-agent.service'),
    env: stringEnv({
      PATH: `${bin}:${process.env.PATH ?? ''}`,
      HOME: home,
      XDG_CONFIG_HOME: configHome,
      XDG_RUNTIME_DIR: runtimeDir,
      [TEST_RUN_VARIABLE]: '1',
    }),
  };
}

const toolCalls = (sandbox: Sandbox) =>
  existsSync(sandbox.toolLog) ? readFileSync(sandbox.toolLog, 'utf8') : '';

test('a development run that asks registers the agent with this repo’s binary', async () => {
  const sandbox = makeSandbox();
  const userData = mkdtempSync(path.join(tmpdir(), 'cb-data-'));
  const app = await electron.launch({
    args: [appDir, ...launchArgs, `--user-data-dir=${userData}`],
    env: { ...sandbox.env, CONSTRUCT_AGENT_REGISTER: '1' },
  });
  try {
    // The service tool is called after the registration is written.
    await expect
      .poll(() => toolCalls(sandbox))
      .toContain(
        onMac
          ? `bootstrap gui/${process.getuid?.()} ${sandbox.registration}`
          : '--user enable --now construct-agent.service',
      );
    expect(readFileSync(sandbox.registration, 'utf8')).toContain(
      onMac ? `<string>${agentBinary}</string>` : `ExecStart="${agentBinary}" run`,
    );
  } finally {
    await app.close();
    rmSync(path.dirname(sandbox.toolLog), { recursive: true, force: true });
    rmSync(userData, { recursive: true, force: true });
  }
});

test('a plain development run registers nothing', async () => {
  const sandbox = makeSandbox();
  const userData = mkdtempSync(path.join(tmpdir(), 'cb-data-'));
  const app = await electron.launch({
    args: [appDir, ...launchArgs, `--user-data-dir=${userData}`],
    env: sandbox.env,
  });
  try {
    const window = await app.firstWindow();
    await window.getByRole('button', { name: 'Status', exact: true }).click();
    await expect(window.locator('#agent-status')).toBeVisible();
    expect(existsSync(sandbox.registration)).toBe(false);
    expect(existsSync(sandbox.toolLog)).toBe(false);
  } finally {
    await app.close();
    rmSync(path.dirname(sandbox.toolLog), { recursive: true, force: true });
    rmSync(userData, { recursive: true, force: true });
  }
});

test('the app registers the agent, shows it, and leaves it running when it quits', async () => {
  // The stand-in `systemctl` starts the agent; a stand-in `launchctl` would have to start it on a Mac
  // with its own `HOME`, database and all, which this test does not take on.
  test.skip(onMac, 'only the stand-in systemctl starts the agent');
  const sandbox = makeSandbox(true);
  const userData = mkdtempSync(path.join(tmpdir(), 'cb-data-'));
  const status = () =>
    JSON.parse(execFileSync(agentBinary, ['status'], { env: sandbox.env, encoding: 'utf8' })) as {
      pid: number;
    };
  const app = await electron.launch({
    args: [appDir, ...launchArgs, `--user-data-dir=${userData}`],
    env: { ...sandbox.env, CONSTRUCT_AGENT_REGISTER: '1' },
  });
  let agentPid: number | undefined;
  try {
    // The app's registration made the (fake) service manager start the agent.
    await expect.poll(() => existsSync(sandbox.registration)).toBe(true);
    await expect(() => {
      agentPid = status().pid;
    }).toPass({ timeout: 10_000 });

    const page = await app.firstWindow();
    // The first-start question gives the whole page to the chat once it is asked; a page opened
    // before that is hidden by it, so the page is opened after the app has settled. An app that
    // never settles (the agent's settings cannot be read) or never sets the attribute is not waited
    // for: the page is opened as it was, and the checks below say what is wrong.
    await expect(page.locator('html'))
      .not.toHaveAttribute('data-consent-question', 'pending', { timeout: 20_000 })
      .catch(() => undefined);
    await page.getByRole('button', { name: 'Status', exact: true }).click();
    const block = page.locator('#start-at-login');
    await expect(block).toHaveText('On', { timeout: 20_000 });
    await expect(block).toHaveAttribute('data-state', 'registered');
    await screenshotBothThemes(page, 'start-at-login-registered');

    await app.close();
    expect(status().pid).toBe(agentPid);
  } finally {
    if (agentPid !== undefined) {
      process.kill(agentPid, 'SIGTERM');
    }
    rmSync(path.dirname(sandbox.toolLog), { recursive: true, force: true });
    rmSync(userData, { recursive: true, force: true });
  }
});
