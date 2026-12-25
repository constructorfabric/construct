// @vitest-environment jsdom
import { useDashboardSetup } from '../src/ui/useDashboardSetup';
import { readSettings, useSettings, useProgressListener } from '../src/ui/queries/settings';
import { act } from 'react';
import { expect, it, vi } from 'vitest';
import { createRendererClient, retireClient } from '../src/ui/queries/client';
import { useCommands } from '../src/ui/queries/commands';
import { useSnapshot } from '../src/ui/queries/snapshot';
import { mountHook } from './renderer-hook';
import { useSessions } from '../src/ui/useSessions';
import { latestWriter } from '../src/ui/queries/writer';

it('keeps text out of mutation state and releases commands on completion', async () => {
  const client = createRendererClient();
  const copyText = vi.fn(async () => true);
  const hook = mountHook({ copyText }, useCommands, client);
  const result = hook.current().copyText('private');
  const cache = client.getMutationCache();
  expect(cache.getAll()).toHaveLength(1);
  expect(JSON.stringify(cache.getAll().map((m) => m.state))).not.toContain('private');
  expect(await result).toBe(true);
  expect(cache.getAll()).toHaveLength(0);
  retireClient(client);
  expect(await hook.current().copyText('private')).toBe(false);
  expect(copyText).toHaveBeenCalledTimes(1);
});

it('gives pushed updates precedence over an older snapshot and disposes the listener', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  let resolve!: (value: string) => void;
  let push!: (value: string) => void;
  const off = vi.fn();
  const subscribe = (receive: typeof push) => {
    push = receive;
    return off;
  };
  const read = () =>
    new Promise<string>((done) => {
      resolve = done;
    });
  const hook = mountHook({}, () => useSnapshot('test', read, subscribe), client);
  await act(async () => {
    push('live');
    resolve('old');
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(hook.current()).toBe('live');
  hook.unmount();
  expect(off).toHaveBeenCalledTimes(2);
  client.clear();
});

it('keeps only the latest queued save and flushes before closing', async () => {
  const seen: string[] = [];
  let release!: () => void;
  const writer = latestWriter(async (word: string) => {
    seen.push(word);
    if (word === 'first')
      await new Promise<void>((done) => {
        release = done;
      });
  });
  writer.put('first');
  writer.put('discard');
  writer.put('latest');
  const close = writer.flush().then(() => seen.push('close'));
  expect(seen).toEqual(['first']);
  release();
  await close;
  expect(seen).toEqual(['first', 'latest', 'close']);
});

it('uses the actual session offset and coalesces repeated More presses', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getDashboardSessions = vi.fn(async ({ offset }: { offset: number }) => ({
    ok: true as const,
    kind: 'sessions' as const,
    rows: [],
    total: 2,
    nextOffset: offset === 0 ? 7 : null,
  }));
  const source = {} as Parameters<typeof useSessions>[0];
  const hook = mountHook({ getDashboardSessions }, () => useSessions(source), client);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  await act(async () => {
    hook.current().more();
    hook.current().more();
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(getDashboardSessions.mock.calls.map(([arg]) => arg.offset)).toEqual([0, 7]);
  expect(hook.current().hasMore).toBe(false);
  hook.unmount();
  await vi.advanceTimersByTimeAsync(10);
  expect(client.getQueryCache().getAll()).toHaveLength(0);
});

it('shows an unavailable Settings read on entry even if another page cached a previous snapshot', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  client.setQueryData(['settings'], { ok: true });
  const hook = mountHook(
    { getSettings: async () => ({ ok: false, error: 'unavailable' }) },
    useSettings,
    client,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(hook.current().loaded).toEqual({ ok: false, error: 'unavailable' });
  hook.unmount();
  client.clear();
});

it('removes a pending test listener on navigation and ignores late completion', () => {
  const hook = mountHook({}, useProgressListener);
  const stop = vi.fn();
  const finish = hook.current()(stop);
  hook.unmount();
  finish();
  expect(stop).toHaveBeenCalledTimes(1);
});

it('clears a failed Cancel notice when setup answers with the same running status again', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const status = {
    state: 'writing_files' as const,
    sessions: 2,
    textBytes: 5,
    sent: 0,
    received: 0,
  };
  const hook = mountHook(
    {
      getDashboardSetup: async () => ({ ok: true, status }),
      cancelDashboardSetup: async () => ({ ok: false, error: 'offline' }),
      getDashboardNumbers: async () => ({ ok: false, error: 'no count' }),
    },
    useDashboardSetup,
    client,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  await act(async () => {
    hook.current().cancel();
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(hook.current().view).toMatchObject({ kind: 'ready', unreachable: 'offline' });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1100);
  });
  expect(hook.current().view).toMatchObject({ kind: 'ready', unreachable: null });
  hook.unmount();
  client.clear();
});

it('shares background settings reads for 15 seconds and propagates protocol errors', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSettings = vi.fn(async () => ({ ok: false, error: 'settings unavailable' }));
  vi.stubGlobal('constructAgent', { getSettings });
  client.setQueryData(['settings'], { ok: true });
  await vi.advanceTimersByTimeAsync(14_999);
  expect((await readSettings(client)).ok).toBe(true);
  expect(getSettings).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(2);
  expect(await readSettings(client)).toEqual({ ok: false, error: 'settings unavailable' });
  expect(getSettings).toHaveBeenCalledTimes(1);
  client.clear();
});
