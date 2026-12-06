import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createMemoryHandlers, memoryLimits } from '../src/memory-calls';
import type { MemoryLimits } from '../src/memory-calls';
import { startFakeAgent } from './fake-agent';

const token = 'ab'.repeat(32);
const person = '11111111-6a88-4768-9dfc-6bcd5187d9ed';

function node(id: string, kind = 'project', value: unknown = { name: id }, owner?: string): object {
  return {
    fact_id: id,
    property: kind,
    value,
    ...(owner === undefined ? {} : { owner }),
    origin: { kind: 'agent' },
    stored_at: '2026-11-18T10:30:00Z',
  };
}

function profile(kind: string, facts: object[]): string {
  return JSON.stringify({ subject_id: person, categories: [{ entity_kind: kind, facts }] });
}

function page(items: object[], next: string | null, version: number | null = 7): string {
  return JSON.stringify({
    items,
    page_info: { next_cursor: next, prev_cursor: null, limit: 1 },
    version,
  });
}

const notReady = { ok: false, error: 'Construct is not ready' };
const notRunning = { ok: false, error: 'the agent is not running' };

interface Seen {
  readonly method: string | undefined;
  readonly url: string;
  readonly authorization: string | undefined;
}

type Handler = (request: IncomingMessage, response: ServerResponse, seen: Seen[]) => void;

/** A runtime directory, a fake host on the loopback address, and the file that announces it. */
async function withHost(
  handler: Handler,
  check: (
    runtimeDir: string,
    port: number,
    seen: readonly Seen[],
    handlers: (limits?: MemoryLimits) => ReturnType<typeof createMemoryHandlers>,
  ) => Promise<void>,
): Promise<void> {
  const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
  mkdirSync(path.join(runtimeDir, 'construct'));
  const seen: Seen[] = [];
  const server = createServer((request, response) => {
    seen.push({
      method: request.method,
      url: request.url ?? '',
      authorization: request.headers.authorization,
    });
    handler(request, response, seen);
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  writeFileSync(
    path.join(runtimeDir, 'construct', 'connection.json'),
    JSON.stringify({ url: `http://127.0.0.1:${port}`, port, token }),
  );
  try {
    await check(runtimeDir, port, seen, (limits = memoryLimits) =>
      createMemoryHandlers({ env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' }, limits),
    );
  } finally {
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
    rmSync(runtimeDir, { recursive: true, force: true });
  }
}

const json =
  (body: string, status = 200): Handler =>
  (_request, response) => {
    response.writeHead(status, { 'Content-Type': 'application/json' });
    response.end(body);
  };

describe('the memory handlers', () => {
  it('read the profile from its route with the token and give its nodes by kind', async () => {
    await withHost(
      json(
        JSON.stringify({
          subject_id: person,
          categories: [
            { entity_kind: 'project', facts: [node('construct:t:p1')] },
            {
              entity_kind: 'commitment',
              facts: [
                node(
                  'construct:t:c1',
                  'commitment',
                  { text: 'Send it', kind: 'promise' },
                  'construct:t:p1',
                ),
              ],
            },
          ],
        }),
      ),
      async (_dir, _port, seen, handlers) => {
        const result = await handlers().profile();
        expect(result.ok && result.categories.map((c) => c.entity_kind)).toEqual([
          'project',
          'commitment',
        ]);
        expect(result.ok && result.categories[1]?.facts[0]?.owner).toBe('construct:t:p1');
        expect(seen).toEqual([
          {
            method: 'GET',
            url: `/construct/v1/subjects/${person}/profile`,
            authorization: `Bearer ${token}`,
          },
        ]);
        expect(JSON.stringify(result)).not.toContain(token);
      },
    );
  });

  it('give no categories for a person without nodes', async () => {
    await withHost(
      json(JSON.stringify({ subject_id: person, categories: [] })),
      async (_dir, _port, _seen, handlers) => {
        expect(await handlers().profile()).toEqual({ ok: true, categories: [] });
      },
    );
  });

  it('read one node with what it owns, its neighbours by link kind and where it was learned', async () => {
    const priya = {
      entity_kind: 'person',
      ...node('construct:t:priya', 'person', { name: 'Priya Shah' }),
    };
    await withHost(
      json(
        JSON.stringify({
          node: { entity_kind: 'project', ...node('construct:t:p1') },
          owned: [
            {
              entity_kind: 'commitment',
              ...node('construct:t:c1', 'commitment', { text: 'Send it' }, 'construct:t:p1'),
            },
          ],
          neighbours: [
            {
              link: 'works_on',
              neighbours: [{ direction: 'in', fields: { role: 'Designer' }, node: priya }],
            },
          ],
          learned_from: [{ tool: 'Claude Code', count: 3 }],
        }),
      ),
      async (_dir, _port, seen, handlers) => {
        const result = await handlers().node('construct:t:p1');
        expect(result.ok && result.node.node.entity_kind).toBe('project');
        expect(result.ok && result.node.owned[0]?.owner).toBe('construct:t:p1');
        expect(result.ok && result.node.neighbours[0]?.neighbours[0]?.node.value).toEqual({
          name: 'Priya Shah',
        });
        expect(result.ok && result.node.learned_from).toEqual([{ tool: 'Claude Code', count: 3 }]);
        expect(seen.map((s) => s.url)).toEqual([
          `/construct/v1/subjects/${person}/profile/nodes/construct%3At%3Ap1`,
        ]);
      },
    );
  });

  it('say a node is missing for a 404, and read no body of it', async () => {
    await withHost(
      (_request, response) => response.writeHead(404).end('not json'),
      async (_dir, _port, _seen, handlers) => {
        expect(await handlers().node('gone')).toEqual({ ok: false, missing: true });
      },
    );
  });

  it('refuse a node id that is not an id, without calling the host', async () => {
    await withHost(json('{}'), async (_dir, _port, seen, handlers) => {
      for (const bad of ['', '.', '..', '../profile', 'a/b', 7, null]) {
        expect(await handlers().node(bad)).toEqual(notReady);
      }
      expect(seen).toEqual([]);
    });
  });

  it('read one fact for the version', async () => {
    await withHost(json(page([node('a')], 'more', 12)), async (_dir, _port, seen, handlers) => {
      expect(await handlers().version()).toEqual({ ok: true, version: 12 });
      expect(seen.map((s) => s.url)).toEqual([`/construct/v1/subjects/${person}/facts?limit=1`]);
    });
  });

  it('read the version of a page whose facts are of kinds the page does not know', async () => {
    await withHost(
      json(page([{ ...node('a'), entity_kind: 'pets' }], null, 3)),
      async (_dir, _port, _seen, handlers) => {
        expect(await handlers().version()).toEqual({ ok: true, version: 3 });
      },
    );
  });

  it('give a null version for a person without a profile', async () => {
    await withHost(json(page([], null, null)), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().version()).toEqual({ ok: true, version: null });
    });
  });

  it('give up on a host that does not answer within the deadline', async () => {
    await withHost(
      () => undefined,
      async (_dir, _port, _seen, handlers) => {
        const started = Date.now();
        const result = await handlers({ ...memoryLimits, deadlineMs: 150 }).profile();
        expect(result).toEqual(notReady);
        expect(Date.now() - started).toBeLessThan(2000);
      },
    );
  });

  it('keep a node whose value is nested deeper than the page draws, as text, with the rest', async () => {
    let deep: unknown = 'bottom';
    for (let level = 0; level < 12; level += 1) {
      deep = { next: deep };
    }
    await withHost(
      json(profile('project', [node('a', 'project', deep as object), node('b')])),
      async (_dir, _port, _seen, handlers) => {
        const result = await handlers().profile();
        const facts = result.ok ? (result.categories[0]?.facts ?? []) : [];
        expect(facts.map((f) => f.fact_id)).toEqual(['a', 'b']);
        // Eight levels of objects are kept; what is below is its JSON text.
        let value: unknown = facts[0]?.value;
        for (let level = 0; level < 7; level += 1) {
          value = (value as { next: unknown }).next;
        }
        expect(typeof (value as { next: unknown }).next).toBe('string');
        expect(JSON.stringify(value)).toContain('bottom');
      },
    );
  });

  it('refuse an answer that is larger than the body limit', async () => {
    await withHost(
      json(profile('project', [node('a', 'project', { name: 'x'.repeat(5000) })])),
      async (_dir, _port, _seen, handlers) => {
        expect(await handlers({ ...memoryLimits, maxBodyBytes: 1024 }).profile()).toEqual(notReady);
      },
    );
  });

  it.each([
    ['not JSON', 'not json'],
    ['not an object', '[]'],
    ['no categories', JSON.stringify({ subject_id: person })],
    ['a category with no kind', JSON.stringify({ categories: [{ facts: [] }] })],
    [
      'a kind that is no name',
      JSON.stringify({ categories: [{ entity_kind: '../x', facts: [] }] }),
    ],
    [
      'a value that is a number',
      profile('project', [node('a', 'project', 42 as unknown as object)]),
    ],
    ['a time that is not a time', profile('project', [{ ...node('a'), stored_at: 'soon' }])],
    ['an owner that is a number', profile('commitment', [{ ...node('a'), owner: 3 }])],
  ])('call a profile answer with %s a wrong shape', async (_name, body) => {
    await withHost(json(body), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().profile()).toEqual(notReady);
    });
  });

  it.each([
    ['not JSON', 'not json'],
    ['no items', JSON.stringify({ page_info: {}, version: 1 })],
    ['a version that is text', JSON.stringify({ items: [], page_info: {}, version: 'x' })],
  ])('call a version answer with %s a wrong shape', async (_name, body) => {
    await withHost(json(body), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().version()).toEqual(notReady);
    });
  });

  it.each([
    ['no owner list', JSON.stringify({ node: { entity_kind: 'project', ...node('a') } })],
    [
      'a neighbour with no direction',
      JSON.stringify({
        node: { entity_kind: 'project', ...node('a') },
        owned: [],
        neighbours: [{ link: 'works_on', neighbours: [{ fields: {}, node: node('b') }] }],
        learned_from: [],
      }),
    ],
    [
      'a count that is not a number',
      JSON.stringify({
        node: { entity_kind: 'project', ...node('a') },
        owned: [],
        neighbours: [],
        learned_from: [{ tool: 'Codex', count: 'many' }],
      }),
    ],
  ])('call a node answer with %s a wrong shape', async (_name, body) => {
    await withHost(json(body), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().node('a')).toEqual(notReady);
    });
  });

  it.each([401, 404, 500, 503])('say the gear is not ready for the status %i', async (status) => {
    await withHost(json('{}', status), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().profile()).toEqual(notReady);
      expect(await handlers().version()).toEqual(notReady);
    });
  });

  it.each([401, 500, 503])(
    'say the gear is not ready for a node read with the status %i',
    async (status) => {
      await withHost(json('{}', status), async (_dir, _port, _seen, handlers) => {
        expect(await handlers().node('a')).toEqual(notReady);
      });
    },
  );

  it('say the agent is not running when there is no connection file', async () => {
    const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
    try {
      const handlers = createMemoryHandlers({
        env: { XDG_RUNTIME_DIR: runtimeDir },
        platform: 'linux',
      });
      expect(await handlers.profile()).toEqual(notRunning);
      expect(await handlers.node('a')).toEqual(notRunning);
      expect(await handlers.version()).toEqual(notRunning);
    } finally {
      rmSync(runtimeDir, { recursive: true, force: true });
    }
  });

  it('say the agent is not running when the host refuses the connection', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      // A port nothing listens on: a server that was bound and closed.
      const closed = createServer();
      await new Promise<void>((resolve) => closed.listen(0, '127.0.0.1', resolve));
      const { port } = closed.address() as AddressInfo;
      await new Promise((resolve) => closed.close(resolve));
      writeFileSync(
        path.join(runtimeDir, 'construct', 'connection.json'),
        JSON.stringify({ port, token }),
      );
      expect(await handlers().profile()).toEqual(notRunning);
    });
  });

  it('read the connection file again at every call', async () => {
    await withHost(
      json(profile('project', [node('a')])),
      async (runtimeDir, _port, _seen, handlers) => {
        const memory = handlers();
        expect((await memory.profile()).ok).toBe(true);
        const other = createServer((_request, response) => {
          response.writeHead(200, { 'Content-Type': 'application/json' });
          response.end(profile('project', [node('b'), node('c')]));
        });
        await new Promise<void>((resolve) => other.listen(0, '127.0.0.1', resolve));
        const { port } = other.address() as AddressInfo;
        writeFileSync(
          path.join(runtimeDir, 'construct', 'connection.json'),
          JSON.stringify({ port, token }),
        );
        try {
          const result = await memory.profile();
          expect(result.ok && result.categories[0]?.facts.map((f) => f.fact_id)).toEqual([
            'b',
            'c',
          ]);
        } finally {
          await new Promise((resolve) => other.close(resolve));
        }
      },
    );
  });

  it.each([
    ['not JSON', 'nope'],
    ['no port', JSON.stringify({ token })],
    ['a port out of range', JSON.stringify({ port: 70_000, token })],
    ['no token', JSON.stringify({ port: 8080 })],
    ['a token that is not a plain word', JSON.stringify({ port: 8080, token: 'a b\r\nc' })],
  ])('say the gear is not ready for a connection file with %s', async (_name, text) => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      writeFileSync(path.join(runtimeDir, 'construct', 'connection.json'), text);
      expect(await handlers().profile()).toEqual(notReady);
    });
  });

  it('delete one fact with a DELETE to its route and the token', async () => {
    await withHost(
      (_request, response) => response.writeHead(204).end(),
      async (_dir, _port, seen, handlers) => {
        expect(await handlers().remove('fact-1')).toEqual({ ok: true });
        expect(seen).toEqual([
          {
            method: 'DELETE',
            url: `/construct/v1/subjects/${person}/facts/fact-1`,
            authorization: `Bearer ${token}`,
          },
        ]);
      },
    );
  });

  it('count a fact that is not there (404) as deleted', async () => {
    await withHost(
      (_request, response) => response.writeHead(404).end('{}'),
      async (_dir, _port, _seen, handlers) => {
        expect(await handlers().remove('gone')).toEqual({ ok: true });
      },
    );
  });

  it('answer a failed delete with a fixed reason', async () => {
    for (const status of [503, 500, 401, 200]) {
      await withHost(
        (_request, response) => response.writeHead(status).end(`secret ${token}`),
        async (_dir, _port, _seen, handlers) => {
          const result = await handlers().remove('fact-1');
          expect(result).toEqual({ ok: false, error: 'Construct is not ready' });
          expect(JSON.stringify(result)).not.toContain(token);
        },
      );
    }
  });

  it('say the agent is not running when no host is announced', async () => {
    const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
    try {
      const handlers = createMemoryHandlers({
        env: { XDG_RUNTIME_DIR: runtimeDir },
        platform: 'linux',
      });
      expect(await handlers.remove('fact-1')).toEqual({
        ok: false,
        error: 'the agent is not running',
      });
    } finally {
      rmSync(runtimeDir, { recursive: true, force: true });
    }
  });

  it('refuse an id that is not an id, without calling the host', async () => {
    await withHost(
      (_request, response) => response.writeHead(204).end(),
      async (_dir, _port, seen, handlers) => {
        for (const bad of [
          '',
          '.',
          '..',
          '../facts',
          'a/b',
          'a b',
          'x'.repeat(200),
          7,
          null,
          undefined,
        ]) {
          expect(await handlers().remove(bad)).toEqual({
            ok: false,
            error: 'Construct is not ready',
          });
        }
        expect(seen).toEqual([]);
      },
    );
  });

  it('give up on a host that does not answer a delete within the deadline', async () => {
    await withHost(
      () => undefined,
      async (_dir, _port, _seen, handlers) => {
        const result = await handlers({ ...memoryLimits, deleteDeadlineMs: 150 }).remove('fact-1');
        expect(result).toEqual({ ok: false, error: 'Construct is not ready' });
      },
    );
  });
});

describe('the erasure handlers', () => {
  it('read from the settings route whether the gear still erases', async () => {
    let erasing = true;
    await withHost(
      (_request, response) => {
        response.writeHead(200, { 'Content-Type': 'application/json' });
        response.end(
          JSON.stringify({
            subject_id: 's',
            personalization_enabled: false,
            erasure_in_progress: erasing,
          }),
        );
      },
      async (_dir, _port, seen, handlers) => {
        expect(await handlers().erasing()).toEqual({ ok: true, erasing: true });
        erasing = false;
        expect(await handlers().erasing()).toEqual({ ok: true, erasing: false });
        expect(seen.map((s) => `${s.method} ${s.url}`)).toEqual([
          `GET /construct/v1/subjects/${person}/settings`,
          `GET /construct/v1/subjects/${person}/settings`,
        ]);
        expect(seen.every((s) => s.authorization === `Bearer ${token}`)).toBe(true);
      },
    );
  });

  it.each([
    ['an unreadable answer', json('{"erasure_in_progress":"yes"}')],
    ['a refusal', json('{}', 500)],
  ])('answer %s of the settings route with a fixed reason', async (_name, handler) => {
    await withHost(handler, async (_dir, _port, _seen, handlers) => {
      expect(await handlers().erasing()).toEqual({ ok: false, error: 'Construct is not ready' });
    });
  });

  it('say the agent is not running when no host is announced', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      rmSync(path.join(runtimeDir, 'construct', 'connection.json'));
      expect(await handlers().erasing()).toEqual({ ok: false, error: 'the agent is not running' });
    });
  });

  it.each(['started', 'running'])(
    'send memory-erase to the agent, and take an erasure that is %s as asked for',
    async (erasure) => {
      await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
        const agent = await startFakeAgent(
          () => JSON.stringify({ erasure, collection_enabled: false }),
          runtimeDir,
        );
        try {
          expect(await handlers().erase()).toEqual({ ok: true, running: erasure === 'running' });
          expect(agent.lines).toEqual(['memory-erase']);
        } finally {
          await agent.close();
        }
      });
    },
  );

  it('give the reason of an agent that refuses', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      const error =
        'collection is off, but the erasure did not start: the Construct host cannot be reached';
      const agent = await startFakeAgent(() => JSON.stringify({ error }), runtimeDir);
      try {
        expect(await handlers().erase()).toEqual({ ok: false, error });
      } finally {
        await agent.close();
      }
    });
  });

  it('answer a reply that says nothing of an erasure as a failure, not as a start', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      const agent = await startFakeAgent(() => '{"status":"running"}', runtimeDir);
      try {
        expect(await handlers().erase()).toEqual({
          ok: false,
          error: 'the agent reply says nothing of an erasure',
        });
      } finally {
        await agent.close();
      }
    });
  });

  it('say the agent is not running when there is no socket', async () => {
    await withHost(json('{}'), async (_dir, _port, _seen, handlers) => {
      expect(await handlers().erase()).toEqual({ ok: false, error: 'the agent is not running' });
    });
  });
});

describe('the match handler', () => {
  const request = {
    kinds: [
      {
        kind: 'project',
        names: ['construct'],
        candidates: [{ id: 'p1', name: 'Construct Browser onboarding', summary: 'The app' }],
      },
    ],
  };

  it('sends the request to the agent and gives its matches', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      const agent = await startFakeAgent(
        () =>
          JSON.stringify({
            ok: true,
            state: 'done',
            matches: [{ kind: 'project', name: 'construct', id: 'p1' }],
          }),
        runtimeDir,
      );
      try {
        expect(await handlers().match(request)).toEqual({
          ok: true,
          state: 'done',
          matches: [{ kind: 'project', name: 'construct', id: 'p1' }],
        });
        expect(agent.lines).toEqual([`memory-match ${JSON.stringify(request)}`]);
      } finally {
        await agent.close();
      }
    });
  });

  it('refuses a request of another shape without calling the agent', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      const agent = await startFakeAgent(() => '{}', runtimeDir);
      try {
        for (const bad of [
          null,
          { kinds: 'project' },
          { kinds: [{ kind: 'person', names: [], candidates: [] }] },
          { kinds: [{ kind: 'project', names: [''], candidates: [] }] },
          { kinds: [{ kind: 'project', names: ['x'], candidates: [{ id: 'p1' }] }] },
        ]) {
          expect(await handlers().match(bad)).toMatchObject({ ok: false });
        }
        expect(agent.lines).toEqual([]);
      } finally {
        await agent.close();
      }
    });
  });

  it('answers a reply that is not matches as a failure', async () => {
    await withHost(json('{}'), async (runtimeDir, _port, _seen, handlers) => {
      const agent = await startFakeAgent(
        () =>
          JSON.stringify({
            ok: true,
            state: 'done',
            matches: [{ kind: 'team', name: 'x', id: 'y' }],
          }),
        runtimeDir,
      );
      try {
        expect(await handlers().match(request)).toEqual({
          ok: false,
          error: 'the agent reply is not the matches of the names',
        });
      } finally {
        await agent.close();
      }
    });
  });
});
