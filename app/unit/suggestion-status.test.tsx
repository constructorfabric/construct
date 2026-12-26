// @vitest-environment jsdom
import { act } from 'react';
import { beforeEach, expect, it, vi } from 'vitest';
import { SuggestionProvider, WorkspaceSuggestions } from '../src/ui/App';
import { LogMyTime } from '../src/ui/LogMyTime';
import type { AgentReach } from '../src/ui/queries/suggestions';
import { mountTree } from './renderer-hook';

/** What the suggestion pages keep on show when a status cannot be read or the agent restarts. */
beforeEach(() => {
  vi.useFakeTimers();
});

const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });

const run = (status: string) => ({
  status,
  message: 'did it',
  option: 'do',
  folder: '/w',
  skills: [],
  began: true,
});
const suggestion = (id: string, status: string | null, kind = 'idea') => ({
  id,
  kind,
  from: 'you',
  what: id,
  line: 'x',
  source: 's',
  time: '2026-12-01T10:00:00Z',
  quote: '',
  choices: [
    { id: 'do', label: 'Do', does: 'does' },
    { id: 'dismiss', label: 'No', does: 'x' },
  ],
  links: [],
  facts: [],
  task: null,
  state: 'open',
  run: status === null ? null : run(status),
});
const list = {
  ok: true,
  suggestions: [
    suggestion('fresh', null),
    suggestion('going', 'running'),
    suggestion('ended', 'done'),
  ],
};
const bridge = () => ({
  getSuggestions: vi.fn(async (): Promise<unknown> => list),
  previewSuggestion: vi.fn(
    async (): Promise<unknown> => ({
      ok: true,
      uses: { skills: ['skill-one'], preferences: [] },
      place: { folder: '/w', generic: false },
    }),
  ),
  getSuggestionProgress: async () => ({
    ok: true,
    running: true,
    session: 'S',
    last: 1,
    entries: [{ seq: 1, kind: 'text', text: 'STEP-ONE' }],
  }),
  canContinueSuggestion: async () => ({ ok: true, available: true, mode: 'resume' }),
});

const page = (reach: AgentReach) => (
  <SuggestionProvider reach={reach}>
    <WorkspaceSuggestions onOpenThing={() => {}} />
  </SuggestionProvider>
);

async function openDetail(element: HTMLElement, id: string) {
  const row = () => element.querySelector<HTMLElement>(`[data-suggestion-open="${id}"]`);
  for (const tab of element.querySelectorAll<HTMLElement>('[role=tab]')) {
    if (row()) break;
    act(() => tab.click());
    await tick(10);
  }
  act(() => row()?.click());
  await tick(50);
}

const steps = (element: HTMLElement) => element.textContent?.includes('STEP-ONE') ?? false;
const preview = (element: HTMLElement) => element.querySelector('[data-preview]') !== null;
const goOn = (element: HTMLElement) => element.querySelector('[data-continue]') !== null;

it.each([
  ['the steps of a run', 'going', steps],
  ['the run preview', 'fresh', preview],
  ['Continue in Claude', 'ended', goOn],
])('keeps %s while the status is unknown', async (_name, id, shows) => {
  const tree = mountTree(bridge(), page(41));
  await tick(50);
  await openDetail(tree.element, id);
  expect(shows(tree.element)).toBe(true);
  tree.render(page('waiting'));
  await tick(1500);
  expect(shows(tree.element)).toBe(true);
  tree.render(page(41));
  await tick(1500);
  expect(shows(tree.element)).toBe(true);
});

it('shows a time card that runs when its page opens during an unknown status', async () => {
  const log = (reach: AgentReach, open: boolean) => (
    <SuggestionProvider reach={reach}>{open ? <LogMyTime /> : null}</SuggestionProvider>
  );
  const getSuggestions = async () => ({
    ok: true,
    suggestions: [{ ...suggestion('log-my-time', 'running', 'log_time'), source: 'time-tracker' }],
  });
  const tree = mountTree({ getSuggestions }, log(41, false));
  await tick(50);
  tree.render(log('waiting', false));
  await tick(50);
  tree.render(log('waiting', true));
  await tick(1000);
  expect(tree.element.querySelector('button')?.disabled).toBe(true);
});

it('keeps the list of a replaced agent until the new one answers, but not across a stop', async () => {
  const api = bridge();
  const tree = mountTree(api, page(41));
  await tick(50);
  await openDetail(tree.element, 'going');
  api.getSuggestions.mockImplementation(() => new Promise(() => {}));
  tree.render(page(42));
  await tick(1500);
  expect(steps(tree.element)).toBe(true);
  tree.render(page('absent'));
  await tick(10);
  tree.render(page(43));
  await tick(10);
  expect(steps(tree.element)).toBe(false);
});

it('keeps the preview when the next read of it fails', async () => {
  const api = bridge();
  const tree = mountTree(api, page(41));
  await tick(50);
  await openDetail(tree.element, 'fresh');
  expect(preview(tree.element)).toBe(true);
  api.previewSuggestion.mockClear();
  api.previewSuggestion.mockResolvedValue({ ok: false, error: 'busy' });
  // Another process is asked again.
  tree.render(page(42));
  await tick(1000);
  expect(api.previewSuggestion).toHaveBeenCalled();
  expect(preview(tree.element)).toBe(true);
});
