import { describe, expect, it } from 'vitest';
import {
  answerSetLine,
  collectionSetLine,
  harnessSetLine,
  parseCollectionAnswer,
  parseCollectionInput,
  parseHarness,
  parseModelInput,
  parseSettingsReply,
  parseTestLine,
  removeKeyLine,
  withCollectionReply,
  settingsSetLine,
  settingsTestLine,
} from '../src/agent-settings';
import type { CollectionAnswer } from '../src/agent-settings';

describe('the command lines', () => {
  it('sends the key only when one was typed', () => {
    expect(settingsSetLine({ baseUrl: 'https://x/v1', model: 'm' })).toBe(
      'settings-set {"model":{"base_url":"https://x/v1","model":"m"}}',
    );
    expect(settingsSetLine({ baseUrl: 'https://x/v1', model: 'm', apiKey: '' })).not.toContain(
      'api_key',
    );
    expect(settingsSetLine({ baseUrl: 'https://x/v1', model: 'm', apiKey: 'sk-1' })).toBe(
      'settings-set {"model":{"base_url":"https://x/v1","model":"m","api_key":"sk-1"}}',
    );
  });

  it('stays on one line, whatever the key holds', () => {
    const line = settingsSetLine({ baseUrl: 'https://x', model: 'm', apiKey: 'a\nb' });
    expect(line.split('\n')).toHaveLength(1);
  });

  it('sends the header of the key, an empty one too, and leaves it out when not given', () => {
    expect(
      settingsSetLine({ baseUrl: 'https://x', model: 'm', keyHeader: 'x-model-accesskey' }),
    ).toBe(
      'settings-set {"model":{"base_url":"https://x","model":"m","key_header":"x-model-accesskey"}}',
    );
    expect(settingsSetLine({ baseUrl: 'https://x', model: 'm', keyHeader: '' })).toContain(
      '"key_header":""',
    );
    expect(settingsSetLine({ baseUrl: 'https://x', model: 'm' })).not.toContain('key_header');
    expect(settingsTestLine({ baseUrl: '', model: '', keyHeader: 'x-model-accesskey' })).toBe(
      'settings-test {"key_header":"x-model-accesskey","progress":true}',
    );
    expect(parseModelInput({ baseUrl: 'a', model: 'b', keyHeader: 'h' })).toEqual({
      baseUrl: 'a',
      model: 'b',
      keyHeader: 'h',
    });
    expect(parseModelInput({ baseUrl: 'a', model: 'b', keyHeader: 3 })).toBeNull();
  });

  it('removes the key with a flag', () => {
    expect(removeKeyLine).toBe('settings-set {"model":{"remove_key":true}}');
  });

  it('leaves out of a test what was not given, and asks for the lines of the checks', () => {
    expect(settingsTestLine({ baseUrl: '', model: '' })).toBe('settings-test {"progress":true}');
    expect(settingsTestLine({ baseUrl: 'http://127.0.0.1:1', model: 'm', apiKey: 'k' })).toBe(
      'settings-test {"base_url":"http://127.0.0.1:1","model":"m","api_key":"k","progress":true}',
    );
  });
});

describe('parseModelInput', () => {
  it('accepts the form values, with or without a key', () => {
    expect(parseModelInput({ baseUrl: 'a', model: 'b' })).toEqual({ baseUrl: 'a', model: 'b' });
    expect(parseModelInput({ baseUrl: 'a', model: 'b', apiKey: 'c' })).toEqual({
      baseUrl: 'a',
      model: 'b',
      apiKey: 'c',
    });
  });

  it.each([
    ['null', null],
    ['a string', 'x'],
    ['no address', { model: 'b' }],
    ['a model that is not text', { baseUrl: 'a', model: 1 }],
    ['a key that is not text', { baseUrl: 'a', model: 'b', apiKey: 1 }],
  ])('refuses %s', (_name, value) => {
    expect(parseModelInput(value)).toBeNull();
  });

  it('drops fields it does not know', () => {
    expect(parseModelInput({ baseUrl: 'a', model: 'b', extra: 1 })).toEqual({
      baseUrl: 'a',
      model: 'b',
    });
  });
});

/** The switches of a `collection` reply that are on in most cases; a case adds `screen` or changes one. */
const allOn = '"enabled":true,"claude_code":true,"codex":true,"chatgpt":true,"claude_app":true';

/** The first-start fields of a reply from a person who has answered, on a computer without screen. */
const question = '"answered":true,"sources":["claude_code","codex","chatgpt","claude_app"]';

describe('parseSettingsReply', () => {
  it('reads the model section', () => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
      '"collection":{"enabled":false,"claude_code":true,"codex":false,"chatgpt":false,"claude_app":true,"screen":false},' +
      `"supports":{"screen":false},"notice":"unreadable",${question}}`;
    expect(parseSettingsReply(line)).toEqual({
      ok: true,
      harness: 'model',
      model: { baseUrl: 'u', model: 'm', apiKeySet: true, keyHeader: '' },
      collection: {
        enabled: false,
        claudeCode: true,
        codex: false,
        chatgpt: false,
        claudeApp: true,
        screen: false,
      },
      supportsScreen: false,
      notice: 'unreadable',
      answered: true,
      sources: ['claude_code', 'codex', 'chatgpt', 'claude_app'],
    });
  });

  it('reads the screen switch and whether this computer supports it', () => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
      '"collection":{' +
      allOn +
      ',"screen":true},' +
      `"supports":{"screen":true},"notice":null,${question}}`;
    expect(parseSettingsReply(line)).toMatchObject({
      ok: true,
      collection: { screen: true },
      supportsScreen: true,
    });
  });

  it.each([
    ['no screen switch', '"collection":{' + allOn + '},"supports":{"screen":true}'],
    [
      'a screen switch that is not a boolean',
      '"collection":{' + allOn + ',"screen":"on"},"supports":{"screen":true}',
    ],
    ['no support answer', '"collection":{' + allOn + ',"screen":false}'],
    [
      'a support answer that is not a boolean',
      '"collection":{' + allOn + ',"screen":false},"supports":{"screen":"yes"}',
    ],
  ])('rejects a reply with %s', (_name, rest) => {
    const line = `{"model":{"base_url":"u","model":"m","api_key_set":true},${rest}}`;
    expect(() => parseSettingsReply(line)).toThrow(/screen settings/);
  });

  it.each([
    ['sends none', ''],
    ['sends null', ',"notice":null'],
    ['sends something that is not a text', ',"notice":5'],
  ])('has no notice when the agent %s', (_name, notice) => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
      `"collection":{${allOn},"screen":false},` +
      `"supports":{"screen":false}${notice},${question}}`;
    expect(parseSettingsReply(line)).toEqual({
      ok: true,
      harness: 'model',
      model: { baseUrl: 'u', model: 'm', apiKeySet: true, keyHeader: '' },
      collection: {
        enabled: true,
        claudeCode: true,
        codex: true,
        chatgpt: true,
        claudeApp: true,
        screen: false,
      },
      supportsScreen: false,
      notice: null,
      answered: true,
      sources: ['claude_code', 'codex', 'chatgpt', 'claude_app'],
    });
  });

  it('reads whether the first-start question is answered and the sources it asks about', () => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":false},' +
      '"collection":{"enabled":true,"claude_code":true,"codex":true,"chatgpt":true,"claude_app":true,"screen":false},' +
      '"supports":{"screen":true},"notice":null,"answered":false,' +
      '"sources":["claude_code","codex","chatgpt","claude_app","screen","new_tool"]}';
    expect(parseSettingsReply(line)).toMatchObject({
      ok: true,
      answered: false,
      sources: ['claude_code', 'codex', 'chatgpt', 'claude_app', 'screen', 'new_tool'],
    });
  });

  it.each([
    ['no answered', '"sources":[]'],
    ['an answered that is not a boolean', '"answered":"yes","sources":[]'],
    ['no sources', '"answered":false'],
    ['sources that are not a list', '"answered":false,"sources":"claude_code"'],
    ['a source that is not a text', '"answered":false,"sources":["claude_code",1]'],
  ])('rejects a reply with %s', (_name, fields) => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
      `"collection":{${allOn},"screen":false},"supports":{"screen":false},"notice":null,${fields}}`;
    expect(() => parseSettingsReply(line)).toThrow(/first-start question/);
  });

  it('turns an agent error into a result', () => {
    expect(parseSettingsReply('{"error":"invalid api_key"}')).toEqual({
      ok: false,
      error: 'invalid api_key',
    });
  });

  it.each([
    ['not JSON', 'x', /JSON/],
    ['not an object', '1', /not a JSON object/],
    ['no model', '{}', /no model settings/],
    [
      'a key flag that is not a boolean',
      '{"model":{"base_url":"","model":"","api_key_set":1}}',
      /no model/,
    ],
    [
      'no collection',
      '{"model":{"base_url":"","model":"","api_key_set":true}}',
      /no collection settings/,
    ],
    [
      'a switch that is not a boolean',
      '{"model":{"base_url":"","model":"","api_key_set":true},' +
        '"collection":{"enabled":true,"claude_code":"on","codex":true,"chatgpt":true,"claude_app":true,"screen":false},' +
        '"supports":{"screen":false}}',
      /no collection settings/,
    ],
    [
      'no ChatGPT switch',
      '{"model":{"base_url":"","model":"","api_key_set":true},' +
        '"collection":{"enabled":true,"claude_code":true,"codex":true,"claude_app":true,"screen":false},' +
        '"supports":{"screen":false}}',
      /no collection settings/,
    ],
    [
      'a Claude app switch that is not a boolean',
      '{"model":{"base_url":"","model":"","api_key_set":true},' +
        '"collection":{"enabled":true,"claude_code":true,"codex":true,"chatgpt":true,"claude_app":null,"screen":false},' +
        '"supports":{"screen":false}}',
      /no collection settings/,
    ],
  ])('rejects %s', (_name, line, message) => {
    expect(() => parseSettingsReply(line)).toThrow(message);
  });
});

describe('parseCollectionInput', () => {
  it('drops names it does not know beside the ones it does', () => {
    expect(parseCollectionInput({ codex: true, model: {} })).toEqual({ codex: true });
  });

  it('keeps the switches given', () => {
    expect(parseCollectionInput({ codex: false })).toEqual({ codex: false });
    expect(parseCollectionInput({ screen: true })).toEqual({ screen: true });
    expect(parseCollectionInput({ chatgpt: false })).toEqual({ chatgpt: false });
    expect(parseCollectionInput({ claudeApp: false })).toEqual({ claudeApp: false });
    expect(parseCollectionInput({ enabled: true, claudeCode: false, codex: true })).toEqual({
      enabled: true,
      claudeCode: false,
      codex: true,
    });
  });

  it.each([
    ['nothing', {}],
    ['not an object', 1],
    ['a switch that is not a boolean', { codex: 'on' }],
    ['only names it does not know', { claude_code: false, model: {} }],
    ['a screen switch that is not a boolean', { screen: 'on' }],
    ['a ChatGPT switch that is not a boolean', { chatgpt: 'on' }],
    ['a Claude app switch that is not a boolean', { claudeApp: 1 }],
    ['a valid switch beside an invalid one', { enabled: true, codex: 'yes' }],
  ])('refuses %s', (_name, value) => {
    expect(parseCollectionInput(value)).toBeNull();
  });
});

describe('collectionSetLine', () => {
  it('names the screen switch the way the agent does', () => {
    expect(collectionSetLine({ screen: true })).toBe('settings-set {"collection":{"screen":true}}');
  });

  it('names the two app switches the way the agent does', () => {
    expect(collectionSetLine({ chatgpt: false })).toBe(
      'settings-set {"collection":{"chatgpt":false}}',
    );
    expect(collectionSetLine({ claudeApp: false })).toBe(
      'settings-set {"collection":{"claude_app":false}}',
    );
  });

  it('uses the names of the agent and leaves out what is not given', () => {
    expect(collectionSetLine({ claudeCode: false })).toBe(
      'settings-set {"collection":{"claude_code":false}}',
    );
    expect(collectionSetLine({ enabled: true, claudeCode: true, codex: false })).toBe(
      'settings-set {"collection":{"enabled":true,"claude_code":true,"codex":false}}',
    );
  });
});

describe('withCollectionReply', () => {
  const current = {
    ok: true,
    harness: 'model',
    model: { baseUrl: 'new', model: 'new', apiKeySet: false, keyHeader: '' },
    collection: {
      enabled: true,
      claudeCode: true,
      codex: true,
      chatgpt: true,
      claudeApp: true,
      screen: false,
    },
    supportsScreen: true,
    notice: 'old notice',
    answered: true,
    sources: ['claude_code'],
  } as const;
  const reply = {
    collection: {
      enabled: true,
      claudeCode: true,
      codex: false,
      chatgpt: true,
      claudeApp: true,
      screen: true,
    },
    notice: null,
  };

  it('takes the collection and the notice and keeps the model the page holds now', () => {
    expect(withCollectionReply(current, reply)).toEqual({
      ok: true,
      supportsScreen: true,
      harness: 'model',
      model: { baseUrl: 'new', model: 'new', apiKeySet: false, keyHeader: '' },
      answered: true,
      sources: ['claude_code'],
      ...reply,
    });
  });

  it.each([
    ['nothing loaded', null],
    ['a failed load', { ok: false, error: 'no agent' } as const],
  ])('leaves %s as it is', (_name, state) => {
    expect(withCollectionReply(state, reply)).toEqual(state);
  });
});

/** The result of a last line; the Test's other lines are `parseTestLine`'s progress. */
function parseTestReply(line: string) {
  const parsed = parseTestLine(line);
  if (parsed.kind !== 'last') {
    throw new Error('not a last line');
  }
  return parsed.result;
}

describe('the last line of a Test', () => {
  it.each([
    ['{"result":"works","text":"pong"}', { result: 'works', text: 'pong' }],
    ['{"result":"key refused"}', { result: 'key refused' }],
    ['{"result":"model not found"}', { result: 'model not found' }],
    ['{"result":"unreachable"}', { result: 'unreachable' }],
    ['{"result":"timeout"}', { result: 'timeout' }],
    ['{"result":"error","status":502}', { result: 'error', status: 502 }],
    ['{"result":"tools refused"}', { result: 'tools refused' }],
    ['{"result":"no tool call"}', { result: 'no tool call' }],
    ['{"result":"bad tool call"}', { result: 'bad tool call' }],
    ['{"result":"wrong answer"}', { result: 'wrong answer' }],
    ['{"error":"no model address is set"}', { result: 'failed', error: 'no model address is set' }],
  ])('reads %s, with no checks from an older agent', (line, expected) => {
    expect(parseTestReply(line)).toEqual({ ...expected, checks: [] });
  });

  it('reads the checks of the last line', () => {
    const line =
      '{"result":"no tool call","checks":[{"name":"answers","result":"works"},' +
      '{"name":"uses tools","result":"no tool call"}]}';
    expect(parseTestReply(line)).toEqual({
      result: 'no tool call',
      checks: [
        { name: 'answers', result: 'works' },
        { name: 'uses tools', result: 'no tool call' },
      ],
    });
  });

  it.each([
    ['works without text', '{"result":"works"}'],
    ['an error without a status', '{"result":"error"}'],
    ['a result it does not know', '{"result":"fine"}'],
    ['checks that are not a list', '{"result":"timeout","checks":"none"}'],
    ['a check with no name', '{"result":"timeout","checks":[{"result":"timeout"}]}'],
    [
      'a check result it does not know',
      '{"result":"timeout","checks":[{"name":"a","result":"x"}]}',
    ],
    [
      'a check error without a status',
      '{"result":"timeout","checks":[{"name":"a","result":"error"}]}',
    ],
  ])('rejects %s', (_name, line) => {
    expect(() => parseTestReply(line)).toThrow();
  });
});

describe('parseTestLine', () => {
  it('reads the names of the checks', () => {
    expect(parseTestLine('{"checks":["answers","uses tools"]}')).toEqual({
      kind: 'progress',
      progress: { event: 'checks', names: ['answers', 'uses tools'] },
    });
  });

  it.each([
    ['{"check":{"name":"answers","result":"works"}}', { name: 'answers', result: 'works' }],
    [
      '{"check":{"name":"uses tools","result":"skipped"}}',
      { name: 'uses tools', result: 'skipped' },
    ],
    [
      '{"check":{"name":"answers","result":"error","status":502}}',
      { name: 'answers', result: 'error', status: 502 },
    ],
    [
      '{"check":{"name":"uses tools","result":"no tool call"}}',
      { name: 'uses tools', result: 'no tool call' },
    ],
  ])('reads the line of a check that ended: %s', (line, check) => {
    expect(parseTestLine(line)).toEqual({ kind: 'progress', progress: { event: 'check', check } });
  });

  it('reads the last line with the result and every check', () => {
    const line =
      '{"result":"works","text":"pong","checks":[{"name":"answers","result":"works"},' +
      '{"name":"uses tools","result":"works"}]}';
    expect(parseTestLine(line)).toEqual({
      kind: 'last',
      result: {
        result: 'works',
        text: 'pong',
        checks: [
          { name: 'answers', result: 'works' },
          { name: 'uses tools', result: 'works' },
        ],
      },
    });
  });

  it('reads a reply with no check lines as the last line with no checks', () => {
    expect(parseTestLine('{"result":"works","text":"pong"}')).toEqual({
      kind: 'last',
      result: { result: 'works', text: 'pong', checks: [] },
    });
  });

  it.each([
    ['names that are not text', '{"checks":[1]}'],
    ['a check with no result', '{"check":{"name":"answers"}}'],
    ['a check that is not an object', '{"check":"answers"}'],
  ])('rejects %s', (_name, line) => {
    expect(() => parseTestLine(line)).toThrow();
  });
});

describe('the chat harness', () => {
  const base =
    '"model":{"base_url":"u","model":"m","api_key_set":true},' +
    '"collection":{' +
    allOn +
    ',"screen":false},"supports":{"screen":false},"notice":null,' +
    question;

  it('reads the harness of a settings reply, and takes the model from an agent that sends none', () => {
    const harnessOf = (line: string) => {
      const result = parseSettingsReply(line);
      return result.ok ? result.harness : null;
    };
    expect(harnessOf(`{${base},"chat":{"harness":"claude-code"}}`)).toBe('claude-code');
    expect(harnessOf(`{${base},"chat":{"harness":"model"}}`)).toBe('model');
    expect(harnessOf(`{${base},"chat":{"harness":"future"}}`)).toBe('model');
    expect(harnessOf(`{${base}}`)).toBe('model');
  });

  it('checks the harness of the window and writes the line for the agent', () => {
    expect(parseHarness('claude-code')).toBe('claude-code');
    expect(parseHarness('model')).toBe('model');
    expect(parseHarness('codex')).toBeNull();
    expect(parseHarness(undefined)).toBeNull();
    expect(harnessSetLine('claude-code')).toBe('settings-set {"chat":{"harness":"claude-code"}}');
  });
});

/** Sources named `sa`, `saa`, ...: `count` names as the agent writes them, each on. */
function manySources(count: number): Record<string, boolean> {
  return Object.fromEntries([...Array(count).keys()].map((i) => [`s${'a'.repeat(i + 1)}`, true]));
}

describe('the answer to the first-start question', () => {
  it.each<[string, CollectionAnswer, Record<string, boolean>]>([
    [
      'Allow with sources kept on turns collection on with them',
      { allow: true, chosen: { claude_code: true, codex: false, screen: true } },
      { enabled: true, claude_code: true, codex: false, screen: true },
    ],
    [
      'Allow with every source off keeps collection off and saves the sources off',
      { allow: true, chosen: { claude_code: false, codex: false } },
      { enabled: false, claude_code: false, codex: false },
    ],
    [
      'a decline saves only that collection is off',
      { allow: false, chosen: { claude_code: true } },
      { enabled: false },
    ],
  ])('%s', (_name, answer, collection) => {
    expect(JSON.parse(answerSetLine(answer).replace(/^settings-set /, ''))).toEqual({
      answered: true,
      collection,
    });
  });

  it.each([
    ['one source', { allow: true, chosen: { claude_code: true } }],
    ['a decline with no sources', { allow: false, chosen: {} }],
    ['16 sources, the most it takes', { allow: true, chosen: manySources(16) }],
  ])('takes %s', (_name, answer) => {
    expect(parseCollectionAnswer(answer)).toEqual(answer);
  });

  it.each([
    ['nothing', null],
    ['an allow that is not a boolean', { allow: 'yes', chosen: {} }],
    ['no sources', { allow: true }],
    ['a source that is not a boolean', { allow: true, chosen: { claude_code: 'on' } }],
    ['a source not named as the agent names it', { allow: true, chosen: { 'Claude Code': true } }],
    ['the master switch as a source', { allow: true, chosen: { enabled: true } }],
    ['a name with characters the agent never uses', { allow: true, chosen: { __proto__x: true } }],
    ['17 sources', { allow: true, chosen: manySources(17) }],
  ])('rejects %s', (_name, bad) => {
    expect(parseCollectionAnswer(bad)).toBeNull();
  });
});
