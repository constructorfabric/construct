// @vitest-environment jsdom
import { focusManager, onlineManager } from '@tanstack/react-query';
import { act } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import type { VaultStatus } from '../src/vault-protocol';
import type { AgentStatus } from '../src/agent-status';
import { createRendererClient } from '../src/ui/queries/client';
import { useVaultSession } from '../src/ui/queries/vault';
import { useAgentStatus } from '../src/ui/useAgentStatus';
import { mountHook } from './renderer-hook';

afterEach(() => {
  onlineManager.setOnline(true);
  focusManager.setFocused(undefined);
});

it('runs local IPC offline, shares manual refresh and recovers on the next tick', async () => {
  vi.useFakeTimers();
  onlineManager.setOnline(false);
  focusManager.setFocused(false);
  const client = createRendererClient();
  let reply!: (status: AgentStatus) => void;
  const getStatus = vi.fn(
    () =>
      new Promise<AgentStatus>((resolve) => {
        reply = resolve;
      }),
  );
  const hook = mountHook({ getStatus }, useAgentStatus, client);
  hook.current().refresh();
  await act(async () => vi.advanceTimersByTimeAsync(6000).then(() => {}));
  expect(getStatus).toHaveBeenCalledTimes(1);
  getStatus.mockRejectedValueOnce(new Error('unreachable'));
  await act(async () => {
    reply({ state: 'stopped', reason: 'absent', startAtLogin: 'unknown' });
    await vi.advanceTimersByTimeAsync(5);
  });
  expect(hook.current().status?.state).toBe('stopped');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3005);
  });
  expect(hook.current().status?.state).toBe('unknown');
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3005);
  });
  expect(getStatus).toHaveBeenCalledTimes(3);
  hook.unmount();
  await vi.advanceTimersByTimeAsync(6000);
  expect(getStatus).toHaveBeenCalledTimes(3);
  client.clear();
});

it('fences the initial snapshot, keeps the same unlocked client and retires it on lock', async () => {
  const client = createRendererClient();
  const listeners = new Set<(status: VaultStatus) => void>();
  const push = (status: VaultStatus) =>
    act(() => {
      listeners.forEach((notify) => notify(status));
    });
  let reply!: (s: VaultStatus) => void;
  const hook = mountHook(
    {
      onVaultChanged: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      memoryVault: () =>
        new Promise((resolve) => {
          reply = resolve;
        }),
    },
    useVaultSession,
    client,
  );
  expect(listeners.size).toBe(1);
  push({ state: 'unlocked' });
  const session = hook.current().workspace!;
  session.client.setQueryData(['private'], 'old');
  await act(async () => {
    reply({ state: 'locked' });
  });
  push({ state: 'unlocked', privacy: { asked: true, minutes: 10, enabled: true } });
  expect(hook.current().workspace).toBe(session);
  let late!: (s: string) => void;
  const request = session.client
    .fetchQuery({
      queryKey: ['late'],
      queryFn: () =>
        new Promise<string>((resolve) => {
          late = resolve;
        }),
    })
    .catch(() => null);
  push({ state: 'locking' });
  expect(hook.current().workspace).toBeNull();
  push({ state: 'unlocked' });
  late('secret');
  await request;
  expect(session.client.getQueryCache().getAll()).toHaveLength(0);
  expect(hook.current().workspace).not.toBe(session);
  expect(hook.current().workspace?.client.getQueryData(['private'])).toBeUndefined();
  hook.unmount();
  expect(listeners.size).toBe(0);
  client.clear();
});

it('auto-opens a fresh profile once and respects an explicit lock', async () => {
  const client = createRendererClient();
  const fresh: VaultStatus = {
    state: 'locked',
    existing: false,
    privacy: { asked: false, enabled: true, minutes: 10 },
  };
  let notify!: (s: VaultStatus) => void;
  const memoryVault = vi.fn(async () => fresh);
  const hook = mountHook(
    {
      onVaultChanged: (listener) => {
        notify = listener;
        return () => {};
      },
      memoryVault,
    },
    useVaultSession,
    client,
  );
  await act(async () => {});
  expect(memoryVault.mock.calls).toEqual([[{ action: 'status' }], [{ action: 'unlock' }]]);
  act(() => {
    notify({ state: 'unlocked' });
    notify({ state: 'locking' });
    notify(fresh);
  });
  expect(hook.current().status).toEqual(fresh);
  expect(memoryVault).toHaveBeenCalledTimes(2);
  hook.unmount();
  client.clear();
});

it('releases private queries and mutations across 50 batched lock cycles', async () => {
  const client = createRendererClient();
  let notify!: (s: VaultStatus) => void;
  const hook = mountHook(
    {
      onVaultChanged: (listener) => {
        notify = listener;
        return () => {};
      },
      memoryVault: async () => ({ state: 'unlocked' }),
    },
    useVaultSession,
    client,
  );
  await act(async () => {});
  for (let cycle = 0; cycle < 50; cycle++) {
    const workspace = hook.current().workspace!;
    workspace.client.setQueryData(['private'], cycle);
    const mutations = workspace.client.getMutationCache();
    const mutation = mutations.build(workspace.client, { mutationFn: async () => cycle });
    await mutation.execute(undefined);
    act(() => {
      notify({ state: 'locking' });
      notify({ state: 'unlocked' });
    });
    expect(hook.current().workspace?.id).not.toBe(workspace.id);
    expect(workspace.client.getQueryCache().getAll()).toHaveLength(0);
    expect(mutations.getAll()).toHaveLength(0);
  }
  hook.unmount();
  client.clear();
});
