import { describe, expect, it } from 'vitest';
import { parseClaudeMemoryReply } from '../src/claude-memory-protocol';

describe('a Claude Code reply', () => {
  it('gives each state the agent answers', () => {
    for (const state of ['connected', 'not_connected', 'no_claude_code'] as const) {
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
    expect(() => parseClaudeMemoryReply('{}')).toThrow();
    expect(() => parseClaudeMemoryReply('[]')).toThrow();
  });
});
