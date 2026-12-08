import { describe, expect, it } from 'vitest';
import { claudeMemoryLine, parseClaudeMemoryReply } from '../src/claude-memory-protocol';

describe('a Claude reply', () => {
  it('gives each state the agent answers', () => {
    for (const state of ['connected', 'not_connected', 'not_installed'] as const) {
      expect(parseClaudeMemoryReply(JSON.stringify({ state }))).toEqual({ ok: true, state });
    }
  });

  it('gives the error of the agent as it is', () => {
    expect(parseClaudeMemoryReply('{"error":"Claude Code did not add Construct"}')).toEqual({
      ok: false,
      error: 'Claude Code did not add Construct',
    });
  });

  it('refuses a state the window does not know', () => {
    expect(() => parseClaudeMemoryReply('{"state":"half"}')).toThrow();
    expect(() => parseClaudeMemoryReply('{"state":"no_claude_code"}')).toThrow();
    expect(() => parseClaudeMemoryReply('{}')).toThrow();
    expect(() => parseClaudeMemoryReply('[]')).toThrow();
  });
});

describe('a Claude command', () => {
  it('is the agent command of the action for each Claude', () => {
    expect(claudeMemoryLine('code', 'connect')).toBe('claude-memory-connect');
    expect(claudeMemoryLine('app', 'disconnect')).toBe('claude-app-memory-disconnect');
  });
});
