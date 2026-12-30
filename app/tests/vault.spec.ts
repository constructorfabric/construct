import { once } from 'node:events';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { _electron as electron, expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { appDir, gate, recordPolicyViolations, runningReply, stringEnv } from './fixtures';
import { settingsReply } from './dashboard-shared';
import { fillOnboarding, newHost, openMemory } from './memory-host';
import type { VaultStatus } from '../src/vault-protocol';

test.skip(process.platform !== 'darwin', 'The encrypted memory backend currently ships on macOS.');

// Playwright input does not reset macOS's idle clock on an unattended runner.
async function setIdleSeconds(app: ElectronApplication, seconds: number): Promise<void> {
  await app.evaluate(({ powerMonitor }, value) => {
    powerMonitor.getSystemIdleTime = () => value;
  }, seconds);
}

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

test('close hides immediately and activation waits for a fresh locked window', () =>
  exerciseClose('reopen'));
test('quit during close shares one lock and waits for phone pairing in the background', () =>
  exerciseClose('quit'));
test('quit hides immediately and a failed eject brings back a safe retry screen', () =>
  exerciseClose('failure'));
test('locked workspaces refuse private calls, close feedback and defer system links', () =>
  exerciseClose('links'));

async function exerciseLinks(app: ElectronApplication, page: Page): Promise<void> {
  const requests: string[] = [];
  const site = createServer((request, response) => {
    requests.push(request.url ?? '');
    response.end('local browser test');
  });
  site.listen(0, '127.0.0.1');
  await once(site, 'listening');
  try {
    const address = site.address();
    if (!address || typeof address === 'string') throw new Error('missing test port');
    const origin = 'http://127.0.0.1:' + address.port;
    const unlock = page.locator('#unlock-construct');
    for (const path of ['/first', '/second']) {
      await expect(unlock).toBeVisible();
      const url = origin + path;
      const visible = await app.evaluate(({ app, BrowserWindow, Menu }, url) => {
        const item = Menu.getApplicationMenu()?.getMenuItemById('send-feedback');
        app.emit('open-url', { preventDefault: () => undefined }, url);
        return {
          menu: item?.enabled,
          windows: BrowserWindow.getAllWindows().length,
          views: BrowserWindow.getAllWindows()[0]?.contentView.children.length,
        };
      }, url);
      expect(visible).toEqual({ menu: false, windows: 1, views: 0 });
      const denied = await page.evaluate(async (url) => {
        const api = window.constructAgent;
        await api.openFeedback();
        const box = { x: 0, y: 0, width: 200, height: 100 };
        const results = await Promise.allSettled([
          api.getMemoryProfile(),
          api.getSettings(),
          api.showBrowser(box),
          api.openInBrowser(url),
          api.openInPanel(url),
          api.showGlasshouse(box),
        ]);
        return results.every((result) => result.status === 'rejected');
      }, url);
      expect(denied).toBe(true);
      const feedback = await page.evaluate(async () => {
        const api = window.constructAgent;
        return Promise.all([
          api.getFeedbackDraft(),
          api.getFeedbackPicture(),
          api.getFeedbackContext(),
        ]);
      });
      expect(feedback).toEqual([null, null, null]);
      expect(await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length)).toBe(
        1,
      );
      expect(requests).not.toContain(path);
      await unlock.click();
      await expect(page.locator('#browser-address')).toHaveValue(url);
      await expect.poll(() => requests.filter((request) => request === path)).toHaveLength(1);
      await expect(page.locator('#browser-tabs > li:not(:last-child)')).toHaveCount(1);
      if (path === '/first') {
        await page.evaluate(() => window.constructAgent.openFeedback());
        // Playwright also reports the browser tab as a window.
        const feedbackForm = () =>
          app.windows().find((window) => window.url().endsWith('#feedback'));
        await expect.poll(feedbackForm).toBeDefined();
        const form = feedbackForm();
        if (!form) throw new Error('feedback window closed before editing');
        await form.getByLabel('Your feedback').fill('Private draft');
        await expect
          .poll(() =>
            form.evaluate(async () => (await window.constructAgent.getFeedbackDraft())?.text),
          )
          .toBe('Private draft');
        const count = await app.evaluate(({ BrowserWindow, powerMonitor }) => {
          const count = BrowserWindow.getAllWindows().length;
          powerMonitor.emit('lock-screen');
          return count;
        });
        expect(count).toBe(2);
      } else {
        // The second session should also close on the configured idle limit.
        await setIdleSeconds(app, 10 * 60);
        await expect(unlock).toBeVisible();
        await expect(page.locator('#browser-address')).toHaveCount(0);
      }
    }
  } finally {
    site.close();
  }
}

async function exerciseClose(mode: 'reopen' | 'quit' | 'failure' | 'links'): Promise<void> {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  const lock = gate();
  const pairing = gate();
  let locks = 0;
  let closes = 0;
  let state: VaultStatus = {
    state: 'locked',
    privacy: { enabled: true, asked: true, minutes: 10 },
  };
  const control = await listen(path.join(sockets, 'vault.sock'), async (line) => {
    if (line === 'memory-unlock') state = { ...state, state: 'unlocked' };
    if (line === 'memory-lock') {
      locks++;
      await lock.promise;
      state =
        mode === 'failure' && locks === 1
          ? { state: 'error', error: 'busy' }
          : { ...state, state: 'locked', error: undefined };
    }
    return JSON.stringify(state);
  });
  const worker = await listen(path.join(sockets, 'agent.sock'), (line) => {
    if (line === 'status') return runningReply({});
    if (line === 'settings-get') return settingsReply(true);
    if (line === 'phone-pairing-open')
      return JSON.stringify({
        payload: 'construct-pair://192.0.2.1:1234?v=1&fp=example&s=example',
        code: '12345678',
        address: '192.0.2.1:1234',
        expires_in: 300,
      });
    if (line === 'phone-pairing-close') {
      closes++;
      return pairing.promise.then(() => '{"ok":true}');
    }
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
      const page = await app.firstWindow();
      await setIdleSeconds(app, 0);
      if (mode === 'links') {
        lock.release();
        await exerciseLinks(app, page);
        return;
      }
      await page.locator('#unlock-construct').click();
      await expect(page.locator('#memory-lock')).toBeVisible();
      if (mode === 'quit') {
        expect(
          await page.evaluate(async () => (await window.constructAgent.openPhonePairing()).ok),
        ).toBe(true);
      }
      const exit = mode === 'quit' ? once(app.process(), 'exit') : undefined;
      const hidden = await app.evaluate(({ app, BrowserWindow, dialog, powerMonitor }, mode) => {
        dialog.showErrorBox = () => undefined;
        const [window] = BrowserWindow.getAllWindows();
        if (!window) throw new Error('missing main window');
        if (mode === 'failure') app.quit();
        else window.close();
        const hidden = !window.isVisible();
        powerMonitor.emit('lock-screen');
        if (mode === 'quit') app.quit();
        app.emit('activate');
        return hidden && BrowserWindow.getAllWindows().every((w) => !w.isVisible());
      }, mode);
      expect(hidden).toBe(true);
      await expect.poll(() => locks).toBe(1);
      expect(page.isClosed()).toBe(false);
      if (exit) {
        await expect.poll(() => closes).toBe(1);
        lock.release();
        await expect.poll(() => state.state).toBe('locked');
        expect(page.isClosed()).toBe(false);
        pairing.release();
        expect(await exit).toEqual([0, null]);
        expect(closes).toBe(1);
      } else {
        const reopened = app.waitForEvent('window');
        lock.release();
        const fresh = await reopened;
        await expect(fresh.locator('#sidebar')).toHaveCount(0);
        if (mode === 'failure') {
          await expect(fresh.getByRole('alert')).toContainText(
            'Your memory may still be accessible',
          );
        } else {
          await expect(fresh.locator('#unlock-construct')).toBeVisible();
        }
        expect(page.isClosed()).toBe(true);
      }
      expect(locks).toBe(1);
    } finally {
      lock.release();
      pairing.release();
      if (app.process().exitCode === null) await app.close();
    }
  } finally {
    control.close();
    worker.close();
    rmSync(root, { recursive: true, force: true });
  }
}

test('one unlock opens both groups and switching in Memory never reauthenticates', () =>
  exercise('protected'));
test('a new profile goes straight to onboarding and can enable Touch ID in Settings', () =>
  exercise('fresh'));
test('an existing encrypted profile without a saved preference requires authentication', () =>
  exercise('upgrade'));

async function exercise(mode: 'protected' | 'fresh' | 'upgrade'): Promise<void> {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  const calls: string[] = [];
  let state: VaultStatus = {
    state: 'locked',
    existing: mode !== 'fresh',
    privacy: { enabled: true, asked: mode === 'protected', minutes: 10 },
  };
  let deny = mode === 'protected';
  const locking = gate();
  const startup = gate();
  const opening = gate();
  const settings = gate();
  const control = await listen(path.join(sockets, 'vault.sock'), async (line) => {
    if (mode === 'fresh' && line === 'memory-lock-status') await startup.promise;
    calls.push(line);
    if (line === 'memory-unlock') await opening.promise;
    if (mode === 'protected' && line === 'memory-lock') await locking.promise;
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
    if (mode === 'upgrade' && line === 'settings-get' && reads.filter((r) => r === line).length > 1)
      return JSON.stringify({ error: 'settings unavailable' });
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
      await setIdleSeconds(app, 0);
      const starting = page.getByRole('status', { name: 'Starting Construct…' });
      const unlock = page.locator('#unlock-construct');
      host.announce();
      if (mode === 'fresh') {
        await expect(starting).toBeVisible();
        await expect(page.getByRole('alert')).toHaveCount(0);
        startup.release();
        await expect.poll(() => calls.includes('memory-unlock')).toBe(true);
        await expect(starting).toBeVisible();
        await expect(page.getByRole('dialog')).toHaveCount(0);
        await expect(unlock).toHaveCount(0);
        expect(reads).toEqual([]);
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
        await expect(
          page.locator('#sidebar').getByText('Construct', { exact: true }),
        ).toBeVisible();
        expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
          'memory-privacy {"enabled":false,"minutes":10}',
          'memory-unlock',
        ]);
        await page.getByRole('button', { name: 'Settings', exact: true }).click();
        await page.getByRole('tab', { name: 'Privacy' }).click();
        const toggle = page.getByRole('switch', { name: 'Require Touch ID' });
        await expect(toggle).not.toBeChecked();
        await toggle.click();
        await expect(toggle).toBeChecked();
        await expect(page.locator('#memory-lock')).toBeVisible();
        expect(calls.filter((line) => line.startsWith('memory-privacy '))).toEqual([
          'memory-privacy {"enabled":false,"minutes":10}',
          'memory-privacy {"enabled":true,"minutes":10}',
        ]);
        return;
      }
      await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
      expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([]);
      expect(reads).toEqual([]);
      await unlock.click();
      await expect(starting).toBeVisible();
      await expect(page.getByText(/Unlocking memory/)).toHaveCount(0);
      opening.release();
      if (mode === 'upgrade') {
        await page.getByRole('button', { name: 'Settings', exact: true }).click();
        await expect(page.getByRole('tabpanel').getByRole('alert')).toContainText(
          'settings unavailable',
        );
        await page.getByRole('tab', { name: 'Privacy' }).click();
        await expect(page.getByRole('switch', { name: 'Require Touch ID' })).toBeChecked();
        await page.locator('#memory-lock').click();
        await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
        expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
          'memory-unlock',
          'memory-lock',
        ]);
        return;
      }
      await expect(page.getByRole('alert')).toContainText('Couldn’t unlock Construct');
      await unlock.click();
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
      await expect(starting).toBeVisible();
      await expect(page.getByText(/Locking memory/)).toHaveCount(0);
      locking.release();
      await expect(page.getByRole('heading', { name: 'Construct is locked' })).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      await expect(
        page.getByText('Use Touch ID or choose your Mac password in the next prompt.'),
      ).toBeVisible();
      await expect(work).toHaveCount(0);
      await expect(personal).toHaveCount(0);
      await expect(page.getByText(/earlier memory/i)).toHaveCount(0);
      await page.getByRole('button', { name: 'Unlock with Touch ID' }).click();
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
      startup.release();
      opening.release();
      locking.release();
      settings.release();
      await app.close();
    }
    expect(state.state).toBe('locked');
  } finally {
    await host.stop();
    control.close();
    worker.close();
    rmSync(root, { recursive: true, force: true });
  }
}

test('without Touch ID memory opens again when the person is back, and a setup keeps the screen on', async () => {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  let state: VaultStatus = {
    state: 'locked',
    privacy: { enabled: false, asked: true, minutes: 10 },
  };
  let unlocks = 0;
  let setup = 'reading_and_building';
  const control = await listen(path.join(sockets, 'vault.sock'), (line) => {
    if (line === 'memory-unlock') {
      unlocks++;
      state = { ...state, state: 'unlocked' };
    }
    if (line === 'memory-lock') state = { ...state, state: 'locked' };
    return JSON.stringify(state);
  });
  const worker = await listen(path.join(sockets, 'agent.sock'), (line) => {
    if (line === 'status') return runningReply({});
    if (line.startsWith('settings-')) return settingsReply(true);
    if (line === 'dashboard-setup-status')
      return JSON.stringify({ state: setup, sessions: 3, text_bytes: 9, sent: 0, received: 0 });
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
      const page = await app.firstWindow();
      await setIdleSeconds(app, 0);
      const screenHeld = (): Promise<boolean> =>
        app.evaluate(({ powerSaveBlocker }) =>
          Array.from({ length: 20 }, (_, id) => id).some((id) => powerSaveBlocker.isStarted(id)),
        );
      const emit = (event: string): Promise<boolean> =>
        app.evaluate(({ powerMonitor }, name) => powerMonitor.emit(name), event);
      const open = page.locator('#sidebar');
      const button = page.locator('#unlock-construct');
      await expect(open).toBeVisible();
      await expect.poll(screenHeld, { timeout: 10_000 }).toBe(true);

      // The screen is locked: memory stays closed until it is unlocked again.
      await emit('lock-screen');
      await expect(button).toBeVisible();
      await expect.poll(screenHeld).toBe(false);
      await page.waitForTimeout(4000);
      expect(unlocks).toBe(1);
      await emit('unlock-screen');
      await expect(open).toBeVisible({ timeout: 10_000 });
      expect(unlocks).toBe(2);

      // The screen went off with no lock, and the agent closed memory.
      await setIdleSeconds(app, 600);
      state = { ...state, state: 'locked' };
      await expect(button).toBeVisible();
      await page.waitForTimeout(4000);
      expect(unlocks).toBe(2);
      await setIdleSeconds(app, 0);
      await expect(open).toBeVisible({ timeout: 10_000 });
      expect(unlocks).toBe(3);

      // The setup is over: the screen may go off again.
      await expect.poll(screenHeld, { timeout: 10_000 }).toBe(true);
      setup = 'done';
      await expect.poll(screenHeld, { timeout: 10_000 }).toBe(false);

      // Memory that closes while the person is at the computer waits for them.
      state = { ...state, state: 'locked' };
      await expect(button).toBeVisible();
      await page.waitForTimeout(5000);
      expect(unlocks).toBe(3);
    } finally {
      await app.close();
    }
  } finally {
    control.close();
    worker.close();
    rmSync(root, { recursive: true, force: true });
  }
});
