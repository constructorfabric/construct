import { parseLine, replyError } from './agent-json';

/** How a Claude Code check ended; the agent's `result` of a Test with Claude Code chosen. */
export const claudeCodeResults = [
  'works',
  'not installed',
  'not signed in',
  'does not start',
] as const;

export type ClaudeCodeResultName = (typeof claudeCodeResults)[number];

/** What a Test with Claude Code chosen found: no tokens are spent for it. */
export interface ClaudeCodeResult {
  readonly result: ClaudeCodeResultName;
  /** The agent's own line next to the result, such as `Signed in with Max`. */
  readonly text: string;
  readonly installed: boolean;
  readonly signedIn: boolean;
  readonly version?: string;
  /** How the person is signed in: a plan such as `Max`, an API key, or another provider. */
  readonly signedInWith?: string;
}

/** The outcome of a Claude Code check: the result, or a text of why the call itself failed. */
export type ClaudeCodeCheck =
  | { readonly ok: true; readonly claudeCode: ClaudeCodeResult }
  | { readonly ok: false; readonly error: string };

/** With Claude Code chosen, the agent answers this with one line and no tokens. */
export const claudeCodeCheckLine = 'settings-test';

/**
 * The answer of `settings-test` with Claude Code chosen. A line without the `claude-code` harness
 * is another Test's, which means the choice was not in force: it is an error, not a result.
 */
export function parseClaudeCodeReply(line: string): ClaudeCodeCheck {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    return { ok: false, error };
  }
  const { result } = reply;
  const known = claudeCodeResults.find((name) => name === result);
  if (
    reply.harness !== 'claude-code' ||
    known === undefined ||
    typeof reply.text !== 'string' ||
    typeof reply.installed !== 'boolean' ||
    typeof reply.signed_in !== 'boolean'
  ) {
    throw new Error('the agent reply is not a Claude Code check');
  }
  return {
    ok: true,
    claudeCode: {
      result: known,
      text: reply.text,
      installed: reply.installed,
      signedIn: reply.signed_in,
      ...(typeof reply.version === 'string' ? { version: reply.version } : {}),
      ...(typeof reply.signed_in_with === 'string' ? { signedInWith: reply.signed_in_with } : {}),
    },
  };
}
