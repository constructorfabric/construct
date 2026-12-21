import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { _electron as electron, expect, test } from '@playwright/test';
import { appDir, gate, recordPolicyViolations, runningReply, stringEnv } from './fixtures';
import { settingsReply } from './dashboard-shared';
import { fillOnboarding, newHost, openMemory } from './memory-host';
import type { VaultStatus } from '../src/vault-protocol';

test.skip(process.platform !== 'darwin', 'The encrypted memory backend currently ships on macOS.');

function listen(
  file: string,
  reply: (line: string) => string | Promise<string>,
): Promise<net.Server> {
  return new Promise((resolve, reject) => {
    const server = net.createServer((socket) => {
      socket.on('error', () => undefined);
      socket.setEncoding('utf8');
      socket.once('data', (data: string) => {
        void Promise.resolve(reply(data.trim())).then((line) => socket.end(line + '\n'));
      });
    });
    server.once('error', reject);
    server.listen(file, () => resolve(server));
  });
}

test('one unlock opens both groups and switching in Memory never reauthenticates', () =>
  exercise('protected'));
test('Not now opens an empty install without the lock controls', () => exercise('fresh'));
test('an existing encrypted profile keeps protection when opt-out is cancelled', () =>
  exercise('upgrade'));

async function exercise(mode: 'protected' | 'fresh' | 'upgrade'): Promise<void> {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  const calls: string[] = [];
  let state: VaultStatus = {
    state: 'locked',
    existing: mode === 'upgrade',
    privacy: { enabled: true, asked: false, minutes: 10 },
  };
  let deny = mode !== 'fresh';
  const startup = gate();
  const opening = gate();
  const settings = gate();
  const control = await listen(path.join(sockets, 'vault.sock'), async (line) => {
    if (mode === 'fresh' && line === 'memory-lock-status') await startup.promise;
    if (mode === 'fresh' && line === 'memory-unlock') await opening.promise;
    calls.push(line);
    if (deny && (line === 'memory-unlock' || line.startsWith('memory-privacy '))) {
      deny = false;
      return JSON.stringify({ ...state, error: 'Cancelled' });
    }
    if (line.startsWith('memory-privacy ')) {
      const { enabled, minutes } = JSON.parse(line.slice('memory-privacy '.length)) as {
        enabled: boolean;
        minutes: number;
      };
      state = { ...state, privacy: { enabled, minutes, asked: true } };
    }
    if (line === 'memory-lock') state = { ...state, state: 'locked' };
    if (line === 'memory-unlock')
      state = {
        ...state,
        state: 'unlocked',
        privacy: {
          asked: true,
          enabled: state.privacy?.enabled ?? true,
          minutes: state.privacy?.minutes ?? 10,
        },
      };
    return JSON.stringify(state);
  });
  const reads: string[] = [];
  let answered = mode === 'upgrade';
  const worker = await listen(path.join(sockets, 'agent.sock'), async (line) => {
    reads.push(line);
    if (mode === 'fresh' && line === 'settings-get') await settings.promise;
    if (line === 'status') return runningReply(mode === 'fresh' ? { model: 'not set' } : {});
    if (line.startsWith('settings-set')) answered = true;
    if (line.startsWith('settings-'))
      return settingsReply(true, { supported: true, on: false }, false, { answered });
    return '{"error":"test"}';
  });
  const env = stringEnv({
    HOME: root,
    TMPDIR: root,
    XDG_DATA_HOME: root,
    CONSTRUCT_TEST_VAULT: '1',
    CONSTRUCT_BROWSER_URL: '',
    CONSTRUCT_AGENT_REGISTER: '0',
  });
  const host = newHost({ env });
  fillOnboarding(host);
  try {
    const app = await electron.launch({
      args: [appDir, '--no-sandbox', '--user-data-dir=' + path.join(root, 'data')],
      env,
    });
    try {
      const violations = await recordPolicyViolations(app);
      const page = await app.firstWindow();
      const welcome = page.getByRole('dialog', { name: 'Keep your memory private' });
      const starting = page.getByRole('status', { name: 'Starting Construct…' });
      if (mode === 'fresh') {
        await expect(starting).toBeVisible();
        await expect(page.getByRole('alert')).toHaveCount(0);
        startup.release();
      }
      await expect(welcome).toBeVisible();
      host.announce();
      expect(reads).toEqual([]);
      if (mode === 'fresh') {
        await welcome.getByRole('button', { name: 'Not now' }).click();
        await expect(starting).toBeVisible();
        await expect(page.getByText('Unlocking memory…')).toHaveCount(0);
        await expect(page.locator('#unlock-construct')).toHaveCount(0);
        opening.release();
        await expect.poll(() => reads.includes('settings-get')).toBe(true);
        await expect(starting).toBeVisible();
        await expect(page.locator('#sidebar')).toHaveCount(0);
        settings.release();
        await expect(page.locator('#onboarding-start')).toBeVisible();
        await expect(page.locator('#memory-lock, #chat-no-model')).toHaveCount(0);
        expect(host.urls.some((url) => url.includes('/profile'))).toBe(false);
        await page.locator('label#onboarding-start-yes').click();
        await page.locator('#onboarding-start-continue').click();
        await page.locator('label#consent-codex').click();
        await page.locator('#consent-allow').click();
        await expect(page.locator('#onboarding-model')).toBeVisible();
        expect(reads.some((line) => line.startsWith('dashboard-setup-start'))).toBe(false);
        await page.locator('#onboarding-skip-read').click();
        await expect(page.locator('#memory-cards')).toContainText('Q1 roadmap');
        expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
          'memory-privacy {"enabled":false,"minutes":10}',
          'memory-unlock',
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
      await page.locator('label#onboarding-start-yes').click();
      await page.locator('#onboarding-start-continue').click();
      await page.locator('label#consent-codex').click();
      await page.locator('#consent-allow').click();
      await expect.poll(() => answered).toBe(true);
      await expect(page.locator('#memory-lock')).toHaveAccessibleName('Lock Construct');
      await expect(page.locator('#memory-switch, #memory-space')).toHaveCount(0);
      const work = page.getByRole('button', { name: 'Work', exact: true });
      const personal = page.getByRole('button', { name: 'Personal', exact: true });
      await expect(work).toHaveCount(0);
      await expect(personal).toHaveCount(0);
      await openMemory(page).click();
      await personal.click();
      await expect(page.locator('#memory-cards')).toContainText('Mia');
      await work.click();
      await expect(page.locator('#memory-cards')).toContainText('Q1 roadmap');
      await expect(page.locator('#memory-cards')).not.toContainText('Mia');
      expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
        'memory-unlock',
        'memory-unlock',
      ]);
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(work).toHaveCount(0);
      await expect(personal).toHaveCount(0);
      await expect(page.locator('#memory-route-codex')).toHaveCount(0);
      await page.getByRole('tab', { name: 'Privacy' }).click();
      const idle = page.locator('#privacy-idle');
      await expect(idle).toHaveValue('10');
      await idle.selectOption('5');
      await expect.poll(() => state.privacy?.minutes).toBe(5);
      await page.locator('#privacy-now').click();
      await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      await expect(page.getByText('Use Touch ID or your Mac password to continue.')).toBeVisible();
      await expect(work).toHaveCount(0);
      await expect(personal).toHaveCount(0);
      await expect(page.getByText(/earlier memory/i)).toHaveCount(0);
      await page.getByRole('button', { name: 'Use password instead' }).click();
      await page.locator('#memory-lock').click();
      await page.locator('#unlock-construct').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      await openMemory(page).click();
      await expect(page.locator('#memory-cards')).toContainText('Q1 roadmap');
      await personal.click();
      await expect(page.locator('#memory-cards')).toContainText('Mia');
      await expect(page.locator('#memory-cards')).not.toContainText('Q1 roadmap');
      await app.evaluate(({ BrowserWindow }) => {
        const [window] = BrowserWindow.getAllWindows();
        if (!window) throw new Error('missing main window');
        const contents = window.webContents;
        contents.sendInputEvent({ type: 'keyDown', keyCode: 'L', modifiers: ['meta', 'shift'] });
        contents.sendInputEvent({ type: 'keyUp', keyCode: 'L', modifiers: ['meta', 'shift'] });
      });
      await expect(page.locator('#unlock-construct')).toBeVisible();
      await page.locator('#unlock-construct').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      await app.evaluate(({ powerMonitor }) => {
        powerMonitor.emit('lock-screen');
      });
      await expect(page.locator('#unlock-construct')).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
        'memory-unlock',
        'memory-unlock',
        'memory-privacy {"enabled":true,"minutes":5}',
        'memory-lock',
        'memory-unlock',
        'memory-lock',
        'memory-unlock',
        'memory-lock',
        'memory-unlock',
        'memory-lock',
      ]);
      await page.locator('#unlock-construct').click();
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
    startup.release();
    opening.release();
    settings.release();
    await host.stop();
    control.close();
    worker.close();
    rmSync(root, { recursive: true, force: true });
  }
}
