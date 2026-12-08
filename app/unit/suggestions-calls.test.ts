import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { addItemLimits, createSuggestionsHandlers } from '../src/suggestions-calls';
import type { DesktopHost } from '../src/suggestions-calls';

/** A computer with the Claude desktop app on it, which records the links it is asked to open. */
function desktopWith(installed: boolean, opened: string[] = []): DesktopHost {
  return {
    installed: () => installed,
    open: (link) => {
      opened.push(link);
      return Promise.resolve();
    },
  };
}

// A fake agent that records the lines it gets and answers each with `reply`, after `delayMs`.
async function withFakeAgent(
  reply: string,
  check: (
    handlers: ReturnType<typeof createSuggestionsHandlers>,
    lines: readonly string[],
  ) => Promise<void>,
  delayMs = 0,
  desktop: DesktopHost = desktopWith(true),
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
      createSuggestionsHandlers(
        { env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' },
        desktop,
      ),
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

  it('ask for the time suggestion with one fixed command and read the id it makes', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000bb","kind":"request","state":"open"}}',
      async (handlers, lines) => {
        expect(await handlers.timeCard()).toEqual({
          ok: true,
          id: '00000000000000bb',
          running: false,
        });
        expect(lines).toEqual(['suggestion-time-card']);
      },
    );
  });

  it('pass on the line of why there is no time suggestion', async () => {
    await withFakeAgent('{"error":"Nothing to submit since 5 Dec 10:15"}', async (handlers) => {
      expect(await handlers.timeCard()).toEqual({
        ok: false,
        error: 'Nothing to submit since 5 Dec 10:15',
      });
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

  it('send what the person typed as one run line, and nothing for a bad id or empty or long words', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"idea","state":"open","run":{"status":"done","message":"ok"}}}',
      async (handlers, lines) => {
        expect(await handlers.instruct('00000000000000aa', 'Fix it\nnow')).toEqual({
          ok: true,
          failed: false,
        });
        expect(lines).toEqual([
          'suggestion-run {"id":"00000000000000aa","option":"instruct","instruction":"Fix it\\nnow"}',
        ]);
        for (const [id, instruction] of [
          ['x y', 'Fix it'],
          ['00000000000000aa', '  '],
          ['00000000000000aa', 7],
          ['00000000000000aa', 'a'.repeat(4001)],
        ] as const) {
          expect((await handlers.instruct(id, instruction)).ok).toBe(false);
        }
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('tell that the run of an instruction failed, and why the agent refuses one', async () => {
    await withFakeAgent(
      '{"suggestion":{"id":"00000000000000aa","kind":"idea","state":"open","run":{"status":"failed","message":"No claude"}}}',
      async (handlers) => {
        expect(await handlers.instruct('00000000000000aa', 'Fix it')).toEqual({
          ok: true,
          failed: true,
        });
      },
    );
    await withFakeAgent('{"error":"this suggestion has an option to run"}', async (handlers) => {
      expect(await handlers.instruct('00000000000000aa', 'Fix it')).toEqual({
        ok: false,
        error: 'this suggestion has an option to run',
      });
    });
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

  it('asks for the preview of the words typed so far, for the option instruct and no other', async () => {
    const reply = JSON.stringify({
      uses: { skills: [], preferences: [] },
      folder: '/w/atlas',
      generic: false,
    });
    await withFakeAgent(reply, async (handlers, lines) => {
      const link = 'Fix the typo in https://github.com/acme/atlas/pull/12';
      expect(await handlers.preview('00000000000000aa', 'instruct', link)).toEqual({
        ok: true,
        uses: { skills: [], preferences: [] },
        place: { folder: '/w/atlas', generic: false },
      });
      expect((await handlers.preview('00000000000000aa', 'instruct', '')).ok).toBe(true);
      expect(lines).toEqual([
        `suggestion-preview ${JSON.stringify({ id: '00000000000000aa', option: 'instruct', instruction: link })}`,
        'suggestion-preview {"id":"00000000000000aa","option":"instruct","instruction":""}',
      ]);
      // Words go with no other option, are text, and are not longer than a send takes.
      for (const [option, words] of [
        ['do_it', 'Fix it'],
        ['instruct', 7],
        ['instruct', 'a'.repeat(4001)],
      ] as const) {
        expect((await handlers.preview('00000000000000aa', option, words)).ok).toBe(false);
      }
      expect(lines).toHaveLength(2);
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

  it('ask for the steps of a run after the last entry known, by an id of the agent’s shape', async () => {
    await withFakeAgent(
      '{"running":true,"session":"s1","last":2,"entries":[{"seq":2,"kind":"tool","text":"Reading a"}]}',
      async (handlers, lines) => {
        expect(await handlers.progress('00000000000000aa', 1)).toEqual({
          ok: true,
          running: true,
          session: 's1',
          last: 2,
          entries: [{ seq: 2, kind: 'tool', text: 'Reading a' }],
        });
        expect(lines).toEqual(['suggestion-progress {"id":"00000000000000aa","after":1}']);
      },
    );
  });

  it('send nothing for the steps of what is not a suggestion, or after what is not a count', async () => {
    await withFakeAgent('{}', async (handlers, lines) => {
      for (const [id, after] of [
        ['nope', 0],
        ['00000000000000aa\nsettings-get', 0],
        ['00000000000000aa', -1],
        ['00000000000000aa', 1.5],
        ['00000000000000aa', '0'],
        ['00000000000000aa', Number.NaN],
      ] as const) {
        expect(await handlers.progress(id, after)).toEqual({
          ok: false,
          error: 'not a suggestion id',
        });
      }
      expect(lines).toEqual([]);
    });
  });

  it('take the answer of an agent without the steps as an error the page can read', async () => {
    await withFakeAgent(
      '{"error":"unknown command","command":"suggestion-progress"}',
      async (handlers) => {
        expect(await handlers.progress('00000000000000aa', 0)).toEqual({
          ok: false,
          error: 'unknown command',
        });
      },
    );
  });

  const kept = JSON.stringify({
    session: '0f8c2d1e-7b44-4c8a-9a51-3d2e6b7c9a10',
    kept: true,
    folder: '/Users/anna/work/atlas',
    last: 'The script is ready.',
  });
  const gone = JSON.stringify({
    session: '0f8c2d1e-7b44-4c8a-9a51-3d2e6b7c9a10',
    kept: false,
    folder: '/Users/anna/work/atlas',
    last: 'The script is ready.',
  });
  const ask = 'suggestion-session {"id":"00000000000000aa"}';

  it('continue a run by the link of its own session while Claude Code keeps it, and never click for a check', async () => {
    const opened: string[] = [];
    await withFakeAgent(
      kept,
      async (handlers, lines) => {
        expect(await handlers.canContinue('00000000000000aa')).toEqual({
          ok: true,
          available: true,
          reason: '',
          mode: 'resume',
        });
        // The check opens nothing.
        expect(opened).toEqual([]);
        expect(await handlers.continueIn('00000000000000aa')).toEqual({ ok: true });
        expect(opened).toEqual(['claude://resume?session=0f8c2d1e-7b44-4c8a-9a51-3d2e6b7c9a10']);
        expect(lines).toEqual([ask, ask]);
      },
      0,
      desktopWith(true, opened),
    );
  });

  it('start a new session in the run’s folder with its last message when Claude Code has lost the session', async () => {
    const opened: string[] = [];
    await withFakeAgent(
      gone,
      async (handlers) => {
        expect(await handlers.canContinue('00000000000000aa')).toEqual({
          ok: true,
          available: true,
          reason: '',
          mode: 'new',
        });
        expect(await handlers.continueIn('00000000000000aa')).toEqual({ ok: true });
        expect(opened).toHaveLength(1);
        const link = new URL(opened[0] ?? '');
        expect(link.protocol).toBe('claude:');
        expect(link.host).toBe('code');
        expect(link.pathname).toBe('/new');
        expect(link.searchParams.get('folder')).toBe('/Users/anna/work/atlas');
        expect(link.searchParams.get('q')).toContain('The script is ready.');
      },
      0,
      desktopWith(true, opened),
    );
  });

  it('offer nothing without the desktop app, and ask the agent nothing then', async () => {
    const opened: string[] = [];
    await withFakeAgent(
      kept,
      async (handlers, lines) => {
        expect(await handlers.canContinue('00000000000000aa')).toEqual({
          ok: true,
          available: false,
          reason: 'The Claude desktop app is not installed',
          mode: 'resume',
        });
        expect(await handlers.continueIn('00000000000000aa')).toEqual({
          ok: false,
          error: 'The Claude desktop app is not installed',
        });
        expect(opened).toEqual([]);
        expect(lines).toEqual([]);
      },
      0,
      desktopWith(false, opened),
    );
  });

  it('say why when the agent has no session, or cannot be asked, and open nothing', async () => {
    for (const answer of [
      '{"error":"this run has no session to continue"}',
      '{"error":"unknown command"}',
      'not json',
    ]) {
      const opened: string[] = [];
      await withFakeAgent(
        answer,
        async (handlers) => {
          expect((await handlers.canContinue('00000000000000aa')).ok).toBe(false);
          expect((await handlers.continueIn('00000000000000aa')).ok).toBe(false);
          expect(opened).toEqual([]);
        },
        0,
        desktopWith(true, opened),
      );
    }
  });

  it('say why when the desktop app does not take the link', async () => {
    await withFakeAgent(
      kept,
      async (handlers) => {
        expect(await handlers.continueIn('00000000000000aa')).toEqual({
          ok: false,
          error: 'no handler',
        });
      },
      0,
      {
        installed: () => true,
        open: () => Promise.reject(new Error('no handler')),
      },
    );
  });

  it('ask the agent about the session of an id of its shape only', async () => {
    await withFakeAgent('{}', async (handlers, lines) => {
      for (const id of ['', 'x', '00000000000000aa --x', 7, null]) {
        expect(await handlers.canContinue(id)).toEqual({ ok: false, error: 'not a suggestion id' });
        expect(await handlers.continueIn(id)).toEqual({ ok: false, error: 'not a suggestion id' });
      }
      expect(lines).toEqual([]);
    });
  });
});
