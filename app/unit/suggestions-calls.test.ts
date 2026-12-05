import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createSuggestionsHandlers } from '../src/suggestions-calls';

// A fake agent that records the lines it gets and answers each with `reply`.
async function withFakeAgent(
  reply: string,
  check: (
    handlers: ReturnType<typeof createSuggestionsHandlers>,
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
      createSuggestionsHandlers({ env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' }),
      lines,
    );
  } finally {
    await new Promise((resolve) => server.close(resolve));
    rmSync(runtimeDir, { recursive: true, force: true });
  }
}

describe('the suggestions handlers', () => {
  it('ask for every suggestion with one fixed command', async () => {
    await withFakeAgent('{"suggestions":[]}', async (handlers, lines) => {
      expect(await handlers.list()).toEqual({ ok: true, suggestions: [] });
      expect(lines).toEqual(['suggestions-all']);
    });
  });

  it('dismiss by an id of the agent’s shape', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"idea","state":"dismissed"}}',
      async (handlers, lines) => {
        expect(await handlers.dismiss('00000000000000aa')).toEqual({ ok: true });
        expect(lines).toEqual(['suggestion-dismiss 00000000000000aa']);
      },
    );
  });

  it('send nothing for an id that is not one', async () => {
    await withFakeAgent('{"suggestion":{}}', async (handlers, lines) => {
      for (const id of ['x y', '00000000000000aa\nsettings-get', undefined]) {
        expect((await handlers.dismiss(id)).ok).toBe(false);
      }
      expect(lines).toEqual([]);
    });
  });

  it('say why when the agent cannot be reached or answers wrongly', async () => {
    await withFakeAgent('not json', async (handlers) => {
      expect((await handlers.list()).ok).toBe(false);
    });
  });

  it('close by an id of the agent’s shape', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"idea","state":"closed"}}',
      async (handlers, lines) => {
        expect(await handlers.close('00000000000000aa')).toEqual({ ok: true });
        expect(lines).toEqual(['suggestion-close 00000000000000aa']);
        expect((await handlers.close('x y')).ok).toBe(false);
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('send a reply as one line of JSON, and nothing for a bad id or an empty or long reply', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"idea","state":"open"}}',
      async (handlers, lines) => {
        expect(await handlers.reply('00000000000000aa', 'Yes\nplease')).toEqual({ ok: true });
        expect(lines).toEqual([
          'suggestion-reply {"id":"00000000000000aa","reply":"Yes\\nplease"}',
        ]);
        for (const [id, reply] of [
          ['x y', 'Yes'],
          ['00000000000000aa', '  '],
          ['00000000000000aa', 7],
          ['00000000000000aa', 'a'.repeat(4001)],
        ] as const) {
          expect((await handlers.reply(id, reply)).ok).toBe(false);
        }
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('say why when the agent refuses a reply', async () => {
    await withFakeAgent('{"error":"no finished run to reply to"}', async (handlers) => {
      expect(await handlers.reply('00000000000000aa', 'Yes')).toEqual({
        ok: false,
        error: 'no finished run to reply to',
      });
    });
  });

  it('take an answer longer than the settings cap, as a run’s final message can be', async () => {
    const message = 'm'.repeat(6000);
    await withFakeAgent(
      JSON.stringify({
        suggestion: {
          id: '00000000000000aa',
          kind: 'idea',
          state: 'open',
          run: { status: 'done', message },
        },
      }),
      async (handlers) => {
        expect(await handlers.reply('00000000000000aa', 'Yes')).toEqual({ ok: true });
      },
    );
  });
});
