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

test('a locked window protects both spaces and review never opens agent views', async () => {
  const root = mkdtempSync(path.join(tmpdir(), 'cb-vault-'));
  const sockets = path.join(root, 'construct');
  mkdirSync(sockets);
  const calls: string[] = [];
  let state: VaultStatus = { state: 'locked', migration: true, routes: {}, space: null };
  const control = await listen(path.join(sockets, 'vault.sock'), (line) => {
    calls.push(line);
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
      state = { ...state, state: 'unlocked', space: line.includes('work') ? 'work' : 'personal' };
    if (line.startsWith('memory-routes ')) {
      const routes = JSON.parse(line.slice('memory-routes '.length)) as Routes;
      state = { ...state, routes, owners: { ...state.owners, ...routes } };
    }
    return JSON.stringify(state);
  });
  const reads: string[] = [];
  let answered = false;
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
      await expect(page.locator('#memory-lock')).toContainText('Lock Personal');
      await page.getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(page.locator('#memory-route-codex')).toHaveValue('work');
      await expect(page.locator('#memory-route-codex option[value="personal"]')).toBeDisabled();
      await app.evaluate(({ powerMonitor }) => {
        powerMonitor.emit('lock-screen');
      });
      await expect(page.locator('#unlock-personal')).toBeVisible();
      await expect(page.locator('#sidebar')).toHaveCount(0);
      expect(calls.filter((line) => line !== 'memory-lock-status')).toEqual([
        'memory-migrate',
        'memory-review',
        'memory-lock',
        'memory-unlock {"space":"work"}',
        'memory-routes {"codex":"work"}',
        'memory-lock',
        'memory-unlock {"space":"personal"}',
        'memory-lock',
      ]);
      await page.locator('#unlock-personal').click();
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
});
