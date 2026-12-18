import { describe, expect, it } from 'vitest';
import { Vault, parseVault, vaultCommand } from '../src/vault';
import type { VaultStatus } from '../src/vault-protocol';

const locked: VaultStatus = { state: 'locked', migration: false, space: null, routes: {} };
const work: VaultStatus = { ...locked, state: 'unlocked', space: 'work' };

describe('memory space controls', () => {
  it('accepts only known actions, spaces and sources from the renderer', () => {
    expect(vaultCommand({ action: 'unlock', space: 'personal' })).toBe(
      'memory-unlock {"space":"personal"}',
    );
    expect(vaultCommand({ action: 'unlock', space: 'work\nmemory-lock' })).toBeNull();
    expect(vaultCommand({ action: 'unlock', space: 'review' })).toBeNull();
    expect(vaultCommand({ action: 'review' })).toBe('memory-review');
    expect(vaultCommand({ action: 'routes', routes: { codex: 'work' } })).toBe(
      'memory-routes {"codex":"work"}',
    );
    expect(vaultCommand({ action: 'routes', routes: { fake: 'work' } })).toBeNull();
    expect(vaultCommand({ action: 'routes', routes: { codex: 'review' } })).toBeNull();
    expect(vaultCommand(null)).toBeNull();
  });

  it('validates privacy policies in requests and responses', () => {
    for (const minutes of [1, 5, 10, 30, 60]) {
      expect(vaultCommand({ action: 'privacy', enabled: true, minutes })).toBe(
        'memory-privacy ' + JSON.stringify({ enabled: true, minutes }),
      );
    }
    for (const invalid of [
      { enabled: true, minutes: 0 },
      { enabled: false, minutes: 15 },
      { enabled: 'false', minutes: 1 },
      { enabled: true, minutes: '5' },
    ]) {
      expect(vaultCommand({ action: 'privacy', ...invalid })).toBeNull();
      expect(() =>
        parseVault(JSON.stringify({ ...work, privacy: { asked: true, ...invalid } })),
      ).toThrow();
    }
    const privacy = { enabled: true, minutes: 10, asked: false };
    expect(parseVault(JSON.stringify({ ...locked, privacy })).privacy).toEqual(privacy);
    expect(() =>
      parseVault(JSON.stringify({ ...locked, privacy: { ...privacy, enabled: false } })),
    ).toThrow();
  });

  it('accepts first-run consent once and refuses subsequent locked changes', async () => {
    const privacy = { enabled: true, minutes: 10, asked: false };
    const calls: string[] = [];
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        return {
          ...locked,
          privacy: line === 'memory-lock-status' ? privacy : { ...privacy, asked: true },
        };
      },
      () => {},
    );
    await vault.poll();
    await vault.run({ action: 'privacy', enabled: true, minutes: 10 });
    await vault.run({ action: 'privacy', enabled: false, minutes: 10 });
    expect(calls).toEqual(['memory-lock-status', 'memory-privacy {"enabled":true,"minutes":10}']);
  });

  it('rejects malformed replies and strips unrecognised fields', () => {
    expect(parseVault(JSON.stringify({ ...work, key: 'secret' }))).toEqual(work);
    expect(() => parseVault(JSON.stringify({ ...locked, state: 'unlocked' }))).toThrow();
    expect(() => parseVault(JSON.stringify({ ...work, space: 'review' }))).toThrow();
    expect(() => parseVault(JSON.stringify({ ...work, migration: true }))).toThrow();
    expect(() => parseVault('{"error":"failed"}')).toThrow();
  });

  it('immediately retires the old view before switching spaces', async () => {
    const lines: string[] = [];
    const vault = new Vault(
      async (line) => {
        lines.push(line);
        if (line === 'memory-lock') return locked;
        if (line.includes('personal')) return { ...work, space: 'personal' };
        return work;
      },
      () => {},
    );
    await vault.run({ action: 'unlock', space: 'work' });
    expect(vault.current).toEqual(work);
    const switching = vault.run({ action: 'unlock', space: 'personal' });
    expect(vault.current.space).toBeNull();
    await switching;
    expect(lines).toEqual([
      'memory-unlock {"space":"work"}',
      'memory-lock',
      'memory-unlock {"space":"personal"}',
    ]);
    expect(vault.current.space).toBe('personal');
  });

  it('discards an old unlock response arriving after a screen lock', async () => {
    let finish!: (value: VaultStatus) => void;
    const pending = new Promise<VaultStatus>((resolve) => {
      finish = resolve;
    });
    const vault = new Vault(
      async (line) => (line === 'memory-lock' ? locked : pending),
      () => {},
    );
    const unlock = vault.run({ action: 'unlock', space: 'work' });
    await vault.run({ action: 'lock' });
    finish(work);
    await unlock;
    expect(vault.current).toEqual(locked);
  });

  it('drops the unlocked UI when the agent disappears and never accepts an unsolicited unlock', async () => {
    let connected = true;
    const vault = new Vault(
      async (line) => {
        if (!connected) throw new Error('offline');
        return line === 'memory-lock' ? locked : work;
      },
      () => {},
    );
    await vault.run({ action: 'unlock', space: 'work' });
    connected = false;
    await vault.poll();
    expect(vault.current.space).toBeNull();
    connected = true;
    await vault.poll();
    expect(vault.current).toEqual(locked);
  });
});
