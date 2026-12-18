import { describe, expect, it } from 'vitest';
import { parsePart, parseScreen, parseStatusReply } from '../src/agent-status';

describe('parseStatusReply', () => {
  it('turns a running reply into a running status and drops unknown fields', () => {
    expect(parseStatusReply('{"status":"running","version":"0.1.0","pid":42,"extra":"x"}')).toEqual(
      { state: 'running', version: '0.1.0', pid: 42, startAtLogin: 'unknown' },
    );
  });

  it('carries the model name the agent reports', () => {
    expect(
      parseStatusReply('{"status":"running","version":"0.1.0","pid":42,"model":"example-model"}'),
    ).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      model: 'example-model',
      startAtLogin: 'unknown',
    });
  });

  it.each(['registered', 'not_registered'] as const)('carries the service field %s', (service) => {
    expect(
      parseStatusReply(`{"status":"running","version":"0.1.0","pid":42,"service":"${service}"}`),
    ).toEqual({ state: 'running', version: '0.1.0', pid: 42, startAtLogin: service });
  });

  it('reads a reply of an older agent, with no service field, as unknown', () => {
    expect(parseStatusReply('{"status":"running","version":"0.1.0","pid":42}')).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      startAtLogin: 'unknown',
    });
  });

  it('carries the state and the reason of the database and the Construct gear', () => {
    expect(
      parseStatusReply(
        JSON.stringify({
          status: 'running',
          version: '0.1.0',
          pid: 42,
          database: { state: 'failed', reason: 'pgvector is not built for this platform yet' },
          construct: { state: 'failed', reason: 'the database is not running' },
        }),
      ),
    ).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      startAtLogin: 'unknown',
      database: { state: 'failed', reason: 'pgvector is not built for this platform yet' },
      construct: { state: 'failed', reason: 'the database is not running' },
    });
  });

  it('reads the chat harness, and skips one it does not know', () => {
    const reply = (chat: unknown) =>
      parseStatusReply(JSON.stringify({ status: 'running', version: '1', pid: 1, chat }));
    const chat = (status: ReturnType<typeof reply>) =>
      status.state === 'running' ? status.chat : undefined;
    expect(chat(reply({ harness: 'claude-code', label: 'Claude Code (Max)' }))).toEqual({
      harness: 'claude-code',
      label: 'Claude Code (Max)',
    });
    expect(chat(reply({ harness: 'model', label: 'my model (not set)' }))?.label).toBe(
      'my model (not set)',
    );
    for (const odd of [null, 7, { harness: 'codex', label: 'x' }, { harness: 'model' }]) {
      expect(chat(reply(odd))).toBeUndefined();
    }
  });

  it('reads the model state and the result of the Claude Code check', () => {
    const reply = (extra: object) =>
      parseStatusReply(
        JSON.stringify({
          status: 'running',
          version: '1',
          pid: 1,
          chat: { harness: 'claude-code', label: 'Claude Code', result: 'not signed in' },
          ...extra,
        }),
      );
    const status = reply({ model_state: 'key_rejected' });
    expect(status.state === 'running' && status.modelState).toBe('key_rejected');
    expect(status.state === 'running' && status.chat?.result).toBe('not signed in');
    for (const odd of ['Configured', 7, null]) {
      const unknown = reply({ model_state: odd });
      expect(unknown.state === 'running' && unknown.modelState).toBeUndefined();
    }
  });

  it('reads the spend cap and when it frees, and skips one it does not know', () => {
    const cap = (spendCap: unknown) => {
      const status = parseStatusReply(
        JSON.stringify({ status: 'running', version: '1', pid: 1, spend_cap: spendCap }),
      );
      return status.state === 'running' ? status.spendCap : undefined;
    };
    expect(
      cap({
        state: 'reached',
        cap_usd_per_hour: 2,
        spent_usd: 2.1,
        frees_at: '2026-12-06T21:30:00Z',
      }),
    ).toEqual({
      state: 'reached',
      capUsdPerHour: 2,
      spentUsd: 2.1,
      freesAt: Date.parse('2026-12-06T21:30:00Z'),
    });
    expect(cap({ state: 'under', cap_usd_per_hour: 2, spent_usd: 0.5 })).toEqual({
      state: 'under',
      capUsdPerHour: 2,
      spentUsd: 0.5,
    });
    expect(cap({ state: 'off', cap_usd_per_hour: 0, spent_usd: 0 })?.state).toBe('off');
    for (const odd of [
      null,
      7,
      { state: 'paused', cap_usd_per_hour: 2, spent_usd: 0 },
      { state: 'under', cap_usd_per_hour: 'two', spent_usd: 0 },
      { state: 'under', cap_usd_per_hour: 2 },
    ]) {
      expect(cap(odd), JSON.stringify(odd)).toBeUndefined();
    }
  });

  it('reads the plain state strings of an older agent', () => {
    expect(
      parseStatusReply(
        '{"status":"running","version":"0.1.0","pid":42,"database":"failed","construct":"starting"}',
      ),
    ).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      startAtLogin: 'unknown',
      database: { state: 'failed' },
      construct: { state: 'starting' },
    });
  });

  it('skips a part it does not know and still reads the rest of the reply', () => {
    expect(
      parseStatusReply(
        JSON.stringify({
          status: 'running',
          version: '0.1.0',
          pid: 42,
          model: 'm',
          database: { state: 'sleeping', reason: 'x' },
          construct: 7,
        }),
      ),
    ).toEqual({ state: 'running', version: '0.1.0', pid: 42, model: 'm', startAtLogin: 'unknown' });
  });

  it.each([
    ['ready', { state: 'ready' }],
    ['starting', { state: 'starting' }],
    [{ state: 'ready' }, { state: 'ready' }],
    // A ready part has no reason to show, whatever the agent sends.
    [{ state: 'ready', reason: 'old text' }, { state: 'ready' }],
    [
      { state: 'starting', reason: 'waiting for the database' },
      { state: 'starting', reason: 'waiting for the database' },
    ],
    [
      { state: 'failed', reason: '  PostgreSQL does not start ' },
      { state: 'failed', reason: 'PostgreSQL does not start' },
    ],
    [{ state: 'failed', reason: '' }, { state: 'failed' }],
    [{ state: 'failed', reason: 3 }, { state: 'failed' }],
    [{ state: 'failed' }, { state: 'failed' }],
  ])('reads the part %j', (value, part) => {
    expect(parsePart(value)).toEqual(part);
  });

  it.each([['unknown'], [''], [null], [7], [[]], [{}], [{ state: 'Ready' }], [{ state: 1 }]])(
    'skips the part %j',
    (value) => {
      expect(parsePart(value)).toBeUndefined();
    },
  );

  it('reads the grants of the screen row and skips what it does not know', () => {
    const line = JSON.stringify({
      status: 'running',
      version: '0.1.0',
      pid: 1,
      screen: {
        state: 'needs_permission',
        grants: [
          { name: 'accessibility', state: 'granted' },
          { name: 'automation', state: 'browser_not_running' },
          { name: 'screen_recording', state: 'not_asked' },
          { name: 'something_new', state: 'granted' },
          { name: 'input_monitoring', state: 'maybe' },
          'junk',
        ],
      },
    });
    expect(parseStatusReply(line)).toMatchObject({
      grants: [
        { name: 'accessibility', state: 'granted' },
        { name: 'automation', state: 'browser_not_running' },
        { name: 'screen_recording', state: 'not_asked' },
      ],
    });
  });

  it.each([
    ['no screen row', ''],
    ['a screen row with no grants', ',"screen":{"state":"off"}'],
    ['a screen row that is not an object', ',"screen":3'],
  ])('has no grants with %s', (_name, extra) => {
    const line = `{"status":"running","version":"0.1.0","pid":1${extra}}`;
    expect(parseStatusReply(line)).not.toHaveProperty('grants');
  });

  it.each([
    ['not JSON', 'running', /JSON/],
    ['not an object', '"running"', /not a JSON object/],
    ['null', 'null', /not a JSON object/],
    [
      'a status that is not running',
      '{"status":"stopping","version":"0.1.0","pid":1}',
      /did not report running/,
    ],
    ['no version', '{"status":"running","pid":1}', /no version/],
    ['a version that is not text', '{"status":"running","version":1,"pid":1}', /no version/],
    [
      'a model that is not text',
      '{"status":"running","version":"0.1.0","pid":1,"model":3}',
      /model/,
    ],
    [
      'a service that is neither value',
      '{"status":"running","version":"0.1.0","pid":1,"service":"maybe"}',
      /service/,
    ],
    ['no pid', '{"status":"running","version":"0.1.0"}', /no pid/],
    ['a pid that is not a number', '{"status":"running","version":"0.1.0","pid":"1"}', /no pid/],
  ])('rejects a reply with %s', (_name, line, message) => {
    expect(() => parseStatusReply(line)).toThrow(message);
  });
});

const base = { status: 'running', version: '0.1.0', pid: 42 };

describe('the connectors of a status reply', () => {
  const at = '2026-01-02T03:04:05Z';

  it('keeps the other fields and reads each tool', () => {
    const status = parseStatusReply(
      JSON.stringify({
        ...base,
        model: 'example-model',
        connectors: {
          'claude-code': { turns: 7, skipped: 1, scanning: false, last_turn: at },
          codex: { turns: 0, skipped: 0, scanning: true },
        },
      }),
    );
    expect(status).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      model: 'example-model',
      startAtLogin: 'unknown',
      connectors: [
        {
          name: 'claude-code',
          state: 'collecting',
          turns: 7,
          skipped: 1,
          unreadable: 0,
          lastTurnAt: Date.parse(at),
          notInstalled: false,
        },
        {
          name: 'codex',
          state: 'scanning',
          turns: 0,
          skipped: 0,
          unreadable: 0,
          notInstalled: false,
        },
      ],
    });
  });

  it('reads a tool whose app is not installed, and nothing but `true` as such', () => {
    const status = parseStatusReply(
      JSON.stringify({
        ...base,
        connectors: {
          chatgpt: { turns: 0, not_installed: true },
          'claude-app': { turns: 0, not_installed: 'yes' },
        },
      }),
    );
    expect(status).toMatchObject({
      connectors: [
        { name: 'chatgpt', notInstalled: true },
        { name: 'claude-app', notInstalled: false },
      ],
    });
  });

  it('reads an off tool and a failed one with its reason, a failure outranking the rest', () => {
    const status = parseStatusReply(
      JSON.stringify({
        ...base,
        connectors: {
          'claude-code': {
            turns: 3,
            skipped: 0,
            scanning: true,
            off: true,
            unreadable: 2,
            error: ' the session files cannot be listed ',
          },
          codex: { turns: 0, skipped: 0, scanning: false, off: true },
        },
      }),
    );
    expect(status).toMatchObject({
      connectors: [
        {
          name: 'claude-code',
          state: 'failed',
          reason: 'the session files cannot be listed',
          unreadable: 2,
        },
        { name: 'codex', state: 'off' },
      ],
    });
  });

  it('reads an error that is not a text, or is empty, as a failed tool with no reason', () => {
    const status = parseStatusReply(
      JSON.stringify({
        ...base,
        connectors: {
          a: { turns: 1, error: true },
          b: { turns: 1, error: '  ' },
          c: { turns: 1, error: null },
          d: [],
        },
      }),
    );
    expect(status).toMatchObject({
      connectors: [
        { name: 'a', state: 'failed' },
        { name: 'b', state: 'failed' },
        { name: 'c', state: 'collecting' },
      ],
    });
    expect(status).not.toHaveProperty('connectors.0.reason');
    expect(status).not.toHaveProperty('connectors.1.reason');
    expect(status).not.toHaveProperty('connectors.3');
  });

  it('parses a reply with no connectors, or with a shape or a field it does not know', () => {
    expect(parseStatusReply(JSON.stringify(base))).not.toHaveProperty('connectors');
    expect(parseStatusReply(JSON.stringify({ ...base, connectors: [1] }))).not.toHaveProperty(
      'connectors',
    );
    const status = parseStatusReply(
      JSON.stringify({
        ...base,
        connectors: {
          a: 'broken',
          b: { turns: 'many', last_turn: 'yesterday', future: true, scanning: false },
        },
      }),
    );
    expect(status).toMatchObject({
      connectors: [{ name: 'b', state: 'collecting', turns: 0, skipped: 0 }],
    });
    expect(status).not.toHaveProperty('connectors.0.lastTurnAt');
  });
});

describe('the screen row of a status reply', () => {
  const at = '2026-01-02T03:04:05Z';
  const grants = [
    { name: 'accessibility', state: 'granted' },
    { name: 'screen_recording', state: 'denied' },
    { name: 'automation', state: 'not_asked' },
    { name: 'input_monitoring', state: 'browser_not_running' },
  ];

  it('reads a collecting row with its samples and the time of the last', () => {
    expect(
      parseScreen({ state: 'collecting', samples_today: 12, last_sample: at, grants }),
    ).toEqual({ state: 'collecting', samplesToday: 12, lastSampleAt: Date.parse(at), missing: [] });
  });

  it('drops a reason on a collecting row: there is nothing to explain', () => {
    expect(parseScreen({ state: 'collecting', reason: 'stale', samples_today: 1 })).toEqual({
      state: 'collecting',
      samplesToday: 1,
      missing: [],
    });
  });

  it('names the permissions that are missing and keeps the reason when it needs one', () => {
    expect(
      parseScreen({
        state: 'needs_permission',
        reason: 'a permission is missing',
        samples_today: 0,
        grants,
      }),
    ).toEqual({
      state: 'needs_permission',
      reason: 'a permission is missing',
      samplesToday: 0,
      missing: ['screen_recording', 'automation'],
    });
  });

  it('names no permission when only a browser that is not running is not allowed, or none came', () => {
    const row = { state: 'needs_permission', samples_today: 0 };
    expect(
      parseScreen({ ...row, grants: [{ name: 'automation', state: 'browser_not_running' }] }),
    ).toEqual({ state: 'needs_permission', samplesToday: 0, missing: [] });
    expect(parseScreen(row)).toEqual({ state: 'needs_permission', samplesToday: 0, missing: [] });
  });

  it('keeps the reason of an off row and of a failed one, trimmed', () => {
    expect(parseScreen({ state: 'off', reason: ' switched off ', samples_today: 0 })).toEqual({
      state: 'off',
      reason: 'switched off',
      samplesToday: 0,
      missing: [],
    });
    expect(parseScreen({ state: 'failed', reason: 'broken', samples_today: 2 })).toEqual({
      state: 'failed',
      reason: 'broken',
      samplesToday: 2,
      missing: [],
    });
  });

  it('shows nothing for a computer that cannot collect, an unknown state or another shape', () => {
    expect(
      parseScreen({ state: 'off', reason: 'not supported on this computer', samples_today: 0 }),
    ).toBeUndefined();
    expect(parseScreen({ state: 'sleeping' })).toBeUndefined();
    expect(parseScreen('collecting')).toBeUndefined();
    expect(parseScreen(null)).toBeUndefined();
  });

  it('leaves out a field of another type instead of failing', () => {
    const row = parseScreen({ state: 'collecting', samples_today: 'many', last_sample: 'soon' });
    expect(row).toEqual({ state: 'collecting', samplesToday: 0, missing: [] });
    expect(parseScreen({ state: 'collecting', samples_today: -1 })).toEqual({
      state: 'collecting',
      samplesToday: 0,
      missing: [],
    });
  });

  it('is part of a running status, and a reply with none still parses as before', () => {
    const base = { status: 'running', version: '0.1.0', pid: 42 };
    expect(
      parseStatusReply(JSON.stringify({ ...base, screen: { state: 'off', samples_today: 0 } })),
    ).toEqual({
      state: 'running',
      version: '0.1.0',
      pid: 42,
      startAtLogin: 'unknown',
      screen: { state: 'off', samplesToday: 0, missing: [] },
    });
    expect(parseStatusReply(JSON.stringify(base))).not.toHaveProperty('screen');
    expect(parseStatusReply(JSON.stringify({ ...base, screen: 7 }))).not.toHaveProperty('screen');
  });
});
