import { describe, expect, it } from 'vitest';
import {
  answerSetLine,
  collectionSetLine,
  flowModelSetLine,
  harnessSetLine,
  parseCollectionAnswer,
  parseCollectionInput,
  parseFlowModelInput,
  parseHarness,
  parseModelInput,
  parseReadsInput,
  parseSettingsReply,
  parseSpendCapInput,
  parseSpendCapText,
  readsSetLine,
  spendCapSetLine,
  parseTestLine,
  removeKeyLine,
  withCollectionReply,
  settingsSetLine,
  settingsTestLine,
} from '../src/agent-settings';
import type { AllowedReads, CollectionAnswer } from '../src/agent-settings';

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

/** A reply of a paused agent: `extra` is spliced in as top-level or collection fields. */
const pausedReply = (collectionExtra: string, topExtra: string): string =>
  '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
  '"collection":{"enabled":false,"claude_code":true,"codex":true,"chatgpt":true,"claude_app":true,"screen":false' +
  `${collectionExtra}},"supports":{"screen":false},${topExtra}${question}}`;

describe('the resume time of a pause, in a settings reply', () => {
  it('reads the resume time and the refusal of a timed pause', () => {
    const reply = parseSettingsReply(
      pausedReply(
        ',"resume_at":"2026-12-15T11:00:00Z"',
        '"resume_refused":"collection stays off: the Construct host is not ready yet",',
      ),
    );
    expect(reply.ok && reply.collection.resumeAt).toBe(Date.parse('2026-12-15T11:00:00Z'));
    expect(reply.ok && reply.resumeRefused).toBe(
      'collection stays off: the Construct host is not ready yet',
    );
  });

  it('reads a reply without a resume time, as an older agent sends', () => {
    const reply = parseSettingsReply(pausedReply('', ''));
    expect(reply.ok && reply.collection.resumeAt).toBeUndefined();
    expect(reply.ok && 'resumeAt' in reply.collection).toBe(false);
    expect(reply.ok && reply.resumeRefused).toBeNull();
  });

  it('takes a resume time that is not a time as none', () => {
    const reply = parseSettingsReply(pausedReply(',"resume_at":"soon"', ''));
    expect(reply.ok && reply.collection.resumeAt).toBeUndefined();
  });
});

describe('parseSettingsReply', () => {
  it('reads the model section', () => {
    const line =
      '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
      '"collection":{"enabled":false,"claude_code":true,"codex":false,"chatgpt":false,"claude_app":true,"screen":false},' +
      `"supports":{"screen":false},"notice":"unreadable",${question}}`;
    expect(parseSettingsReply(line)).toEqual({
      ok: true,
      harness: 'model',
      flowModels: [],
      spendCapUsdPerHour: 0,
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
      reads: { apps: [], hosts: [] },
      notice: 'unreadable',
      resumeRefused: null,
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
      flowModels: [],
      spendCapUsdPerHour: 0,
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
      reads: { apps: [], hosts: [] },
      notice: null,
      resumeRefused: null,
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
  it('keeps a resume time given with a pause', () => {
    expect(parseCollectionInput({ enabled: false, resumeAt: 5 })).toEqual({
      enabled: false,
      resumeAt: 5,
    });
  });

  it.each([
    ['a resume time alone', { resumeAt: 1 }],
    ['a resume time with collection on', { enabled: true, resumeAt: 1 }],
    ['a resume time that is not a number', { enabled: false, resumeAt: Number.NaN }],
    ['a resume time that is a string', { enabled: false, resumeAt: '1' }],
    ['a resume time beyond the Date range', { enabled: false, resumeAt: 1e20 }],
  ])('refuses %s', (_name, value) => {
    expect(parseCollectionInput(value)).toBeNull();
  });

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

const readsReply = (reads: string): string =>
  '{"model":{"base_url":"u","model":"m","api_key_set":true},' +
  '"collection":{"enabled":true,"claude_code":true,"codex":true,"chatgpt":true,"claude_app":true,"screen":true},' +
  `"supports":{"screen":true},"notice":null,${question},"reads":${reads}}`;

describe('what the agent may read, in a settings reply', () => {
  it('reads the applications and the websites with their chats', () => {
    const result = parseSettingsReply(
      readsReply(
        '{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":true,"chats":["Ann","Bob"]}],' +
          '"hosts":[{"host":"example.com","on":false,"chats":[]}]}',
      ),
    );
    expect(result).toMatchObject({
      ok: true,
      reads: {
        apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: true, chats: ['Ann', 'Bob'] }],
        hosts: [{ host: 'example.com', on: false, chats: [] }],
      },
    });
  });

  it('reads an agent that sends no lists as having none', () => {
    const line = readsReply('{"apps":[],"hosts":[]}').replace(/,"reads":.*\}$/, '}');
    expect(parseSettingsReply(line)).toMatchObject({ ok: true, reads: { apps: [], hosts: [] } });
  });

  it.each([
    ['lists that are not lists', '{"apps":{},"hosts":[]}'],
    ['an application with no bundle id', '{"apps":[{"name":"x","on":true,"chats":[]}],"hosts":[]}'],
    [
      'an application with no switch',
      '{"apps":[{"bundle_id":"a","name":"x","chats":[]}],"hosts":[]}',
    ],
    ['a website with no host', '{"apps":[],"hosts":[{"on":true,"chats":[]}]}'],
    ['chats that are not text', '{"apps":[],"hosts":[{"host":"a.com","on":true,"chats":[1]}]}'],
  ])('refuses a reply with %s', (_name, reads) => {
    expect(() => parseSettingsReply(readsReply(reads))).toThrow();
  });
});

describe('readsSetLine', () => {
  it('names the application and the website the way the agent does', () => {
    expect(
      readsSetLine({
        apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: true }],
        hosts: [{ host: 'example.com', chats: ['Ann'] }],
      }),
    ).toBe(
      'settings-set {"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":true}],' +
        '"hosts":[{"host":"example.com","chats":["Ann"]}]}}',
    );
  });

  it('leaves out a list that is not given', () => {
    expect(readsSetLine({ hosts: [{ host: 'example.com', on: false }] })).toBe(
      'settings-set {"reads":{"hosts":[{"host":"example.com","on":false}]}}',
    );
  });
});

describe('parseReadsInput', () => {
  it('keeps what it knows of each entry and drops the rest', () => {
    expect(
      parseReadsInput({
        apps: [{ bundleId: 'a.b', name: 'A', on: true, chats: ['x'], extra: 1 }],
        hosts: [{ host: 'example.com', on: false }],
      }),
    ).toEqual({
      apps: [{ bundleId: 'a.b', name: 'A', on: true, chats: ['x'] }],
      hosts: [{ host: 'example.com', on: false }],
    });
  });

  it.each([
    ['null', null],
    ['no entry', {}],
    ['empty lists', { apps: [], hosts: [] }],
    ['an application that is not an object', { apps: ['a.b'] }],
    ['an empty bundle id', { apps: [{ bundleId: ' ', on: true }] }],
    ['a switch that is not a boolean', { hosts: [{ host: 'a.com', on: 'yes' }] }],
    ['chats that are not a list', { apps: [{ bundleId: 'a.b', chats: 'x' }] }],
    ['an empty chat', { apps: [{ bundleId: 'a.b', chats: [' '] }] }],
    ['a chat of 201 characters', { apps: [{ bundleId: 'a.b', chats: ['x'.repeat(201)] }] }],
    ['a chat with a control character', { apps: [{ bundleId: 'a.b', chats: ['a\nb'] }] }],
    [
      '101 chats',
      { apps: [{ bundleId: 'a.b', chats: Array.from({ length: 101 }, (_, i) => `c${i}`) }] },
    ],
    ['a valid entry beside an invalid one', { apps: [{ bundleId: 'a.b' }, { bundleId: '' }] }],
  ])('refuses %s', (_name, value) => {
    expect(parseReadsInput(value)).toBeNull();
  });
});

describe('collectionSetLine', () => {
  it('writes a timed pause as one update', () => {
    expect(
      collectionSetLine({ enabled: false, resumeAt: Date.parse('2026-12-15T11:00:00Z') }),
    ).toBe('settings-set {"collection":{"enabled":false,"resume_at":"2026-12-15T11:00:00.000Z"}}');
  });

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
    flowModels: [],
    spendCapUsdPerHour: 0,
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
    reads: { apps: [], hosts: [] },
    notice: 'old notice',
    resumeRefused: 'old reason',
    answered: true,
    sources: ['claude_code'],
  } as const;
  const reads: AllowedReads = {
    apps: [{ bundleId: 'com.example.Zulip', name: 'Zulip', on: true, chats: ['Ann'] }],
    hosts: [{ host: 'example.com', on: false, chats: [] }],
  };
  const reply = {
    reads,
    collection: {
      enabled: true,
      claudeCode: true,
      codex: false,
      chatgpt: true,
      claudeApp: true,
      screen: true,
    },
    notice: null,
    resumeRefused: null,
  };

  it('takes the collection, the reads and the notice and keeps the model the page holds now', () => {
    expect(withCollectionReply(current, reply)).toEqual({
      ok: true,
      supportsScreen: true,
      harness: 'model',
      flowModels: [],
      spendCapUsdPerHour: 0,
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

  it('reads the model of each flow in order, and has none from an agent that sends none', () => {
    const flowModelsOf = (chat: string) => {
      const result = parseSettingsReply(`{${base},"chat":${chat}}`);
      return result.ok ? result.flowModels : null;
    };
    expect(
      flowModelsOf(
        '{"harness":"claude-code","models":[' +
          '{"flow":"planner","model":"sonnet","default":"sonnet"},' +
          '{"flow":"labeller","model":"haiku","default":"opus"}]}',
      ),
    ).toEqual([
      { flow: 'planner', model: 'sonnet', defaultModel: 'sonnet' },
      { flow: 'labeller', model: 'haiku', defaultModel: 'opus' },
    ]);
    expect(flowModelsOf('{"harness":"model"}')).toEqual([]);
    expect(flowModelsOf('null')).toEqual([]);
    for (const odd of [
      '{"models":{"planner":"sonnet"}}',
      '{"models":[{"flow":"planner","model":"gpt","default":"sonnet"}]}',
      '{"models":[{"flow":"planner","model":"sonnet"}]}',
      '{"models":[{"model":"sonnet","default":"sonnet"}]}',
    ]) {
      expect(() => flowModelsOf(odd), odd).toThrow();
    }
  });

  it('checks the flow model of the window and writes the line for the agent', () => {
    expect(parseFlowModelInput({ flow: 'labeller', model: 'haiku' })).toEqual({
      flow: 'labeller',
      model: 'haiku',
    });
    expect(parseFlowModelInput({ flow: 'session_notes', model: 'opus' })).not.toBeNull();
    for (const odd of [
      { flow: 'labeller', model: 'gpt' },
      { flow: 'labeller', model: '--help' },
      { flow: 'Labeller', model: 'haiku' },
      { flow: 'labeller"', model: 'haiku' },
      { flow: '', model: 'haiku' },
      { model: 'haiku' },
      'labeller',
      null,
    ]) {
      expect(parseFlowModelInput(odd), JSON.stringify(odd)).toBeNull();
    }
    expect(flowModelSetLine({ flow: 'labeller', model: 'haiku' })).toBe(
      'settings-set {"chat":{"models":{"labeller":"haiku"}}}',
    );
  });

  it('reads the spend cap of the chat, and has none from an agent that sends none or a bad one', () => {
    const capOf = (chat: string) => {
      const result = parseSettingsReply(`{${base},"chat":${chat}}`);
      return result.ok ? result.spendCapUsdPerHour : null;
    };
    expect(capOf('{"harness":"claude-code","spend_cap_usd_per_hour":2.5}')).toBe(2.5);
    expect(capOf('{"spend_cap_usd_per_hour":0}')).toBe(0);
    for (const odd of [
      '{"harness":"model"}',
      'null',
      '{"spend_cap_usd_per_hour":-1}',
      '{"spend_cap_usd_per_hour":"5"}',
    ]) {
      expect(capOf(odd), odd).toBe(0);
    }
  });

  it('checks the spend cap of the window and writes the line for the agent', () => {
    expect(parseSpendCapInput(0)).toBe(0);
    expect(parseSpendCapInput(2.5)).toBe(2.5);
    for (const odd of [-0.01, Number.NaN, Number.POSITIVE_INFINITY, '5', null, undefined]) {
      expect(parseSpendCapInput(odd), String(odd)).toBeNull();
    }
    expect(spendCapSetLine(2.5)).toBe('settings-set {"chat":{"spend_cap_usd_per_hour":2.5}}');
  });

  it('reads the cap typed in the field: empty is no cap, and only dollars of 0 or more count', () => {
    expect(parseSpendCapText('')).toBe(0);
    expect(parseSpendCapText('  ')).toBe(0);
    expect(parseSpendCapText('0')).toBe(0);
    expect(parseSpendCapText(' 12.5 ')).toBe(12.5);
    for (const odd of ['-1', 'five', '1,5', '2 dollars', 'Infinity', 'NaN']) {
      expect(parseSpendCapText(odd), odd).toBeNull();
    }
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
