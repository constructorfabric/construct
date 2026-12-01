import { describe, expect, it } from 'vitest';
import { parseClaudeCodeReply } from '../src/claude-code-protocol';

const line = (body: string) => `{"harness":"claude-code","text":"t",${body}}`;

describe('parseClaudeCodeReply', () => {
  it('reads a Claude Code that works, with its version and how it is signed in', () => {
    expect(
      parseClaudeCodeReply(
        line(
          '"result":"works","installed":true,"signed_in":true,"version":"2.1.0","signed_in_with":"Max"',
        ),
      ),
    ).toEqual({
      ok: true,
      claudeCode: {
        result: 'works',
        text: 't',
        version: '2.1.0',
        signedInWith: 'Max',
      },
    });
  });

  it.each(['not installed', 'not signed in', 'does not start'] as const)('reads %s', (result) => {
    expect(parseClaudeCodeReply(line(`"result":"${result}"`))).toEqual({
      ok: true,
      claudeCode: { result, text: 't' },
    });
  });

  it('gives an error of the agent as a value', () => {
    expect(parseClaudeCodeReply('{"error":"busy"}')).toEqual({ ok: false, error: 'busy' });
  });

  it('refuses the answer of a model Test: the choice was not in force', () => {
    // Everything else is there, so only the missing harness can make it fail.
    expect(() =>
      parseClaudeCodeReply('{"result":"works","text":"t","installed":true,"signed_in":true}'),
    ).toThrow('not a Claude Code check');
    expect(() =>
      parseClaudeCodeReply(
        '{"harness":"model","result":"works","text":"t","installed":true,"signed_in":true}',
      ),
    ).toThrow('not a Claude Code check');
  });

  it.each([['an unknown result', '"result":"odd","installed":true,"signed_in":true']])(
    'refuses %s',
    (_name, body) => {
      expect(() => parseClaudeCodeReply(line(body))).toThrow('not a Claude Code check');
    },
  );

  it('refuses an answer with no text', () => {
    expect(() => parseClaudeCodeReply('{"harness":"claude-code","result":"works"}')).toThrow(
      'not a Claude Code check',
    );
  });
});
