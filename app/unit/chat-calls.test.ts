import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createChatHandlers } from '../src/chat-calls';
import type { ChatEvent } from '../src/chat-protocol';

const id = '3f2a9c1e-0b7d-4c55-9a10-6d2b8e4f7a01';
const otherId = '8d41e6b2-52c9-4a3f-8e07-1b9c3d5a6f02';
const call = 'call-one';
const secretMessage = 'my-private-question-71c3';
const limits = {
  stream: { idleMs: 400, maxLineChars: 1024, maxTotalChars: 8192 },
  stopGraceMs: 300,
};

/** Waits until `done()` holds, for at most 3 s. */
async function until(done: () => boolean, what: string): Promise<void> {
  const deadline = Date.now() + 3000;
  while (!done()) {
    if (Date.now() > deadline) {
      throw new Error(`timed out waiting for ${what}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

type Behaviour = (line: string, client: net.Socket) => void;

// A fake agent: `behave` decides what it does with each line, and `lines` has what it was sent.
async function withFakeAgent(
  behave: Behaviour,
  check: (
    handlers: ReturnType<typeof createChatHandlers>,
    events: ChatEvent[],
    lines: string[],
    ended: () => Promise<void>,
  ) => Promise<void>,
  stopGraceMs = limits.stopGraceMs,
): Promise<void> {
  const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
  mkdirSync(path.join(runtimeDir, 'construct'));
  const lines: string[] = [];
  const events: ChatEvent[] = [];
  const clients = new Set<net.Socket>();
  const server = net.createServer((client) => {
    clients.add(client);
    client.setEncoding('utf8');
    client.once('data', (data: string) => {
      const line = data.trim();
      lines.push(line);
      behave(line, client);
    });
    client.on('error', () => undefined);
  });
  await new Promise<void>((resolve) => {
    server.listen(path.join(runtimeDir, 'construct', 'agent.sock'), resolve);
  });
  const handlers = createChatHandlers(
    { env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' },
    (event) => events.push(event),
    { stream: limits.stream, stopGraceMs },
  );
  const ended = (): Promise<void> =>
    until(() => events.some((e) => e.event === 'done' || e.event === 'error'), 'the answer to end');
  try {
    await check(handlers, events, lines, ended);
  } finally {
    handlers.close();
    clients.forEach((client) => {
      client.destroy();
    });
    await new Promise((resolve) => server.close(resolve));
    rmSync(runtimeDir, { recursive: true, force: true });
  }
}

/** The message of a `chat-send` line: the fake agent tells the answers apart by it. */
function messageOf(line: string): string {
  return (JSON.parse(line.slice('chat-send '.length)) as { message: string }).message;
}

const answering: Behaviour = (_line, client) => {
  client.write(`{"event":"start","conversation":"${id}"}\n`);
  // An event the window does not know is skipped, not an error.
  client.write('{"event":"delta","text":"Hel"}\n{"event":"tool","line":"Read notes.txt"}\n');
  client.write('{"event":"other"}\n');
  client.write('{"event":"delta","text":"lo"}\n');
  client.end('{"event":"done"}\n');
};

describe('the chat handlers', () => {
  it('forwards each line of an answer as an event, in order, and skips an unknown event', async () => {
    await withFakeAgent(answering, async (handlers, events, lines, ended) => {
      expect(handlers.send({ call, conversation: '', message: secretMessage })).toEqual({
        ok: true,
      });
      await ended();
      // Every event names its call and its conversation; the new chat has one from `start` on.
      expect(events).toEqual([
        { event: 'start', conversation: id, call },
        { event: 'delta', text: 'Hel', call, conversation: id },
        { event: 'tool', line: 'Read notes.txt', call, conversation: id },
        { event: 'delta', text: 'lo', call, conversation: id },
        { event: 'done', stopped: false, call, conversation: id },
      ]);
      // The call is the app's own name for the answer: the agent is never sent it.
      expect(JSON.parse(lines[0]?.slice('chat-send '.length) ?? '')).toEqual({
        conversation: '',
        message: secretMessage,
      });
    });
  });

  it('refuses a bad request, and a call that is already running, at once', async () => {
    await withFakeAgent(
      () => undefined,
      (handlers) => {
        const refused = {
          ok: false,
          error: 'the window sent a chat request in a form the app does not accept',
        };
        expect(handlers.send({ call, conversation: 'all', message: 'x' })).toEqual(refused);
        expect(handlers.send({ call: 'no spaces', conversation: '', message: 'x' })).toEqual(
          refused,
        );
        expect(handlers.send({ conversation: '', message: 'x' })).toEqual(refused);
        expect(handlers.send({ call, conversation: '', message: 'x' })).toEqual({ ok: true });
        // A second answer under the name of a running one would take its events.
        expect(handlers.send({ call, conversation: '', message: 'y' })).toEqual(refused);
        return Promise.resolve();
      },
    );
  });

  it('runs a second answer while one runs, and never mixes their text', async () => {
    const clients = new Map<string, net.Socket>();
    await withFakeAgent(
      (line, client) => {
        const message = messageOf(line);
        clients.set(message, client);
        client.write(`{"event":"start","conversation":"${message === 'first' ? id : otherId}"}\n`);
      },
      async (handlers, events, lines) => {
        expect(handlers.send({ call: 'call-a', conversation: '', message: 'first' })).toEqual({
          ok: true,
        });
        expect(handlers.send({ call: 'call-b', conversation: '', message: 'second' })).toEqual({
          ok: true,
        });
        await until(() => events.length === 2, 'both starts');
        // The pieces of the two answers arrive interleaved.
        clients.get('first')?.write('{"event":"delta","text":"A1 "}\n');
        clients.get('second')?.write('{"event":"delta","text":"B1 "}\n');
        clients.get('first')?.write('{"event":"tool","line":"Read a.txt"}\n');
        clients.get('second')?.write('{"event":"delta","text":"B2"}\n');
        clients.get('first')?.end('{"event":"delta","text":"A2"}\n{"event":"done"}\n');
        await until(() => events.some((e) => e.call === 'call-a' && e.event === 'done'), 'A');
        // The second one is still going when the first has ended.
        expect(events.some((e) => e.call === 'call-b' && e.event === 'done')).toBe(false);
        clients.get('second')?.end('{"event":"done"}\n');
        await until(() => events.some((e) => e.call === 'call-b' && e.event === 'done'), 'B');

        const of = (name: string): ChatEvent[] => events.filter((e) => e.call === name);
        expect(of('call-a')).toEqual([
          { event: 'start', conversation: id, call: 'call-a' },
          { event: 'delta', text: 'A1 ', call: 'call-a', conversation: id },
          { event: 'tool', line: 'Read a.txt', call: 'call-a', conversation: id },
          { event: 'delta', text: 'A2', call: 'call-a', conversation: id },
          { event: 'done', stopped: false, call: 'call-a', conversation: id },
        ]);
        expect(of('call-b')).toEqual([
          { event: 'start', conversation: otherId, call: 'call-b' },
          { event: 'delta', text: 'B1 ', call: 'call-b', conversation: otherId },
          { event: 'delta', text: 'B2', call: 'call-b', conversation: otherId },
          { event: 'done', stopped: false, call: 'call-b', conversation: otherId },
        ]);
        // One connection for each call.
        expect(lines).toHaveLength(2);
      },
    );
  });

  it('turns a socket that closes before the end into the reason cut', async () => {
    await withFakeAgent(
      (_line, client) => {
        client.end('{"event":"delta","text":"Hel"}\n');
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events.at(-1)).toEqual({ event: 'error', reason: 'cut', call, conversation: '' });
      },
    );
  });

  it('turns a silent agent into a timeout', async () => {
    await withFakeAgent(
      () => undefined,
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events).toEqual([{ event: 'error', reason: 'timeout', call, conversation: '' }]);
      },
    );
  });

  it('ends an answer with a line that is too long', async () => {
    await withFakeAgent(
      (_line, client) => {
        client.write(`{"event":"delta","text":"${'a'.repeat(2000)}"}\n`);
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events).toEqual([{ event: 'error', reason: 'cut', call, conversation: '' }]);
      },
    );
  });

  it('does not take a last line without its newline for a line', async () => {
    await withFakeAgent(
      (_line, client) => {
        client.end('{"event":"delta","text":"Hel"}\n{"event":"done"}');
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events).toEqual([
          { event: 'delta', text: 'Hel', call, conversation: '' },
          { event: 'error', reason: 'cut', call, conversation: '' },
        ]);
      },
    );
  });

  it('ends an answer whose unfinished line is already past the line cap', async () => {
    await withFakeAgent(
      (_line, client) => {
        client.write(`{"event":"delta","text":"${'a'.repeat(2000)}`);
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events).toEqual([{ event: 'error', reason: 'cut', call, conversation: '' }]);
      },
    );
  });

  it('ends an answer that grows past the total cap', async () => {
    await withFakeAgent(
      (_line, client) => {
        for (let i = 0; i < 20; i += 1) {
          client.write(`{"event":"delta","text":"${'a'.repeat(900)}"}\n`);
        }
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events.at(-1)).toEqual({ event: 'error', reason: 'cut', call, conversation: '' });
      },
    );
  });

  it('reports a line it cannot read as an unreadable answer, without the line', async () => {
    await withFakeAgent(
      (_line, client) => {
        client.write(`not json ${secretMessage}\n`);
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await ended();
        expect(events).toEqual([
          { event: 'error', reason: 'unreadable answer', call, conversation: '' },
        ]);
        expect(JSON.stringify(events)).not.toContain(secretMessage);
      },
    );
  });

  it('Stop sends chat-stop and ends with the agent’s own done', async () => {
    const clientByRole: { send?: net.Socket } = {};
    await withFakeAgent(
      (line, client) => {
        if (line.startsWith('chat-send')) {
          client.write(`{"event":"start","conversation":"${id}"}\n`);
          client.write('{"event":"delta","text":"Hel"}\n');
          clientByRole.send = client;
        } else if (line.startsWith('chat-stop')) {
          client.end('{"stopped":true}\n');
          clientByRole.send?.end('{"event":"done","stopped":true}\n');
        }
      },
      async (handlers, events, lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await until(() => events.some((e) => e.event === 'delta'), 'the first piece');
        await handlers.stop(call);
        await ended();
        expect(lines).toContain(`chat-stop ${id}`);
        expect(events.at(-1)).toEqual({ event: 'done', stopped: true, call, conversation: id });
      },
      // A grace period far longer than the test waits: the answer can only end through the agent's
      // own `done`, and `ended()` times out when the app ignores it.
      60_000,
    );
  });

  it('Stop ends the answer itself, and closes the socket, when the agent does not', async () => {
    let sendClosed = false;
    await withFakeAgent(
      (line, client) => {
        if (line.startsWith('chat-send')) {
          client.write(`{"event":"start","conversation":"${id}"}\n`);
          client.on('close', () => {
            sendClosed = true;
          });
        } else {
          client.end('{"stopped":false}\n');
        }
      },
      async (handlers, events, _lines, ended) => {
        handlers.send({ call, conversation: '', message: 'x' });
        await until(() => events.length > 0, 'the start');
        await handlers.stop(call);
        await ended();
        expect(events.at(-1)).toEqual({ event: 'done', stopped: true, call, conversation: id });
        // The app let go of the connection, which the agent takes as a stop too.
        await until(() => sendClosed, 'the socket to close');
        // The next answer can start.
        expect(handlers.send({ call: 'call-two', conversation: '', message: 'y' })).toEqual({
          ok: true,
        });
      },
    );
  });

  it('Stop ends the answers of one conversation and leaves the others going', async () => {
    const clients = new Map<string, net.Socket>();
    await withFakeAgent(
      (line, client) => {
        if (line.startsWith('chat-send')) {
          const conversation = messageOf(line) === 'first' ? id : otherId;
          clients.set(conversation, client);
          client.write(`{"event":"start","conversation":"${conversation}"}\n`);
        } else if (line.startsWith('chat-stop')) {
          client.end('{"stopped":true}\n');
          clients.get(line.slice('chat-stop '.length))?.end('{"event":"done","stopped":true}\n');
        }
      },
      async (handlers, events, lines) => {
        handlers.send({ call: 'call-a', conversation: '', message: 'first' });
        handlers.send({ call: 'call-b', conversation: '', message: 'second' });
        await until(() => events.length === 2, 'both starts');
        await handlers.stop('call-a');
        await until(() => events.some((e) => e.event === 'done'), 'A to stop');
        expect(lines.filter((line) => line.startsWith('chat-stop'))).toEqual([`chat-stop ${id}`]);
        expect(events.filter((e) => e.event === 'done')).toEqual([
          { event: 'done', stopped: true, call: 'call-a', conversation: id },
        ]);
        // The other answer still takes its pieces and ends whole.
        clients.get(otherId)?.end('{"event":"delta","text":"B"}\n{"event":"done"}\n');
        await until(() => events.filter((e) => e.event === 'done').length === 2, 'B to end');
        expect(events.at(-1)).toEqual({
          event: 'done',
          stopped: false,
          call: 'call-b',
          conversation: otherId,
        });
      },
      60_000,
    );
  });

  it('Stop ends together the answers that run in one conversation, with one chat-stop', async () => {
    const clients: net.Socket[] = [];
    await withFakeAgent(
      (line, client) => {
        if (line.startsWith('chat-send')) {
          clients.push(client);
          client.write(`{"event":"start","conversation":"${id}"}\n`);
        } else if (line.startsWith('chat-stop')) {
          client.end('{"stopped":true}\n');
          clients.forEach((answer) => answer.end('{"event":"done","stopped":true}\n'));
        }
      },
      async (handlers, events, lines) => {
        handlers.send({ call: 'call-a', conversation: id, message: 'first' });
        handlers.send({ call: 'call-b', conversation: id, message: 'second' });
        await until(() => events.length === 2, 'both starts');
        await handlers.stop('call-b');
        await until(() => events.filter((e) => e.event === 'done').length === 2, 'both to stop');
        expect(lines.filter((line) => line.startsWith('chat-stop'))).toEqual([`chat-stop ${id}`]);
        expect(
          events
            .filter((e) => e.event === 'done')
            .map((e) => e.call)
            .sort(),
        ).toEqual(['call-a', 'call-b']);
      },
      60_000,
    );
  });

  it('Stop all stops every answer, and lets go of a new chat the agent has not named', async () => {
    const clients = new Map<string, net.Socket>();
    await withFakeAgent(
      (line, client) => {
        if (line.startsWith('chat-send')) {
          const message = messageOf(line);
          if (message === 'silent') {
            return;
          }
          const conversation = message === 'first' ? id : otherId;
          clients.set(conversation, client);
          client.write(`{"event":"start","conversation":"${conversation}"}\n`);
        } else if (line.startsWith('chat-stop')) {
          client.end('{"stopped":true}\n');
          clients.get(line.slice('chat-stop '.length))?.end('{"event":"done","stopped":true}\n');
        }
      },
      async (handlers, events, lines) => {
        handlers.send({ call: 'call-a', conversation: '', message: 'first' });
        handlers.send({ call: 'call-b', conversation: '', message: 'second' });
        handlers.send({ call: 'call-c', conversation: '', message: 'silent' });
        await until(() => events.length === 2, 'both starts');
        await handlers.stopAll();
        await until(() => events.filter((e) => e.event === 'done').length === 3, 'all to stop');
        expect(lines.filter((line) => line.startsWith('chat-stop')).sort()).toEqual(
          [`chat-stop ${id}`, `chat-stop ${otherId}`].sort(),
        );
        expect(events.filter((e) => e.event === 'done')).toEqual(
          expect.arrayContaining([
            { event: 'done', stopped: true, call: 'call-a', conversation: id },
            { event: 'done', stopped: true, call: 'call-b', conversation: otherId },
            { event: 'done', stopped: true, call: 'call-c', conversation: '' },
          ]),
        );
      },
      60_000,
    );
  });

  it('closing lets go of the connection of every answer and tells nothing more', async () => {
    let open = 0;
    await withFakeAgent(
      (_line, client) => {
        open += 1;
        client.on('close', () => {
          open -= 1;
        });
        client.write(`{"event":"start","conversation":"${id}"}\n`);
      },
      async (handlers, events) => {
        handlers.send({ call: 'call-a', conversation: '', message: 'first' });
        handlers.send({ call: 'call-b', conversation: '', message: 'second' });
        await until(() => events.length === 2 && open === 2, 'both answers');
        handlers.close();
        await until(() => open === 0, 'both connections to close');
        expect(events).toHaveLength(2);
      },
    );
  });

  it('lists conversations, reads one without its tool records, and deletes', async () => {
    await withFakeAgent(
      (line, client) => {
        if (line === 'chat-list') {
          client.end(`{"conversations":[{"conversation":"${id}","title":"hi","time":"t"}]}\n`);
        } else if (line.startsWith('chat-get')) {
          client.end(
            '{"kind":"turn","role":"user","time":"1","text":"hi"}\n' +
              '{"kind":"toolcall","time":"2","call_id":"c","name":"n","arguments":"{}"}\n' +
              '{"kind":"turn","role":"assistant","time":"3","text":"yo"}\n',
          );
        } else {
          client.end('{"deleted":1}\n');
        }
      },
      async (handlers, _events, lines) => {
        expect(await handlers.list()).toEqual({
          ok: true,
          conversations: [{ id, title: 'hi', time: 't' }],
        });
        expect(await handlers.get(id)).toEqual({
          ok: true,
          messages: [
            { role: 'user', text: 'hi' },
            { role: 'assistant', text: 'yo' },
          ],
        });
        expect(await handlers.remove(id)).toEqual({ ok: true });
        expect(await handlers.remove('all')).toEqual({ ok: true });
        expect(lines).toEqual([
          'chat-list',
          `chat-get ${id}`,
          `chat-delete ${id}`,
          'chat-delete all',
        ]);
      },
    );
  });

  it('never puts a window-made string into a command line', async () => {
    await withFakeAgent(
      () => undefined,
      async (handlers, _events, lines) => {
        const refused = {
          ok: false,
          error: 'the window sent a chat request in a form the app does not accept',
        };
        expect(await handlers.get(`${id}\nchat-delete all`)).toEqual(refused);
        expect(await handlers.remove('all\nstatus')).toEqual(refused);
        expect(lines).toEqual([]);
      },
    );
  });

  it('keeps what the agent answered out of the error text, for each call', async () => {
    const reply = `not json ${secretMessage}`;
    await withFakeAgent(
      (_line, client) => {
        client.end(`${reply}\n`);
      },
      async (handlers) => {
        const results = [await handlers.list(), await handlers.get(id), await handlers.remove(id)];
        for (const result of results) {
          expect(result).toEqual({
            ok: false,
            error: 'the agent gave an answer the app cannot read',
          });
          expect(JSON.stringify(result)).not.toContain(secretMessage);
        }
      },
    );
  });
});

describe('the chat handlers with no agent', () => {
  it('say the agent is not running, and a send reports it as an event', async () => {
    const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
    mkdirSync(path.join(runtimeDir, 'construct'));
    const events: ChatEvent[] = [];
    const handlers = createChatHandlers(
      { env: { XDG_RUNTIME_DIR: runtimeDir }, platform: 'linux' },
      (event) => events.push(event),
      limits,
    );
    try {
      const absent = { ok: false, error: 'the agent is not running' };
      expect(await handlers.list()).toEqual(absent);
      expect(await handlers.get(id)).toEqual(absent);
      expect(await handlers.remove(id)).toEqual(absent);
      expect(handlers.send({ call, conversation: '', message: 'x' })).toEqual({ ok: true });
      await until(() => events.length > 0, 'the event');
      expect(events).toEqual([
        { event: 'error', reason: 'agent not running', call, conversation: '' },
      ]);
      // Nothing is held back: the name of the call that ended is free again.
      expect(handlers.send({ call, conversation: '', message: 'y' })).toEqual({ ok: true });
    } finally {
      handlers.close();
      rmSync(runtimeDir, { recursive: true, force: true });
    }
  });

  it('refuse a runtime directory that is not set', async () => {
    const handlers = createChatHandlers({ env: {}, platform: 'linux' }, () => undefined, limits);
    const unset = { ok: false, error: 'XDG_RUNTIME_DIR is not set' };
    expect(await handlers.list()).toEqual(unset);
    expect(await handlers.get(id)).toEqual(unset);
    expect(await handlers.remove(id)).toEqual(unset);
    expect(handlers.send({ call, conversation: '', message: 'x' })).toEqual(unset);
  });
});
