import { describe, expect, it } from 'vitest';
import { AgentTimeoutError } from '../src/agent-socket';
import { Vault, parseVault, vaultCommand, vaultRequired } from '../src/vault';
import type { VaultStatus } from '../src/vault-protocol';

const locked: VaultStatus = { state: 'locked' };
const unlocked: VaultStatus = { state: 'unlocked' };

describe('memory lock controls', () => {
  it('always uses the vault in packaged Mac builds, even with a test environment', () => {
    const test = { CONSTRUCT_TEST_RUN: '1' };
    expect(vaultRequired('darwin', true, test)).toBe(true);
    expect(vaultRequired('darwin', false, {})).toBe(true);
    expect(vaultRequired('darwin', false, test)).toBe(false);
    expect(vaultRequired('darwin', false, { ...test, CONSTRUCT_TEST_VAULT: '1' })).toBe(true);
    expect(vaultRequired('linux', true, {})).toBe(false);
    expect(vaultRequired('win32', true, {})).toBe(false);
  });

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

  const fresh: VaultStatus = {
    ...locked,
    existing: false,
    privacy: { enabled: true, asked: false, minutes: 10 },
  };
  const automatic: VaultStatus = {
    ...locked,
    privacy: { enabled: false, asked: true, minutes: 10 },
  };

  it('initializes automatic opening only as part of opening a fresh profile', async () => {
    const calls: string[] = [];
    const states: string[] = [];
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        if (line === 'memory-lock-status') return fresh;
        return line === 'memory-unlock' ? unlocked : automatic;
      },
      ({ state }) => states.push(state),
    );
    await vault.poll();
    await vault.run({ action: 'privacy', enabled: true, minutes: 10 });
    await vault.run({ action: 'privacy', enabled: false, minutes: 10 });
    expect(calls).toEqual(['memory-lock-status']);
    await vault.run({ action: 'unlock' });
    expect(calls).toEqual([
      'memory-lock-status',
      'memory-privacy {"enabled":false,"minutes":10}',
      'memory-unlock',
    ]);
    expect(states).toEqual(['locked', 'unlocking', 'unlocked']);
  });

  it.each([
    { ...fresh, existing: true },
    { ...fresh, existing: undefined },
    { ...fresh, privacy: { enabled: true, asked: true, minutes: 10 } },
    locked,
    automatic,
  ])('preserves the existing policy on unlock (%#)', async (status) => {
    const calls: string[] = [];
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        return line === 'memory-lock-status' ? status : unlocked;
      },
      () => {},
    );
    await vault.poll();
    await vault.run({ action: 'unlock' });
    expect(calls).toEqual(['memory-lock-status', 'memory-unlock']);
  });

  it('stays locked when the initial policy cannot be saved', async () => {
    const calls: string[] = [];
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        return line === 'memory-lock-status' ? fresh : { ...fresh, error: 'failed' };
      },
      () => {},
    );
    await vault.poll();
    expect(await vault.run({ action: 'unlock' })).toEqual({ ...fresh, error: 'failed' });
    expect(calls).not.toContain('memory-unlock');
  });

  it('does not open a new profile if the screen locks during initialization', async () => {
    const calls: string[] = [];
    let finish!: (value: VaultStatus) => void;
    const save = new Promise<VaultStatus>((resolve) => {
      finish = resolve;
    });
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        return line.startsWith('memory-privacy ') ? save : fresh;
      },
      () => {},
    );
    await vault.poll();
    const opening = vault.run({ action: 'unlock' });
    await vault.run({ action: 'lock' });
    finish(automatic);
    await opening;
    expect(vault.current).toEqual(fresh);
    expect(calls).not.toContain('memory-unlock');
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

  it('keeps the session through a late status, and drops it when the agent stays silent', async () => {
    const calls: string[] = [];
    let late = false;
    const vault = new Vault(
      async (line) => {
        calls.push(line);
        if (late) throw new AgentTimeoutError();
        return line === 'memory-lock' ? locked : unlocked;
      },
      () => {},
    );
    await vault.run({ action: 'unlock' });
    late = true;
    await vault.poll();
    await vault.poll();
    expect(vault.current).toEqual(unlocked);
    // An answer in between starts the count again.
    late = false;
    await vault.poll();
    late = true;
    await vault.poll();
    await vault.poll();
    expect(vault.current).toEqual(unlocked);
    expect(calls).not.toContain('memory-lock');
    await vault.poll();
    expect(vault.current.state).toBe('error');
    late = false;
    await vault.poll();
    expect(vault.current).toEqual(locked);
  });
});
