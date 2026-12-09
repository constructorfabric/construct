import { describe, expect, it } from 'vitest';
import { memoryClientLine, parseMemoryClientReply } from '../src/memory-client-protocol';

describe('a memory client reply', () => {
  it('gives each state the agent answers', () => {
    for (const state of ['connected', 'not_connected', 'not_installed'] as const) {
      expect(parseMemoryClientReply(JSON.stringify({ state }))).toEqual({ ok: true, state });
    }
  });

  it('gives the error of the agent as it is', () => {
    expect(parseMemoryClientReply('{"error":"Claude Code did not add Construct"}')).toEqual({
      ok: false,
      error: 'Claude Code did not add Construct',
    });
  });

  it('refuses a state the window does not know', () => {
    expect(() => parseMemoryClientReply('{"state":"half"}')).toThrow();
    expect(() => parseMemoryClientReply('{"state":"no_claude_code"}')).toThrow();
    expect(() => parseMemoryClientReply('{}')).toThrow();
    expect(() => parseMemoryClientReply('[]')).toThrow();
  });
});

describe('a memory client command', () => {
  it('is the agent command of the action for each client', () => {
    expect(memoryClientLine('claude-code', 'connect')).toBe('claude-memory-connect');
    expect(memoryClientLine('claude-app', 'disconnect')).toBe('claude-app-memory-disconnect');
    expect(memoryClientLine('codex', 'get')).toBe('codex-memory-get');
  });
});
