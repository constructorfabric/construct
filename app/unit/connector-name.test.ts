import { describe, expect, it } from 'vitest';
import { learnedSourceName } from '../src/ui/connector-name';

describe('learnedSourceName', () => {
  it('names the tool Construct runs, and the connectors, for people', () => {
    expect(learnedSourceName('mcp.manage_facts')).toBe('Your AI tools, through Construct');
    expect(learnedSourceName('claude-code')).toBe('Claude Code');
    expect(learnedSourceName('codex')).toBe('Codex');
    expect(learnedSourceName('chat')).toBe('Chat');
  });

  it('shows a source the app has no name for as the agent sent it', () => {
    expect(learnedSourceName('Zulip')).toBe('Zulip');
  });
});
