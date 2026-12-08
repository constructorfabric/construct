import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createClaudeMemoryHandlers } from '../src/claude-memory-calls';

// A fake agent that records the lines it gets and answers each with `reply`.
async function withFakeAgent(
  reply: string,
  check: (
    handlers: ReturnType<typeof createClaudeMemoryHandlers>,
    lines: readonly string[],
  ) => Promise<void>,
): Promise<void> {
  const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
  mkdirSync(path.join(runtimeDir, 'construct'));
  const lines: string[] = [];
  const server = net.createServer((client) => {
    client.setEncoding('utf8');
    client.once('data', (data: string) => {
      lines.push(data.trim());
      client.end(`${reply}\n`);
    });
  });
  await new Promise<void>((resolve) => {
    server.listen(path.join(runtimeDir, 'construct', 'agent.sock'), resolve);
  });
  try {
    await check(
      createClaudeMemoryHandlers({ env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' }),
      lines,
    );
  } finally {
    await new Promise((resolve) => server.close(resolve));
    rmSync(runtimeDir, { recursive: true, force: true });
  }
}

describe('the Claude handlers', () => {
  it('send one fixed command each, of the Claude the window names', async () => {
    for (const [name, target, command] of [
      ['get', 'code', 'claude-memory-get'],
      ['connect', 'code', 'claude-memory-connect'],
      ['disconnect', 'code', 'claude-memory-disconnect'],
      ['get', 'app', 'claude-app-memory-get'],
      ['connect', 'app', 'claude-app-memory-connect'],
      ['disconnect', 'app', 'claude-app-memory-disconnect'],
    ] as const) {
      await withFakeAgent('{"state":"connected"}', async (handlers, lines) => {
        expect(await handlers[name](target)).toEqual({ ok: true, state: 'connected' });
        expect(lines).toEqual([command]);
      });
    }
  });

  it('send nothing for a Claude the window does not know', async () => {
    await withFakeAgent('{"state":"connected"}', async (handlers, lines) => {
      for (const target of ['desktop', 'code x', undefined, 1]) {
        expect(await handlers.connect(target)).toEqual({
          ok: false,
          error: 'there is no such Claude',
        });
      }
      expect(lines).toEqual([]);
    });
  });

  it('give the error of the agent as it is', async () => {
    await withFakeAgent('{"error":"Claude Code did not add Construct"}', async (handlers) => {
      expect(await handlers.connect('code')).toEqual({
        ok: false,
        error: 'Claude Code did not add Construct',
      });
    });
  });

  it('give a plain reason when nobody is there', async () => {
    const handlers = createClaudeMemoryHandlers({
      env: { XDG_RUNTIME_DIR: path.join(tmpdir(), 'cb-nobody-here') },
      platform: 'linux',
    });
    const result = await handlers.get('app');
    expect(result.ok).toBe(false);
  });
});
