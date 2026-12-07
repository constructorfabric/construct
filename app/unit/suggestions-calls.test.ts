import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { addItemLimits, createSuggestionsHandlers } from '../src/suggestions-calls';

// A fake agent that records the lines it gets and answers each with `reply`, after `delayMs`.
async function withFakeAgent(
  reply: string,
  check: (
    handlers: ReturnType<typeof createSuggestionsHandlers>,
    lines: readonly string[],
  ) => Promise<void>,
  delayMs = 0,
): Promise<void> {
  const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
  mkdirSync(path.join(runtimeDir, 'construct'));
  const lines: string[] = [];
  const server = net.createServer((client) => {
    client.setEncoding('utf8');
    client.once('data', (data: string) => {
      lines.push(data.trim());
      setTimeout(() => {
        client.end(`${reply}\n`);
      }, delayMs);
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

  it('start a run by option as one line of JSON, and keep Add as my item as its own command', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"request","state":"open"}}',
      async (handlers, lines) => {
        expect(await handlers.choose('00000000000000aa', 'do_it')).toEqual({ ok: true });
        expect(await handlers.choose('00000000000000aa', 'add_item')).toEqual({ ok: true });
        expect(lines).toEqual([
          'suggestion-run {"id":"00000000000000aa","option":"do_it"}',
          'suggestion-add-item 00000000000000aa',
        ]);
      },
    );
  });

  it('wait for Add as my item past the five seconds the other quick commands get', async () => {
    // The agent asks the host to plan the commitment, which takes as long as the host's model.
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"request","state":"closed"}}',
      async (handlers, lines) => {
        expect(await handlers.choose('00000000000000aa', 'add_item')).toEqual({ ok: true });
        expect(lines).toEqual(['suggestion-add-item 00000000000000aa']);
      },
      5500,
    );
    // The deadline covers the agent's two calls of 27 seconds each, with what it does around them.
    expect(addItemLimits.deadlineMs).toBeGreaterThanOrEqual(2 * 60 * 1000);
  }, 20_000);

  it('send nothing for a bad id or an option of another shape', async () => {
    await withFakeAgent('{"suggestion":{}}', async (handlers, lines) => {
      for (const [id, option] of [
        ['x y', 'do_it'],
        ['00000000000000aa', 'do it'],
        ['00000000000000aa', 'do_it\nsettings-get'],
        ['00000000000000aa', undefined],
      ] as const) {
        expect((await handlers.choose(id, option)).ok).toBe(false);
      }
      expect(lines).toEqual([]);
    });
  });

  it('say why when the agent does not run an option', async () => {
    await withFakeAgent('{"error":"a run is going on this suggestion"}', async (handlers) => {
      expect(await handlers.choose('00000000000000aa', 'do_it')).toEqual({
        ok: false,
        error: 'a run is going on this suggestion',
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

  it('asks for the preview of an option and reads the list the agent gives', async () => {
    const reply = JSON.stringify({
      uses: { skills: ['review', 'deploy'], preferences: ['I keep pull requests small.', ' '] },
    });
    await withFakeAgent(reply, async (handlers, lines) => {
      expect(await handlers.preview('00000000000000aa', 'do_it')).toEqual({
        ok: true,
        uses: { skills: ['review', 'deploy'], preferences: ['I keep pull requests small.'] },
        place: null,
      });
      expect(lines).toEqual(['suggestion-preview {"id":"00000000000000aa","option":"do_it"}']);
      // Keeping it in Memory runs nothing, so there is nothing to preview; bad ids go nowhere.
      for (const [id, option] of [
        ['00000000000000aa', 'add_item'],
        ['x', 'do_it'],
        ['00000000000000aa', 'Do It; rm'],
      ]) {
        expect((await handlers.preview(id, option)).ok).toBe(false);
      }
      expect(lines).toHaveLength(1);
    });
  });

  it('passes on why the agent has no preview', async () => {
    await withFakeAgent(JSON.stringify({ error: 'no open suggestion has this id' }), async (h) => {
      expect(await h.preview('00000000000000aa', 'do_it')).toEqual({
        ok: false,
        error: 'no open suggestion has this id',
      });
    });
  });
});
