// @vitest-environment jsdom
import { act, useEffect } from 'react';
import { beforeEach, expect, it, vi } from 'vitest';
import type { ChatEvent, ConversationSummary } from '../src/chat-protocol';
import { MemoryPage } from '../src/ui/MemoryPage';
import { listRetryMs } from '../src/ui/chat-state';
import { useChat } from '../src/ui/useChat';
import { useDashboard } from '../src/ui/useDashboard';
import { useErasing } from '../src/ui/useErasing';
import { useMemory } from '../src/ui/useMemory';
import { DashboardVisible, useRecommendations } from '../src/ui/useRecommendations';
import { useSessions, type SessionsSource } from '../src/ui/useSessions';
import { useSetupMemory } from '../src/ui/useSetupMemory';
import { mountTree } from './renderer-hook';

/** What a page does while nothing changes, and what an answer that comes late may still do. */
beforeEach(() => {
  vi.useFakeTimers();
});

const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

function mount<T>(bridge: object, useValue: () => T) {
  let value!: T;
  function Probe() {
    value = useValue();
    return null;
  }
  const tree = mountTree(bridge, <Probe />);
  return { ...tree, again: () => tree.render(<Probe />), current: () => value };
}

const settings = {
  ok: true,
  supportsScreen: true,
  collection: { enabled: true, screen: true },
};
const fact = (id: string) => ({
  entity_kind: 'project',
  fact_id: id,
  property: 'project',
  value: { name: id },
  stored_at: '2026-11-20T10:00:00Z',
});
const file = {
  ok: true,
  problem: null,
  document: {
    title: 'Tracker',
    period: 'week',
    sessions: 'all',
    source: 'ai',
    widgets: [{ id: 'tasks', kind: 'task_list', title: 'Tasks' }],
    hiddenProjects: [],
    projectNames: {},
  },
};
const memory = (ids: readonly string[]) => ({
  getSettings: async () => settings,
  getMemoryVersion: async () => ({ ok: true, version: 1 }),
  getMemoryProfile: async () => ({
    ok: true,
    categories: [{ entity_kind: 'project', facts: ids.map(fact) }],
  }),
  getDashboardDocument: async () => file,
  getDashboardNumbers: async () => ({ ok: true, totalMinutes: 0, groups: [] }),
});

it.each([false, true])('reads no node again while Memory is idle (detail: %s)', async (fresh) => {
  const ids = ['a', 'b', 'c', 'd', 'e', 'f'];
  const getMemoryNode = vi.fn(async () => ({ ok: false, missing: true }));
  // The effect of a card and of an open thing: they read again when the state is a new one.
  function Reader() {
    const { state, readNode } = useMemory();
    useEffect(() => {
      if (state.kind !== 'ready') return;
      for (const id of fresh ? ['a'] : ids) void readNode(id, fresh);
    }, [state, readNode]);
    return null;
  }
  mountTree({ ...memory(ids), getMemoryNode }, <Reader />);
  await tick(1000);
  const first = getMemoryNode.mock.calls.length;
  expect(first).toBeGreaterThan(0);
  await tick(300_000);
  expect(getMemoryNode).toHaveBeenCalledTimes(first);
});

it('keeps an open thing on show when the agent fails while nothing changed', async () => {
  let error = 'gone';
  const page = mountTree(
    { ...memory(['p1']), getMemoryNode: async () => ({ ok: false, error }) },
    <MemoryPage onOpenSettings={() => {}} onOpenSetup={() => {}} thing="p1" />,
  );
  await tick(1000);
  expect(page.element.textContent).toContain('gone');
  error = 'TIMED-OUT';
  await tick(60_000);
  expect(page.element.textContent).not.toContain('TIMED-OUT');
});

it('ends a clean erasure as done when a look after a refused one answers late', async () => {
  let gear: 'free' | 'slow' | 'erasing' = 'free';
  let answer!: (value: unknown) => void;
  let refused = true;
  const clear = vi.fn();
  const reload = () => {};
  const hook = mount(
    {
      getErasing: () => {
        if (gear !== 'slow') return Promise.resolve({ ok: true, erasing: gear === 'erasing' });
        gear = 'erasing';
        return new Promise((resolve) => {
          answer = resolve;
        });
      },
      eraseEverything: async () => {
        if (!refused) return { ok: true, running: false };
        refused = false;
        gear = 'slow';
        return { ok: false, error: 'refused' };
      },
    },
    () => useErasing(reload, clear),
  );
  await tick(10);
  await act(async () => void hook.current().start());
  expect(hook.current().state.kind).toBe('failed');
  await act(async () => void hook.current().start());
  expect(hook.current().state).toEqual({ kind: 'waiting', refused: null });
  answer({ ok: true, erasing: true });
  await tick(1100);
  gear = 'free';
  await tick(2100);
  expect(hook.current().state).toEqual({ kind: 'done' });
  expect(clear).toHaveBeenCalled();
});

it('drops an erased conversation when a chat event overtakes the reload', async () => {
  let push!: (event: ChatEvent) => void;
  let conversations: ConversationSummary[] = [{ id: 'c1', title: 'Old', time: '' }];
  const hook = mount(
    {
      listConversations: () => {
        const now = conversations;
        return new Promise((resolve) => {
          setTimeout(() => resolve({ ok: true, conversations: now }), 20);
        });
      },
      getConversation: async () => ({ ok: true, messages: [{ role: 'user', text: 'PRIVATE' }] }),
      onChatEvent: (listener: typeof push) => {
        push = listener;
        return () => {};
      },
      stopAllAnswers: async () => {},
    },
    () => useChat(true),
  );
  await tick(100);
  act(() => hook.current().open('c1'));
  await tick(10);
  expect(JSON.stringify(hook.current().state)).toContain('PRIVATE');
  conversations = [];
  act(() => hook.current().reload());
  await tick(5);
  act(() => push({ event: 'done', call: 'other', conversation: 'c1', stopped: true }));
  await tick(100);
  expect(JSON.stringify(hook.current().state)).not.toContain('PRIVATE');
});

it('reads the chat list as soon as the agent runs, though an earlier read is not over', async () => {
  let running = false;
  const conversations: ConversationSummary[] = [{ id: 'c1', title: 'Kept', time: '' }];
  const listConversations = vi
    .fn(async () => ({ ok: true, conversations }))
    .mockImplementationOnce(
      () =>
        new Promise<never>((_, reject) => {
          setTimeout(() => reject(new Error('starting')), 50);
        }),
    );
  const hook = mount(
    { listConversations, onChatEvent: () => () => {}, stopAllAnswers: async () => {} },
    () => useChat(running),
  );
  await tick(10);
  running = true;
  hook.again();
  await tick(100);
  expect(hook.current().state.conversations).toEqual(conversations);
  // The retries are over; the look for changes a phone made comes later.
  await tick(listRetryMs + 500);
  expect(listConversations).toHaveBeenCalledTimes(2);
});

it('clears the failure of More while it asks again', async () => {
  const getDashboardSessions = vi
    .fn((): Promise<unknown> => new Promise(() => {}))
    .mockResolvedValueOnce({ ok: true, kind: 'sessions', rows: [], total: 40, nextOffset: 20 })
    .mockResolvedValueOnce({ ok: false, error: 'refused' });
  const hook = mount({ getDashboardSessions }, () => useSessions({} as SessionsSource));
  await tick(10);
  act(() => hook.current().more());
  await tick(10);
  expect(hook.current().error).toBe('refused');
  act(() => hook.current().more());
  await tick(10);
  expect(hook.current()).toMatchObject({ error: null, loading: true });
});

const show = (visibility: string) =>
  act(async () => {
    Object.defineProperty(document, 'visibilityState', { value: visibility, configurable: true });
    window.dispatchEvent(new Event('visibilitychange'));
  });

it('asks for recommendations on return only when their time has passed', async () => {
  const getRecommendations = vi.fn(async () => ({ ok: true, state: 'done', recommendations: [] }));
  mount({ getRecommendations }, useRecommendations);
  await tick(10);
  getRecommendations.mockClear();
  await show('hidden');
  await tick(60_000);
  await show('visible');
  await tick(10);
  expect(getRecommendations).not.toHaveBeenCalled();
  await show('hidden');
  await tick(8 * 3_600_000);
  expect(getRecommendations).not.toHaveBeenCalled();
  await show('visible');
  await tick(10);
  expect(getRecommendations).toHaveBeenCalledTimes(1);
});

it('stops asking for the history while the dashboard is covered', async () => {
  const getDashboardNumbers = vi.fn(
    async (): Promise<unknown> => ({
      ok: false,
      error: 'reading',
      reading: true,
    }),
  );
  const bridge = {
    getSettings: async () => settings,
    getDashboardDocument: async () => file,
    getDashboardNumbers,
  };
  let kind = '';
  function Dashboard() {
    ({ kind } = useDashboard(new Date(2026, 10, 26)).state);
    return null;
  }
  const page = (visible: boolean) => (
    <DashboardVisible.Provider value={visible}>
      <Dashboard />
    </DashboardVisible.Provider>
  );
  const tree = mountTree(bridge, page(true));
  await tick(4100);
  expect(getDashboardNumbers.mock.calls.length).toBeGreaterThan(1);
  tree.render(page(false));
  await tick(2100);
  getDashboardNumbers.mockClear();
  await tick(20_000);
  expect(getDashboardNumbers).not.toHaveBeenCalled();
  tree.render(page(true));
  await tick(10);
  expect(kind).toBe('reading');
  getDashboardNumbers.mockResolvedValue({ ok: true, totalMinutes: 0, groups: [] });
  await tick(2100);
  expect(kind).toBe('ready');
});

it('asks one at a time what a setup did to Memory, and keeps the answer when the agent fails', async () => {
  const waiting: ((result: object) => void)[] = [];
  const getDashboardSetup = vi.fn(() => new Promise((resolve) => waiting.push(resolve)));
  const answer = async (result: object) => {
    waiting.shift()?.(result);
    await tick(1);
  };
  const page = mount({ getDashboardSetup }, () => useSetupMemory(false));
  await tick(20_000);
  expect(getDashboardSetup).toHaveBeenCalledTimes(1);
  await answer({ ok: true, status: { state: 'failed', memory: 'incomplete' } });
  expect(page.current()).toBe('incomplete');
  await tick(5000);
  await answer({ ok: false, error: 'offline' });
  expect(page.current()).toBe('incomplete');
  await tick(5000);
  await answer({ ok: true, status: { state: 'done' } });
  expect(page.current()).toBeUndefined();
  page.unmount();
  await tick(20_000);
  expect(getDashboardSetup).toHaveBeenCalledTimes(3);
});

it('does not ask what a setup did to Memory while the profile starts', async () => {
  const getDashboardSetup = vi.fn(async () => ({ ok: true, status: { state: 'done' } }));
  mount({ getDashboardSetup }, () => useSetupMemory(true));
  await tick(20_000);
  expect(getDashboardSetup).not.toHaveBeenCalled();
});
