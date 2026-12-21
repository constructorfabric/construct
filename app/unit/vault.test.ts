import { describe, expect, it } from 'vitest';
import { Vault, parseVault, vaultCommand } from '../src/vault';
import type { VaultStatus } from '../src/vault-protocol';

const locked: VaultStatus = { state: 'locked' };
const unlocked: VaultStatus = { state: 'unlocked' };

describe('memory lock controls', () => {
  it('accepts one unlock and rejects legacy commands and selectors', () => {
    expect(vaultCommand({ action: 'unlock' })).toBe('memory-unlock');
    expect(vaultCommand({ action: 'unlock', space: 'work' })).toBeNull();
    for (const action of ['routes', 'review', 'migrate'])
      expect(vaultCommand({ action })).toBeNull();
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
        parseVault(JSON.stringify({ ...unlocked, privacy: { asked: true, ...invalid } })),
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
    expect(parseVault(JSON.stringify({ ...unlocked, key: 'secret' }))).toEqual(unlocked);
    expect(() => parseVault(JSON.stringify({ ...locked, state: 'other' }))).toThrow();
    expect(() => parseVault(JSON.stringify({ ...locked, existing: 1 }))).toThrow();
    expect(() => parseVault('{"error":"failed"}')).toThrow();
  });

  it('keeps the active session when unlock is requested again', async () => {
    const lines: string[] = [];
    const vault = new Vault(
      async (line) => {
        lines.push(line);
        return unlocked;
      },
      () => {},
    );
    await vault.run({ action: 'unlock' });
    await vault.run({ action: 'unlock' });
    expect(vault.current).toEqual(unlocked);
    expect(lines).toEqual(['memory-unlock']);
  });

  it('shares one lock across simultaneous requests and permits a later lock', async () => {
    const calls: string[] = [];
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        return locked;
      },
      () => {},
    );
    await Promise.all([vault.run({ action: 'lock' }), vault.run({ action: 'lock' })]);
    expect(calls).toEqual(['memory-lock']);
    await vault.run({ action: 'lock' });
    expect(calls).toEqual(['memory-lock', 'memory-lock']);
  });

  it('waits for agent registration before showing a lock error', async () => {
    let available = false;
    const vault = new Vault(
      async () => {
        if (!available) throw new Error('registering');
        return locked;
      },
      () => {},
    );
    await vault.poll();
    expect(vault.current.state).toBe('starting');
    available = true;
    await vault.poll();
    expect(vault.current).toEqual(locked);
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
    const unlock = vault.run({ action: 'unlock' });
    await vault.run({ action: 'lock' });
    finish(unlocked);
    await unlock;
    expect(vault.current).toEqual(locked);
  });

  it('drops the unlocked UI when the agent disappears and never accepts an unsolicited unlock', async () => {
    let connected = true;
    const vault = new Vault(
      async (line) => {
        if (!connected) throw new Error('offline');
        return line === 'memory-lock' ? locked : unlocked;
      },
      () => {},
    );
    await vault.run({ action: 'unlock' });
    connected = false;
    await vault.poll();
    expect(vault.current.state).toBe('error');
    connected = true;
    await vault.poll();
    expect(vault.current).toEqual(locked);
  });
});
