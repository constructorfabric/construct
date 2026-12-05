import { describe, expect, it } from 'vitest';
import type { AgentStatus, Connector, ScreenCollection } from '../src/agent-status';
import { allWorking, collectionProblems } from '../src/ui/collection-problems';

const connector = (state: Connector['state']): Connector => ({
  name: 'codex',
  state,
  turns: 0,
  skipped: 0,
  unreadable: 0,
  notInstalled: false,
});
const screen = (state: ScreenCollection['state']): ScreenCollection => ({
  state,
  samplesToday: 0,
  missing: [],
});
const running = (rest: Partial<Extract<AgentStatus, { state: 'running' }>> = {}): AgentStatus => ({
  state: 'running',
  version: '1',
  pid: 1,
  startAtLogin: 'registered',
  database: { state: 'ready' },
  construct: { state: 'ready' },
  ...rest,
});

describe('collectionProblems', () => {
  it('counts a failed tool, and a screen that failed or lacks a permission', () => {
    expect(collectionProblems([connector('failed'), connector('off')], undefined)).toBe(1);
    expect(collectionProblems([], screen('failed'))).toBe(1);
    expect(collectionProblems([], screen('needs_permission'))).toBe(1);
    expect(collectionProblems([connector('collecting')], screen('off'))).toBe(0);
  });
});

describe('allWorking', () => {
  it('holds for a running agent with nothing wrong', () => {
    expect(
      allWorking(running({ connectors: [connector('collecting')], screen: screen('off') })),
    ).toBe(true);
  });

  it('does not hold when the screen needs a permission or failed', () => {
    expect(allWorking(running({ screen: screen('needs_permission') }))).toBe(false);
    expect(allWorking(running({ screen: screen('failed') }))).toBe(false);
  });

  it('does not hold for a failed tool, a part that is not ready, or an agent that is not running', () => {
    expect(allWorking(running({ connectors: [connector('failed')] }))).toBe(false);
    expect(allWorking(running({ database: { state: 'starting' } }))).toBe(false);
    expect(allWorking(running({ construct: { state: 'failed' } }))).toBe(false);
    expect(allWorking({ state: 'stopped', reason: 'x', startAtLogin: 'unknown' })).toBe(false);
  });
});
