import { describe, expect, it } from 'vitest';
import {
  isRunning,
  parseEstimateReply,
  parseSetupReply,
  setupPercent,
  setupStartLine,
} from '../src/dashboard-setup-protocol';

const counts = '"sessions":3,"text_bytes":2048,"sent":100,"received":40';

describe('a setup reply', () => {
  it('gives the state and the counts of a run that goes', () => {
    const result = parseSetupReply(`{"state":"reading_and_building",${counts}}`);
    expect(result).toEqual({
      ok: true,
      status: {
        state: 'reading_and_building',
        sessions: 3,
        textBytes: 2048,
        sent: 100,
        received: 40,
      },
    });
  });

  it('gives the report of a run that is done and the reason of one that failed', () => {
    const done = parseSetupReply(`{"state":"done",${counts},"report":"# Found"}`);
    expect(done.ok && done.status.report).toBe('# Found');
    const failed = parseSetupReply(`{"state":"failed",${counts},"error":"no session to read"}`);
    expect(failed.ok && failed.status.error).toBe('no session to read');
  });

  it('gives how far the read is and what the setup did to Memory', () => {
    const going = parseSetupReply(
      `{"state":"reading_and_building",${counts},"progress":{"read":1,"total":3},"memory":"rebuilding"}`,
    );
    expect(going.ok && going.status.progress).toEqual({ read: 1, total: 3 });
    expect(going.ok && going.status.memory).toBe('rebuilding');
    // What the window does not know is left out, and the status stands.
    for (const extra of [
      '"progress":{"read":4,"total":3}',
      '"progress":{"read":0,"total":0}',
      '"progress":7',
      '"memory":"other"',
    ]) {
      const result = parseSetupReply(`{"state":"done",${counts},${extra}}`);
      expect(result.ok && 'progress' in result.status).toBe(false);
      expect(result.ok && 'memory' in result.status).toBe(false);
    }
  });

  it('says that the run waits for the sessions to load, and only when it does', () => {
    const waiting = parseSetupReply(`{"state":"writing_files",${counts},"loading":true}`);
    expect(waiting.ok && waiting.status.loading).toBe(true);
    for (const extra of ['"loading":false', '"loading":"yes"', '"loading":1']) {
      const result = parseSetupReply(`{"state":"writing_files",${counts},${extra}}`);
      expect(result.ok && 'loading' in result.status).toBe(false);
    }
  });

  it('moves the bar with the sessions that are read', () => {
    expect(setupPercent('writing_files', undefined)).toBe(33);
    expect(setupPercent('reading_and_building', undefined)).toBe(66);
    expect(setupPercent('reading_and_building', { read: 0, total: 62 })).toBe(33);
    expect(setupPercent('reading_and_building', { read: 31, total: 62 })).toBe(62);
    expect(setupPercent('reading_and_building', { read: 62, total: 62 })).toBe(90);
    expect(setupPercent('done', undefined)).toBe(100);
  });

  it('gives the error of the agent as it is', () => {
    expect(parseSetupReply('{"error":"no model is set"}')).toEqual({
      ok: false,
      error: 'no model is set',
    });
  });

  it('refuses a state the window does not know and a count that is not a number', () => {
    expect(() => parseSetupReply(`{"state":"paused",${counts}}`)).toThrow();
    expect(() =>
      parseSetupReply('{"state":"done","sessions":"3","text_bytes":0,"sent":0,"received":0}'),
    ).toThrow();
    expect(() => parseSetupReply('[]')).toThrow();
  });

  it('says that only the two steps of a run are running', () => {
    expect(isRunning('writing_files')).toBe(true);
    expect(isRunning('reading_and_building')).toBe(true);
    for (const state of ['idle', 'done', 'failed', 'cancelled'] as const) {
      expect(isRunning(state)).toBe(false);
    }
  });

  it('asks for the 30 days and nothing else', () => {
    expect(setupStartLine).toBe('dashboard-setup-start {"days":30}');
  });

  it('gives what the run used and who pays for it', () => {
    const used = '"calls":118,"in":3000000,"out":120000,"seconds":2460';
    const plan = parseSetupReply(
      `{"state":"done",${counts},"used":{${used},"usd":48.1,"pays":"plan","plan":"Team"}}`,
    );
    expect(plan.ok && plan.status.used).toEqual({
      calls: 118,
      tokens: 3_120_000,
      usd: 48.1,
      seconds: 2460,
      payer: { kind: 'plan', name: 'Team' },
    });
    // A model with no price, and an agent that does not know yet who pays.
    const own = parseSetupReply(`{"state":"done",${counts},"used":{${used},"usd":null}}`);
    expect(own.ok && own.status.used).toMatchObject({ usd: null, payer: { kind: 'account' } });
    for (const broken of ['7', '{"calls":1}', '{"calls":-1,"in":0,"out":0,"seconds":0}']) {
      const result = parseSetupReply(`{"state":"done",${counts},"used":${broken}}`);
      expect(result.ok && 'used' in result.status).toBe(false);
    }
  });
});

describe('an estimate reply', () => {
  const ready =
    '"state":"ready","sessions":59,"text_bytes":6000000,"calls":120,"minutes":{"low":22,"high":55},"tokens":{"low":2766666,"high":10200000}';

  it('gives the ranges and who pays', () => {
    expect(
      parseEstimateReply(`{${ready},"usd":{"low":25,"high":74},"pays":"plan","plan":"Team"}`),
    ).toEqual({
      state: 'ready',
      sessions: 59,
      minutes: { low: 22, high: 55 },
      tokens: { low: 2_766_666, high: 10_200_000 },
      usd: { low: 25, high: 74 },
      payer: { kind: 'plan', name: 'Team' },
    });
    expect(parseEstimateReply(`{${ready},"usd":null,"pays":"model"}`)).toMatchObject({
      usd: null,
      payer: { kind: 'model' },
    });
  });

  it('gives the states before one, and takes what it cannot read as no estimate', () => {
    for (const state of ['loading', 'counting', 'empty', 'failed'] as const) {
      expect(parseEstimateReply(`{"state":"${state}"}`)).toEqual({ state });
    }
    for (const line of [
      '{"error":"unknown command"}',
      '{"state":"ready"}',
      `{${ready.replace('"high":55', '"high":5')},"pays":"plan"}`,
      'not json',
    ]) {
      expect(parseEstimateReply(line)).toEqual({ state: 'failed' });
    }
  });
});
