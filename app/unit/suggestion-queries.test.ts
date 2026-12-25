// @vitest-environment jsdom
import { act, useState } from 'react';
import { useRunProgress } from '../src/ui/useRunProgress';
import { expect, it, vi } from 'vitest';
import { mountHook } from './renderer-hook';
import { createRendererClient } from '../src/ui/queries/client';
import { useAgentOwner, useTimeCard, type AgentReach } from '../src/ui/queries/suggestions';
import { useSuggestions } from '../src/ui/useSuggestions';
import type { SuggestionsResult } from '../src/suggestions-protocol';

const agent12 = { owner: 12, replaced: null, asking: true };
const empty: SuggestionsResult = { ok: true, suggestions: [] };
const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

it('shares one list schedule with the time card, including focus and slow reads', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSuggestions = vi.fn(async (): Promise<SuggestionsResult> => empty);
  const hook = mountHook(
    { getSuggestions },
    () => [useSuggestions(agent12), useTimeCard(agent12)],
    client,
  );
  await tick(10001);
  expect(getSuggestions).toHaveBeenCalledTimes(3);
  getSuggestions.mockImplementationOnce(() => new Promise(() => {}));
  window.dispatchEvent(new Event('focus'));
  await tick(11000);
  expect(getSuggestions).toHaveBeenCalledTimes(4);
  hook.unmount();
  window.dispatchEvent(new Event('focus'));
  await tick(10000);
  expect(getSuggestions).toHaveBeenCalledTimes(4);
  client.clear();
});

it('supersedes a slow poll after a command and blocks a second press', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSuggestions = vi.fn(async (): Promise<SuggestionsResult> => empty);
  const dismissSuggestion = vi.fn(async () => ({ ok: true as const }));
  const hook = mountHook(
    { getSuggestions, dismissSuggestion },
    () => useSuggestions(agent12),
    client,
  );
  await tick(5);
  let late!: (s: SuggestionsResult) => void;
  getSuggestions.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        late = resolve;
      }),
  );
  await tick(5000);
  act(() => {
    hook.current().dismiss('id');
    hook.current().dismiss('id');
  });
  await tick(5);
  expect(dismissSuggestion).toHaveBeenCalledTimes(1);
  expect(getSuggestions).toHaveBeenCalledTimes(3);
  late({ ok: false, error: 'obsolete' });
  await tick(5);
  expect(hook.current().state.kind).toBe('ready');
  hook.unmount();
  client.clear();
});

it('retains a failed instruction draft without storing the words in mutation state', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const instructSuggestion = vi.fn(async () => ({ ok: true as const, failed: true }));
  const hook = mountHook(
    { getSuggestions: async () => empty, instructSuggestion },
    () => useSuggestions(agent12),
    client,
  );
  await tick(5);
  act(() => hook.current().setDraft('id', 'private instruction'));
  await act(async () => {
    expect(await hook.current().instruct('id', 'private instruction')).toBe(false);
  });
  expect(instructSuggestion).toHaveBeenCalledWith('id', 'private instruction');
  expect(hook.current().drafts.id).toBe('private instruction');
  expect(
    JSON.stringify(
      client
        .getMutationCache()
        .getAll()
        .map((m) => m.state),
    ),
  ).not.toContain('private instruction');
  hook.unmount();
  client.clear();
});

it('keeps progress by ID, requests the final tail, then releases unused entries', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const progress = vi.fn(async (id: string, after: number) => ({
    ok: true as const,
    session: id,
    last: after + 1,
    running: true,
    entries: [{ seq: after + 1, kind: 'text' as const, text: 'working' }],
  }));
  const hook = mountHook(
    { getSuggestionProgress: progress },
    () => {
      const [running, stop] = useState(true);
      return {
        feed: useRunProgress(running ? ['one'] : [], { id: 'one', running }, agent12),
        stop,
      };
    },
    client,
  );
  await tick(2010);
  expect(progress.mock.calls).toEqual([
    ['one', 0],
    ['one', 1],
  ]);
  act(() => hook.current().stop(false));
  await tick(4010);
  expect(progress.mock.calls.at(-1)).toEqual(['one', 2]);
  expect(hook.current().feed.steps.one?.entries).toHaveLength(3);
  expect(client.getQueryCache().getAll()).toHaveLength(1);
  hook.unmount();
  await tick(16000);
  expect(client.getQueryCache().getAll()).toHaveLength(0);
});

it('stops polling when the agent lacks the progress command', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSuggestionProgress = vi.fn(async () => ({
    ok: false as const,
    error: 'unknown command',
  }));
  const hook = mountHook(
    { getSuggestionProgress },
    () => useRunProgress(['one'], null, agent12),
    client,
  );
  await tick(6100);
  expect(getSuggestionProgress).toHaveBeenCalledTimes(1);
  expect(hook.current().supported).toBe(false);
  hook.unmount();
  client.clear();
});

it('preserves a list on unknown status, clears it after stop, and excludes the old reply after restart', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSuggestions = vi.fn(async (): Promise<SuggestionsResult> => empty);
  const hook = mountHook(
    { getSuggestions },
    () => {
      const [agent, setAgent] = useState<AgentReach>(12);
      return { feed: useSuggestions(useAgentOwner(agent)), setAgent };
    },
    client,
  );
  await tick(10);
  expect(hook.current().feed.state.kind).toBe('ready');
  act(() => hook.current().setAgent('waiting'));
  expect(hook.current().feed.state.kind).toBe('ready');
  await tick(5010);
  expect(getSuggestions).toHaveBeenCalledTimes(1);
  let late!: (s: SuggestionsResult) => void;
  getSuggestions.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        late = resolve;
      }),
  );
  act(() => hook.current().setAgent(12));
  await tick(5);
  act(() => hook.current().setAgent('absent'));
  expect(hook.current().feed.state.kind).toBe('absent');
  act(() => hook.current().setAgent(13));
  await tick(5);
  late({ ok: false, error: 'obsolete' });
  await tick(5);
  expect(hook.current().feed.state.kind).toBe('ready');
  hook.unmount();
  client.clear();
});

it('drops a previous run indicator after the agent is replaced', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const hook = mountHook(
    { getSuggestions: async () => empty, chooseSuggestion: () => new Promise(() => {}) },
    () => {
      const [agent, setAgent] = useState<AgentReach>(12);
      return { feed: useSuggestions(useAgentOwner(agent)), setAgent };
    },
    client,
  );
  await tick(10);
  act(() => hook.current().feed.choose('id', 'option'));
  await tick(5);
  act(() => hook.current().setAgent(13));
  await tick(5);
  const state = hook.current().feed.state;
  expect(state.kind === 'ready' && state.replying.size).toBe(0);
  hook.unmount();
  client.clear();
});

it('starts a fresh final read when the last running poll is still in flight', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const getSuggestionProgress = vi
    .fn(async () => ({ ok: true as const, session: 'run', running: false, last: 2, entries: [] }))
    .mockImplementationOnce(() => new Promise(() => {}));
  const hook = mountHook(
    { getSuggestionProgress },
    () => {
      const [running, stop] = useState(true);
      return {
        feed: useRunProgress(running ? ['one'] : [], { id: 'one', running }, agent12),
        stop,
      };
    },
    client,
  );
  await tick(10);
  act(() => hook.current().stop(false));
  await tick(10);
  expect(hook.current().feed.steps.one?.last).toBe(2);
  hook.unmount();
  client.clear();
});

it('does not revive the last successful list when unknown follows a confirmed stop', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const hook = mountHook(
    { getSuggestions: async () => empty },
    () => {
      const [agent, setAgent] = useState<AgentReach>(12);
      return { feed: useSuggestions(useAgentOwner(agent)), setAgent };
    },
    client,
  );
  await tick(5);
  act(() => hook.current().setAgent('absent'));
  await tick(5);
  act(() => hook.current().setAgent('waiting'));
  expect(hook.current().feed.state.kind).not.toBe('ready');
  hook.unmount();
  client.clear();
});

it('submits a time card once when two handlers fire before the next render', async () => {
  vi.useFakeTimers();
  const client = createRendererClient();
  const makeTimeCard = vi.fn(async () => ({ ok: true as const, id: 'one', running: true }));
  const hook = mountHook(
    { getSuggestions: async () => empty, makeTimeCard },
    () => {
      useSuggestions(agent12);
      return useTimeCard(agent12);
    },
    client,
  );
  await tick(5);
  act(() => {
    hook.current().press.mutate();
    hook.current().press.mutate();
  });
  await tick(5);
  expect(makeTimeCard).toHaveBeenCalledTimes(1);
  hook.unmount();
  client.clear();
});
