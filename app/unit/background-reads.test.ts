// @vitest-environment jsdom
import { act } from 'react';
import { beforeEach, expect, it, vi } from 'vitest';
import type { ConstructAgentApi } from '../src/agent-status';
import type { MatchResult, ProfileResult } from '../src/memory-protocol';
import { useChat } from '../src/ui/useChat';
import { useDashboard } from '../src/ui/useDashboard';
import { useMemory } from '../src/ui/useMemory';
import { useSuggestions } from '../src/ui/useSuggestions';
import { mountHook } from './renderer-hook';

/** A poll must not disturb what the page shows: not an error, a list or a match. */
const refused = { ok: false as const, error: 'no agent' };
const never = () => new Promise<never>(() => {});

beforeEach(() => {
  vi.useFakeTimers();
});

const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

const reader = { getSettings: async () => refused, getDashboardDocument: async () => refused };

const failing: [
  string,
  number,
  Partial<ConstructAgentApi>,
  keyof ConstructAgentApi,
  () => string,
][] = [
  [
    'Memory',
    3000,
    {
      ...reader,
      getMemoryVersion: async () => refused,
      getMemoryProfile: async () => refused,
    },
    'getMemoryProfile',
    () => useMemory().state.kind,
  ],
  [
    'the dashboard',
    2000,
    reader,
    'getDashboardDocument',
    () => useDashboard(new Date(2026, 10, 26)).state.kind,
  ],
  [
    'the suggestions',
    5000,
    { getSuggestions: async () => refused },
    'getSuggestions',
    () => useSuggestions({ owner: 1, replaced: null, asking: true }).state.kind,
  ],
  [
    'the chat list',
    2000,
    {
      listConversations: async () => refused,
      onChatEvent: () => () => {},
      stopAllAnswers: async () => {},
    },
    'listConversations',
    () => (useChat(false).state.notice === null ? 'reading' : 'failed'),
  ],
];

it.each(failing)('keeps the failure of %s on show while it asks again', async (...row) => {
  const [, period, bridge, method, useValue] = row;
  const live = { ...bridge };
  const hook = mountHook(live, useValue);
  await tick(10);
  expect(hook.current()).toBe('failed');
  // The next poll goes out and stays out, as with an agent that hangs.
  const asked = vi.fn(never);
  Object.assign(live, { [method]: asked });
  await tick(period + 10);
  expect(asked).toHaveBeenCalled();
  expect(hook.current()).toBe('failed');
  hook.unmount();
});

const fact = (id: string, name: string) => ({
  entity_kind: 'project',
  fact_id: id,
  property: 'project',
  value: { name },
  stored_at: '2026-11-20T10:00:00Z',
});

const profile: ProfileResult = {
  ok: true,
  categories: [{ entity_kind: 'project', facts: [fact('p-onboarding', 'Construct onboarding')] }],
};

it('says so when a profile that was read can no longer be read', async () => {
  const live = {
    ...reader,
    getMemoryVersion: async () => ({ ok: true as const, version: 1 }),
    getMemoryProfile: async () => profile,
  } as Partial<ConstructAgentApi>;
  const hook = mountHook(live, useMemory);
  await tick(10);
  expect(hook.current().state.kind).toBe('ready');
  Object.assign(live, {
    getMemoryVersion: async () => refused,
    getMemoryProfile: async () => refused,
  });
  await tick(6100);
  expect(hook.current().state).toEqual({ kind: 'failed', reason: 'no agent' });
  Object.assign(live, {
    getMemoryVersion: async () => ({ ok: true, version: 1 }),
    getMemoryProfile: async () => profile,
  });
  await tick(3100);
  expect(hook.current().state.kind).toBe('ready');
  hook.unmount();
});

const taskRow = (project: string) => ({
  key: project,
  minutes: 30,
  share: 1,
  sessions: 1,
  task: {
    name: `Work on ${project}`,
    project,
    activity: 'Development',
    product: '',
    ticket: '',
    ticketUrl: '',
    unclear: false,
  },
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
    hiddenProjects: [] as string[],
    projectNames: {},
  },
};

it('keeps the matches it knows while the agent matches a new name', async () => {
  let projects = ['construct'];
  let answer: () => Promise<MatchResult> = async () => ({
    ok: true,
    state: 'done',
    matches: [{ kind: 'project', name: 'construct', id: 'p-onboarding' }],
  });
  const bridge = {
    getSettings: async () => refused,
    getMemoryVersion: async () => ({ ok: true, version: 1 }),
    getMemoryProfile: async () => profile,
    getDashboardDocument: async () => file,
    getDashboardNumbers: async () => ({
      ok: true,
      totalMinutes: 30,
      groups: projects.map(taskRow),
    }),
    matchMemoryNames: () => answer(),
  } as unknown as Partial<ConstructAgentApi>;
  const hook = mountHook(bridge, useMemory);
  const matches = () => {
    const { state } = hook.current();
    return state.kind === 'ready' ? state.matches.map((one) => one.name) : state.kind;
  };
  await tick(10);
  expect(matches()).toEqual(['construct']);
  // The Time tracker counts a project of another name, and the agent's model takes its time.
  projects = ['construct', 'Roadmap'];
  const working = vi.fn(async (): Promise<MatchResult> => ({
    ok: true,
    state: 'working',
    matches: [],
  }));
  answer = working;
  await tick(18_100);
  expect(working).toHaveBeenCalled();
  expect(matches()).toEqual(['construct']);
  hook.unmount();
});

it('keeps the numbers on show when a hidden project is recounted while the history is read', async () => {
  const live = {
    getSettings: async () => refused,
    getDashboardDocument: async () => file,
    getDashboardNumbers: async () => ({ ok: true, totalMinutes: 30, groups: [taskRow('Billing')] }),
  } as unknown as Partial<ConstructAgentApi>;
  const hook = mountHook(live, () => useDashboard(new Date(2026, 10, 26)));
  await tick(10);
  // The settings are not read, so the page says so; read them to count a whole page.
  Object.assign(live, {
    getSettings: async () => ({
      ok: true,
      supportsScreen: false,
      collection: { enabled: true, screen: false },
    }),
  });
  await tick(16_000);
  expect(hook.current().state.kind).toBe('ready');
  const recount = vi.fn(async () => ({ ok: false, error: 'reading', reading: true }));
  Object.assign(live, {
    getDashboardNumbers: recount,
    getDashboardDocument: async () => ({
      ...file,
      document: { ...file.document, hiddenProjects: ['Other'] },
    }),
  });
  await tick(2100);
  expect(recount).toHaveBeenCalled();
  expect(hook.current().state.kind).toBe('ready');
  hook.unmount();
});
