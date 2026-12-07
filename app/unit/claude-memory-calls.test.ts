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

describe('the Claude Code handlers', () => {
  it('send one fixed command each', async () => {
    for (const [name, command] of [
      ['get', 'claude-memory-get'],
      ['connect', 'claude-memory-connect'],
      ['disconnect', 'claude-memory-disconnect'],
    ] as const) {
      await withFakeAgent('{"state":"connected"}', async (handlers, lines) => {
        expect(await handlers[name]()).toEqual({ ok: true, state: 'connected' });
        expect(lines).toEqual([command]);
      });
    }
  });

  it('give the error of the agent as it is', async () => {
    await withFakeAgent('{"error":"Claude Code did not add Construct"}', async (handlers) => {
      expect(await handlers.connect()).toEqual({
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
    const result = await handlers.get();
    expect(result.ok).toBe(false);
  });
});
