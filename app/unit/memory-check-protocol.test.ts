import { describe, expect, it } from 'vitest';
import { memoryRowsAfter, parseMemoryCheckLine } from '../src/memory-check-protocol';

const last =
  '{"result":"not good enough","level":0.7,"precision":0.67,"recall":0.5,"no_verdict":2,' +
  '"tokens":{"planner":{"calls":1,"in":1,"out":1},"judge":{"calls":1,"in":1,"out":1},"in":295800,"out":13787},' +
  '"text":"not good enough: 295800 tokens in, 13787 out in 44 model calls"}';

describe('a memory-check line', () => {
  it('names the kinds, then each case and each kind as it ends', () => {
    expect(parseMemoryCheckLine('{"checks":["person","project"]}', [])).toEqual({
      kind: 'progress',
      progress: { event: 'checks', names: ['person', 'project'] },
    });
    expect(parseMemoryCheckLine('{"case":{"name":"secret case","done":2,"of":9}}', [])).toEqual({
      kind: 'progress',
      progress: { event: 'case', done: 2, of: 9 },
    });
    expect(
      parseMemoryCheckLine(
        '{"check":{"name":"person","result":"under the level","precision":0.5,"recall":1}}',
        [],
      ),
    ).toEqual({ kind: 'progress', progress: { event: 'check', name: 'person', good: false } });
  });

  it('ends with the verdict and the tokens, and never the text of the agent', () => {
    const rows = [{ name: 'person', good: true }];
    const parsed = parseMemoryCheckLine(last, rows);
    expect(parsed).toEqual({
      kind: 'last',
      result: {
        result: 'finished',
        good: false,
        tokensIn: 295800,
        tokensOut: 13787,
        noVerdict: 2,
        checks: rows,
      },
    });
    expect(JSON.stringify(parsed)).not.toContain('model calls');
  });

  it('takes the verdict "good enough" as good', () => {
    const line = last.replace('"result":"not good enough"', '"result":"good enough"');
    expect(parseMemoryCheckLine(line, [])).toMatchObject({ result: { good: true } });
  });

  it('gives an error line as a failed run', () => {
    expect(parseMemoryCheckLine('{"error":"a memory check is already running"}', [])).toEqual({
      kind: 'last',
      result: { result: 'failed', error: 'a memory check is already running', checks: [] },
    });
  });

  it.each([
    '[]',
    '{"result":"fine"}',
    '{"result":"good enough"}',
    '{"case":{"done":"x","of":1}}',
    '{"check":{"name":1}}',
    '{"checks":[1]}',
  ])('refuses %s', (line) => {
    expect(() => parseMemoryCheckLine(line, [])).toThrow();
  });
});

describe('the rows of a run', () => {
  it('open with the names and fill as each kind ends', () => {
    const opened = memoryRowsAfter([], { event: 'checks', names: ['a', 'b'] });
    expect(opened).toEqual([
      { name: 'a', good: null },
      { name: 'b', good: null },
    ]);
    const one = memoryRowsAfter(opened, { event: 'check', name: 'b', good: true });
    expect(one).toEqual([
      { name: 'a', good: null },
      { name: 'b', good: true },
    ]);
    expect(memoryRowsAfter(one, { event: 'case', done: 1, of: 2 })).toBe(one);
  });
});
