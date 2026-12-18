import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { _electron as electron, expect, test } from '@playwright/test';
import { appDir, recordPolicyViolations, runningReply, stringEnv } from './fixtures';
import { settingsReply } from './dashboard-shared';
import type { Routes, VaultStatus } from '../src/vault-protocol';

test.skip(process.platform !== 'darwin', 'The encrypted memory backend currently ships on macOS.');

function listen(file: string, reply: (line: string) => string): Promise<net.Server> {
  return new Promise((resolve, reject) => {
    const server = net.createServer((socket) => {
      socket.on('error', () => undefined);
      socket.setEncoding('utf8');
      socket.once('data', (data: string) => socket.end(reply(data.trim()) + '\n'));
    });
    server.once('error', reject);
    server.listen(file, () => resolve(server));
  });
}

test('a locked window protects both spaces and review never opens agent views', () =>
  exercise('migration'));
test('Not now opens an empty install without the lock controls', () => exercise('fresh'));
test('an existing encrypted profile keeps protection when opt-out is cancelled', () =>
  exercise('upgrade'));

async function exercise(mode: 'migration' | 'fresh' | 'upgrade'): Promise<void> {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  const calls: string[] = [];
  let state: VaultStatus = {
    state: 'locked',
    migration: mode === 'migration',
    existing: mode === 'upgrade',
    routes: {},
    space: null,
    privacy: { enabled: true, asked: false, minutes: 10 },
  };
  let deny = mode !== 'fresh';
  const control = await listen(path.join(sockets, 'vault.sock'), (line) => {
    calls.push(line);
    if (line.startsWith('memory-privacy ')) {
      if (deny) {
        deny = false;
        return JSON.stringify({ ...state, error: 'Cancelled' });
      }
      const { enabled, minutes } = JSON.parse(line.slice('memory-privacy '.length)) as {
        enabled: boolean;
        minutes: number;
      };
      state = { ...state, privacy: { enabled, minutes, asked: true } };
    }
    if (line === 'memory-migrate') state = { ...state, migration: false, archive: true };
    if (line === 'memory-review')
      state = {
        ...state,
        state: 'unlocked',
        space: 'review',
        archivePath: '/private/tmp/fake-review',
      };
    if (line === 'memory-lock')
      state = { ...state, state: 'locked', space: null, archivePath: undefined };
    if (line.startsWith('memory-unlock '))
      state = {
        ...state,
        state: 'unlocked',
        space: line.includes('work') ? 'work' : 'personal',
        privacy: {
          asked: true,
          enabled: state.privacy?.enabled ?? true,
          minutes: state.privacy?.minutes ?? 10,
        },
      };
    if (line.startsWith('memory-routes ')) {
      const routes = JSON.parse(line.slice('memory-routes '.length)) as Routes;
      state = { ...state, routes, owners: { ...state.owners, ...routes } };
    }
    return JSON.stringify(state);
  });
  const reads: string[] = [];
  let answered = mode !== 'migration';
  const worker = await listen(path.join(sockets, 'agent.sock'), (line) => {
    reads.push(line);
    if (line === 'status') return runningReply({});
    if (line.startsWith('settings-set')) answered = true;
    if (line.startsWith('settings-'))
      return settingsReply(true, { supported: true, on: false }, false, { answered });
    return '{"error":"test"}';
  });
  try {
    const app = await electron.launch({
      args: [appDir, '--no-sandbox', '--user-data-dir=' + path.join(root, 'data')],
      env: stringEnv({
        HOME: root,
        TMPDIR: root,
        XDG_DATA_HOME: root,
        CONSTRUCT_TEST_VAULT: '1',
        CONSTRUCT_BROWSER_URL: '',
        CONSTRUCT_AGENT_REGISTER: '0',
      }),
    });
    try {
      const violations = await recordPolicyViolations(app);
      const page = await app.firstWindow();
      const welcome = page.getByRole('dialog', { name: 'Keep your memory private' });
      await expect(welcome).toBeVisible();
      if (mode === 'fresh') {
        await welcome.getByRole('button', { name: 'Not now' }).click();
        await expect(page.locator('#memory-switch')).toBeVisible();
        await expect(page.locator('#memory-lock')).toHaveCount(0);
        expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
          'memory-privacy {"enabled":false,"minutes":10}',
          'memory-unlock {"space":"work"}',
        ]);
        return;
      }
      if (mode === 'upgrade') {
        await expect(welcome.getByText(/already locks your memory/)).toBeVisible();
        await welcome.getByRole('button', { name: 'Not now' }).click();
        await expect(welcome.getByRole('alert')).toBeVisible();
        expect(reads).toEqual([]);
        await welcome.getByRole('button', { name: 'Turn on Touch ID' }).click();
        await page.locator('#memory-lock').click();
        await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
        await expect(welcome).toHaveCount(0);
        return;
      }
      await welcome.getByRole('button', { name: 'Turn on Touch ID' }).click();
      await expect(welcome.getByRole('alert')).toBeVisible();
      await welcome.getByRole('button', { name: 'Turn on Touch ID' }).click();
      await page.getByRole('button', { name: 'Encrypt existing memory' }).click();
      await page.getByRole('button', { name: 'Unlock earlier memory' }).click();
      await expect(page.getByText('/private/tmp/fake-review')).toBeVisible();
      await page.getByRole('button', { name: 'Lock archive' }).click();
      await expect(page.locator('#unlock-work')).toBeVisible();
      expect(reads).toEqual([]);
      await page.locator('#unlock-work').click();
      await page.locator('label#onboarding-start-yes').click();
      await page.locator('#onboarding-start-continue').click();
      await page.locator('label#consent-codex').click();
      await page.locator('#consent-allow').click();
      await expect.poll(() => answered).toBe(true);
      await expect.poll(() => state.routes.codex).toBe('work');
      await page.getByRole('button', { name: 'Switch to Personal' }).click();
      await expect(page.locator('#memory-lock')).toHaveAccessibleName('Lock Construct');
      await expect(page.locator('#memory-switch')).toContainText('Switch to Work');
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(page.locator('#memory-route-codex')).toHaveValue('work');
      await expect(page.locator('#memory-route-codex option[value="personal"]')).toBeDisabled();
      await page.getByRole('tab', { name: 'Privacy' }).click();
      const idle = page.locator('#privacy-idle');
      await expect(idle).toHaveValue('10');
      await idle.selectOption('5');
      await expect.poll(() => state.privacy?.minutes).toBe(5);
      await page.locator('#privacy-now').click();
      await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      await page.getByRole('button', { name: 'Use password instead' }).click();
      await page.locator('#memory-lock').click();
      await page.locator('#unlock-personal').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      await app.evaluate(({ BrowserWindow }) => {
        const [window] = BrowserWindow.getAllWindows();
        if (!window) throw new Error('missing main window');
        const contents = window.webContents;
        contents.sendInputEvent({ type: 'keyDown', keyCode: 'L', modifiers: ['meta', 'shift'] });
        contents.sendInputEvent({ type: 'keyUp', keyCode: 'L', modifiers: ['meta', 'shift'] });
      });
      await expect(page.locator('#unlock-personal')).toBeVisible();
      await page.locator('#unlock-personal').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      await app.evaluate(({ powerMonitor }) => {
        powerMonitor.emit('lock-screen');
      });
      await expect(page.locator('#unlock-personal')).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
        'memory-privacy {"enabled":true,"minutes":10}',
        'memory-privacy {"enabled":true,"minutes":10}',
        'memory-migrate',
        'memory-review',
        'memory-lock',
        'memory-unlock {"space":"work"}',
        'memory-routes {"codex":"work"}',
        'memory-lock',
        'memory-unlock {"space":"personal"}',
        'memory-privacy {"enabled":true,"minutes":5}',
        'memory-lock',
        'memory-unlock {"space":"personal"}',
        'memory-lock',
        'memory-unlock {"space":"personal"}',
        'memory-lock',
        'memory-unlock {"space":"personal"}',
        'memory-lock',
      ]);
      await page.locator('#unlock-personal').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await page.getByRole('tab', { name: 'Privacy' }).click();
      await expect(idle).toHaveValue('5');
      const toggle = page.getByRole('switch', { name: 'Require Touch ID' });
      deny = true;
      await toggle.click();
      await expect(page.getByText('Your privacy settings didn’t change. Try again.')).toBeVisible();
      await expect(toggle).toBeChecked();
      await toggle.click();
      await expect(toggle).not.toBeChecked();
      await expect(idle).toBeDisabled();
      await expect(page.locator('#memory-lock')).toHaveCount(0);
      await expect(page.locator('#privacy-now')).toBeDisabled();
      await toggle.click();
      await expect(toggle).toBeChecked();
      await expect(page.locator('#memory-lock')).toBeVisible();
      expect(violations()).toEqual([]);
    } finally {
      await app.close();
    }
    expect(state.state).toBe('locked');
  } finally {
    control.close();
    worker.close();
    rmSync(root, { recursive: true, force: true });
  }
}
