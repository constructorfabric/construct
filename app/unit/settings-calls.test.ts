import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import type { LoadedSettings, TestProgress } from '../src/agent-settings';
import type { MemoryCheckProgress } from '../src/memory-check-protocol';
import { createSettingsHandlers } from '../src/settings-calls';
import { startFakeAgent } from './fake-agent';

const secret = 'sk-secret-4f9a';

// A fake agent that records the lines it gets and answers each with `answer(line)`, once the
// answer is there: a promise holds the reply back.
async function withFakeAgent(
  answer: (line: string) => string | null | Promise<string | null>,
  check: (
    handlers: ReturnType<typeof createSettingsHandlers>,
    lines: readonly string[],
    heard: readonly TestProgress[],
    collections: readonly LoadedSettings[],
  ) => Promise<void>,
): Promise<void> {
  const agent = await startFakeAgent(answer);
  const heard: TestProgress[] = [];
  const collections: LoadedSettings[] = [];
  try {
    await check(
      createSettingsHandlers(
        { env: { XDG_RUNTIME_DIR: agent.runtimeDir }, platform: 'linux' },
        (event) => {
          heard.push(event);
        },
        (settings) => {
          collections.push(settings);
        },
      ),
      agent.lines,
      heard,
      collections,
    );
  } finally {
    await agent.close();
  }
}

const collection =
  '"collection":{"enabled":true,"claude_code":true,"codex":false,"chatgpt":true,"claude_app":true,"screen":true},' +
  '"supports":{"screen":true},"notice":null,"answered":true,' +
  '"sources":["claude_code","codex","chatgpt","claude_app","screen"]';
const saved = `{"model":{"base_url":"https://x/v1","model":"m","api_key_set":true},${collection}}`;
const collectionOut = {
  collection: {
    enabled: true,
    claudeCode: true,
    codex: false,
    chatgpt: true,
    claudeApp: true,
    screen: true,
  },
  supportsScreen: true,
  reads: { apps: [], hosts: [] },
  notice: null,
  resumeRefused: null,
  answered: true,
  sources: ['claude_code', 'codex', 'chatgpt', 'claude_app', 'screen'],
};

// The reply of an agent that has seen `count` applications and `count` websites, as the agent
// writes them: one entry each, in the agent's names.
function settingsSeen(count: number): string {
  const apps = Array.from(
    { length: count },
    (_, n) =>
      `{"bundle_id":"com.example.application${n}","name":"Application ${n}","on":true,"chats":[]}`,
  );
  const hosts = Array.from(
    { length: count },
    (_, n) => `{"host":"site${n}.example.com","on":true,"chats":[]}`,
  );
  return `{"reads":{"apps":[${apps.join(',')}],"hosts":[${hosts.join(',')}]},${saved.slice(1)}`;
}

describe('the settings handlers', () => {
  it.each([53, 1000])(
    'get opens with the %i websites and applications the agent has seen',
    async (count) => {
      const reply = settingsSeen(count);
      expect(reply.length).toBeGreaterThan(count === 53 ? 4096 : 100_000);
      await withFakeAgent(
        () => reply,
        async (handlers) => {
          const result = await handlers.get();
          expect(result.ok).toBe(true);
          if (result.ok) {
            expect(result.reads.apps).toHaveLength(count);
            expect(result.reads.hosts).toHaveLength(count);
          }
        },
      );
    },
  );

  it('get asks settings-get and gives the settings, without any key', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect(await handlers.get()).toEqual({
          ok: true,
          harness: 'model',
          flowModels: [],
          spendCapUsdPerHour: 0,
          model: { baseUrl: 'https://x/v1', model: 'm', apiKeySet: true, keyHeader: '' },
          ...collectionOut,
        });
        expect(lines).toEqual(['settings-get']);
      },
    );
  });

  it('saveHarness sends the chosen harness, and refuses a name it does not know', async () => {
    await withFakeAgent(
      () => saved.replace('{"model"', '{"chat":{"harness":"claude-code"},"model"'),
      async (handlers, lines) => {
        const result = await handlers.saveHarness('claude-code');
        expect(result.ok && result.harness).toBe('claude-code');
        expect(lines).toEqual(['settings-set {"chat":{"harness":"claude-code"}}']);
        expect((await handlers.saveHarness('codex')).ok).toBe(false);
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('saveFlowModel sends the model of one flow, and refuses a model or a flow it cannot send', async () => {
    await withFakeAgent(
      () =>
        saved.replace(
          '{"model"',
          '{"chat":{"harness":"claude-code","models":[{"flow":"labeller","model":"haiku","default":"opus"}]},"model"',
        ),
      async (handlers, lines) => {
        const result = await handlers.saveFlowModel({ flow: 'labeller', model: 'haiku' });
        expect(result.ok && result.flowModels).toEqual([
          { flow: 'labeller', model: 'haiku', defaultModel: 'opus' },
        ]);
        expect(lines).toEqual(['settings-set {"chat":{"models":{"labeller":"haiku"}}}']);
        expect((await handlers.saveFlowModel({ flow: 'labeller', model: 'gpt' })).ok).toBe(false);
        expect((await handlers.saveFlowModel({ flow: 'a b', model: 'opus' })).ok).toBe(false);
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('saveSpendCap sends the cap in dollars, and refuses one that is no dollars of 0 or more', async () => {
    await withFakeAgent(
      () => saved.replace('{"model"', '{"chat":{"spend_cap_usd_per_hour":2.5},"model"'),
      async (handlers, lines) => {
        const result = await handlers.saveSpendCap(2.5);
        expect(result.ok && result.spendCapUsdPerHour).toBe(2.5);
        expect(lines).toEqual(['settings-set {"chat":{"spend_cap_usd_per_hour":2.5}}']);
        for (const odd of [-1, Number.NaN, '5', null]) {
          expect((await handlers.saveSpendCap(odd)).ok, String(odd)).toBe(false);
        }
        expect(lines).toHaveLength(1);
      },
    );
  });

  it('checkClaudeCode asks settings-test and reads the one line, as a value', async () => {
    await withFakeAgent(
      () => '{"harness":"claude-code","result":"not signed in","text":"t","version":"2.1.0"}',
      async (handlers, lines) => {
        expect(await handlers.checkClaudeCode()).toEqual({
          ok: true,
          claudeCode: {
            result: 'not signed in',
            text: 't',
            version: '2.1.0',
          },
        });
        expect(lines).toEqual(['settings-test']);
      },
    );
    await withFakeAgent(
      () => '{"result":"works","text":"pong","installed":true,"signed_in":true}',
      async (handlers) => {
        expect((await handlers.checkClaudeCode()).ok).toBe(false);
      },
    );
  });

  it('save sends the typed key to the agent, and the result holds none', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        const result = await handlers.save({ baseUrl: 'https://x/v1', model: 'm', apiKey: secret });
        expect(JSON.stringify(result)).not.toContain(secret);
        expect(lines[0]).toContain(secret);
      },
    );
  });

  it('refuses to send the saved key to another address, for save and for test', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        const elsewhere = { baseUrl: 'https://attacker.example/v1', model: 'm' };
        expect(await handlers.save(elsewhere)).toEqual({
          ok: false,
          error: expect.stringContaining('type the key again') as string,
        });
        expect((await handlers.test(elsewhere)).result).toBe('failed');
        // Only the read of the saved settings went to the agent.
        expect(lines).toEqual(['settings-get', 'settings-get']);
      },
    );
  });

  it('lets another address through when a key is typed, and the saved address without one', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        await handlers.save({ baseUrl: 'https://other/v1', model: 'm', apiKey: secret });
        await handlers.save({ baseUrl: 'https://x/v1', model: 'm' });
        expect(lines.map((line) => line.split(' ')[0])).toEqual([
          'settings-set',
          'settings-get',
          'settings-set',
        ]);
      },
    );
  });

  it('lets another address through when no key is saved', async () => {
    await withFakeAgent(
      (line) =>
        line === 'settings-get'
          ? `{"model":{"base_url":"https://x/v1","model":"m","api_key_set":false},${collection}}`
          : saved,
      async (handlers, lines) => {
        await handlers.save({ baseUrl: 'https://other/v1', model: 'm' });
        expect(lines.at(-1)).toContain('settings-set');
      },
    );
  });

  it('save with no key sends none', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        await handlers.save({ baseUrl: 'https://x/v1', model: 'm' });
        expect(lines.at(-1)).toContain('settings-set');
        expect(lines.at(-1)).not.toContain('api_key');
      },
    );
  });

  it('save answers an agent refusal as a value', async () => {
    await withFakeAgent(
      () => '{"error":"base_url must be an https address"}',
      async (handlers) => {
        expect(
          await handlers.save({ baseUrl: 'http://example.com', model: 'm', apiKey: secret }),
        ).toEqual({
          ok: false,
          error: 'base_url must be an https address',
        });
      },
    );
  });

  it('refuses input of the wrong shape without asking the agent', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect((await handlers.save({ baseUrl: 1 })).ok).toBe(false);
        expect((await handlers.test('x')).result).toBe('failed');
        expect(lines).toEqual([]);
      },
    );
  });

  it('removeKey sends the flag', async () => {
    await withFakeAgent(
      () => `{"model":{"base_url":"u","model":"m","api_key_set":false},${collection}}`,
      async (handlers, lines) => {
        expect(await handlers.removeKey()).toEqual({
          ok: true,
          harness: 'model',
          flowModels: [],
          spendCapUsdPerHour: 0,
          model: { baseUrl: 'u', model: 'm', apiKeySet: false, keyHeader: '' },
          ...collectionOut,
        });
        expect(lines).toEqual(['settings-set {"model":{"remove_key":true}}']);
      },
    );
  });

  it('saveCollection sends the switches under the agent names and gives the answer', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect(await handlers.saveCollection({ claudeCode: false, enabled: true })).toEqual({
          ok: true,
          harness: 'model',
          flowModels: [],
          spendCapUsdPerHour: 0,
          model: { baseUrl: 'https://x/v1', model: 'm', apiKeySet: true, keyHeader: '' },
          ...collectionOut,
        });
        expect(lines).toEqual(['settings-set {"collection":{"enabled":true,"claude_code":false}}']);
      },
    );
  });

  it('saveReads sends the entries under the agent names and gives the answer', async () => {
    const reads =
      '"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":true,"chats":["Ann"]}],' +
      '"hosts":[{"host":"example.com","on":false,"chats":[]}]}';
    await withFakeAgent(
      () => saved.replace(/\}$/, `,${reads}}`),
      async (handlers, lines) => {
        const result = await handlers.saveReads({
          apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: true, chats: ['Ann'] }],
        });
        expect(result).toMatchObject({
          ok: true,
          reads: {
            apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: true, chats: ['Ann'] }],
            hosts: [{ host: 'example.com', on: false, chats: [] }],
          },
        });
        expect(lines).toEqual([
          'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":true,"chats":["Ann"]}]}}',
        ]);
      },
    );
  });

  it.each([
    ['null', null],
    ['no entry', {}],
    ['an entry with no id', { hosts: [{ on: true }] }],
    ['a switch that is not a boolean', { apps: [{ bundleId: 'a.b', on: 1 }] }],
  ])('saveReads refuses %s without asking the agent', async (_name, value) => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect((await handlers.saveReads(value)).ok).toBe(false);
        expect(lines).toEqual([]);
      },
    );
  });

  it('answerCollection sends the answer with the chosen sources in one call', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        const result = await handlers.answerCollection({
          allow: true,
          chosen: { claude_code: true, codex: false },
        });
        expect(result.ok).toBe(true);
        expect(lines).toEqual([
          'settings-set {"answered":true,"collection":{"enabled":true,"claude_code":true,"codex":false}}',
        ]);
      },
    );
  });

  it('answerCollection refuses an answer it cannot read without asking the agent', async () => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect((await handlers.answerCollection({ allow: true, chosen: { x: 1 } })).ok).toBe(false);
        expect(lines).toEqual([]);
      },
    );
  });

  it.each([
    ['null', null],
    ['text', 'x'],
    ['no switch', {}],
    ['a switch that is not a boolean', { codex: 'yes' }],
    ['a valid switch beside an invalid one', { enabled: true, codex: 'yes' }],
    ['only a name the app does not know', { claude_code: false }],
  ])('saveCollection refuses %s without asking the agent', async (_name, value) => {
    await withFakeAgent(
      () => saved,
      async (handlers, lines) => {
        expect((await handlers.saveCollection(value)).ok).toBe(false);
        expect(lines).toEqual([]);
      },
    );
  });

  it('test gives the agent result and never repeats the key on a bad reply', async () => {
    await withFakeAgent(
      () => '{"result":"works","text":"pong"}',
      async (handlers) => {
        expect(await handlers.test({ baseUrl: 'u', model: 'm', apiKey: secret })).toEqual({
          result: 'works',
          text: 'pong',
          checks: [],
        });
      },
    );
    await withFakeAgent(
      (line) => `not json ${line}`,
      async (handlers) => {
        const result = await handlers.test({ baseUrl: 'u', model: 'm', apiKey: secret });
        expect(result.result).toBe('failed');
        expect(JSON.stringify(result)).not.toContain(secret);
      },
    );
  });

  it('test asks for the check lines and tells each one as it comes, then gives the last', async () => {
    const answer = [
      '{"checks":["answers","uses tools"]}',
      '{"check":{"name":"answers","result":"works"}}',
      '{"check":{"name":"uses tools","result":"no tool call"}}',
      '{"result":"no tool call","checks":[{"name":"answers","result":"works"},' +
        '{"name":"uses tools","result":"no tool call"}]}',
    ].join('\n');
    await withFakeAgent(
      () => answer,
      async (handlers, lines, heard) => {
        const result = await handlers.test({ baseUrl: 'u', model: 'm', apiKey: 'k' });
        expect(lines).toEqual([
          'settings-test {"base_url":"u","model":"m","api_key":"k","progress":true}',
        ]);
        expect(heard).toEqual([
          { event: 'checks', names: ['answers', 'uses tools'] },
          { event: 'check', check: { name: 'answers', result: 'works' } },
          { event: 'check', check: { name: 'uses tools', result: 'no tool call' } },
        ]);
        expect(result).toEqual({
          result: 'no tool call',
          checks: [
            { name: 'answers', result: 'works' },
            { name: 'uses tools', result: 'no tool call' },
          ],
        });
      },
    );
  });

  it('memoryCheck asks memory-check, tells each line as it comes, then gives the result', async () => {
    const answer = [
      '{"checks":["person","project"]}',
      '{"case":{"name":"one","done":1,"of":1}}',
      '{"check":{"name":"person","result":"works"}}',
      '{"check":{"name":"project","result":"under the level"}}',
      '{"result":"not good enough","no_verdict":0,"tokens":{"in":10,"out":5}}',
    ].join('\n');
    const heard: MemoryCheckProgress[] = [];
    const agent = await startFakeAgent(() => answer);
    try {
      const handlers = createSettingsHandlers(
        { env: { XDG_RUNTIME_DIR: agent.runtimeDir }, platform: 'linux' },
        undefined,
        undefined,
        (progress) => heard.push(progress),
      );
      expect(await handlers.memoryCheck()).toEqual({
        result: 'finished',
        good: false,
        tokensIn: 10,
        tokensOut: 5,
        noVerdict: 0,
        checks: [
          { name: 'person', good: true },
          { name: 'project', good: false },
        ],
      });
      expect(agent.lines).toEqual(['memory-check']);
      expect(heard).toHaveLength(4);
    } finally {
      await agent.close();
    }
  });

  it('memoryCheck refuses a second run while one goes, and cancel ends the first', async () => {
    const agent = await startFakeAgent(() => null);
    try {
      const handlers = createSettingsHandlers({
        env: { XDG_RUNTIME_DIR: agent.runtimeDir },
        platform: 'linux',
      });
      const first = handlers.memoryCheck();
      expect(await handlers.memoryCheck()).toEqual({
        result: 'failed',
        error: 'a memory check is already running',
        checks: [],
      });
      handlers.cancelMemoryCheck();
      expect(await first).toEqual({ result: 'cancelled', checks: [] });
      // The way is free again.
      const again = handlers.memoryCheck();
      handlers.cancelMemoryCheck();
      expect(await again).toEqual({ result: 'cancelled', checks: [] });
    } finally {
      await agent.close();
    }
  });

  it('memoryCheck fails when the agent ends without a result', async () => {
    await withFakeAgent(
      () => '{"checks":["person"]}',
      async (handlers) => {
        expect(await handlers.memoryCheck()).toEqual({
          result: 'failed',
          error: 'the agent closed the socket without an answer',
          checks: [],
        });
      },
    );
  });

  it('test fails, and says nothing of the lines, when one cannot be read', async () => {
    await withFakeAgent(
      () => `{"checks":["answers"]}\n${secret} not json\n{"result":"works","text":"pong"}`,
      async (handlers) => {
        const result = await handlers.test({ baseUrl: 'u', model: 'm', apiKey: secret });
        expect(result.result).toBe('failed');
        // A JSON error quotes the start of the text it could not read: a leak shows in the prefix.
        expect(JSON.stringify(result)).not.toContain(secret.slice(0, 8));
        expect(JSON.stringify(result)).not.toContain('not json');
      },
    );
  });

  it('test refuses a second Test while one runs', async () => {
    let release = (): void => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    // The agent holds the first Test's answer until `release`.
    await withFakeAgent(
      async () => {
        await held;
        return '{"result":"works","text":"pong"}';
      },
      async (handlers, lines) => {
        const input = { baseUrl: 'u', model: 'm', apiKey: 'k' };
        const first = handlers.test(input);
        await vi.waitFor(() => {
          expect(lines).toHaveLength(1);
        });
        expect(await handlers.test(input)).toEqual({
          result: 'failed',
          error: 'a Test is already running',
          checks: [],
        });
        expect(lines).toHaveLength(1);
        release();
        expect((await first).result).toBe('works');
        expect((await handlers.test(input)).result).toBe('works');
        expect(lines).toHaveLength(2);
      },
    );
  });

  it('test fails when the agent closes before the last line', async () => {
    await withFakeAgent(
      () => '{"checks":["answers"]}',
      async (handlers) => {
        expect(await handlers.test({ baseUrl: 'u', model: 'm', apiKey: 'k' })).toEqual({
          result: 'failed',
          error: 'the agent closed the socket without an answer',
          checks: [],
        });
      },
    );
  });

  it('says the agent is not running when nobody listens', async () => {
    const runtimeDir = mkdtempSync(path.join(tmpdir(), 'cb-unit-'));
    try {
      const handlers = createSettingsHandlers({
        env: { XDG_RUNTIME_DIR: runtimeDir },
        platform: 'linux',
      });
      expect(await handlers.get()).toEqual({ ok: false, error: 'the agent is not running' });
    } finally {
      rmSync(runtimeDir, { recursive: true, force: true });
    }
  });
});

describe('what the menu bar icon hears of the window', () => {
  it('hears the settings of each read, collection switch and answer that worked, and nothing else', async () => {
    let reads = 0;
    await withFakeAgent(
      (line) => {
        if (line === 'settings-get') {
          reads += 1;
          return reads === 2 ? '{"error":"settings file is not readable"}' : saved;
        }
        return saved;
      },
      async (handlers, _lines, _heard, collections) => {
        await handlers.get();
        await handlers.saveCollection({ enabled: false });
        await handlers.answerCollection({ allow: true, chosen: { claude_code: true } });
        expect(collections).toHaveLength(3);
        // A model save that works, a refused input and a failed read say nothing about collection.
        const model = await handlers.save({ baseUrl: 'https://x/v1', model: 'm', apiKey: 'k' });
        expect(model.ok).toBe(true);
        expect((await handlers.saveCollection({ enabled: 'yes' })).ok).toBe(false);
        expect((await handlers.get()).ok).toBe(false);
        expect(collections).toHaveLength(3);
      },
    );
  });
});
