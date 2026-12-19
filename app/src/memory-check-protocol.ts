import { isCount, isRecord, parseLine, replyError } from './agent-json';

/** `memory-check`: the agent runs the committed memory cases on the connected model. */
export const memoryCheckLine = 'memory-check';

export const MEMORY_CHECK_CHANNEL = 'settings:memory-check';
export const MEMORY_CHECK_CANCEL_CHANNEL = 'settings:memory-check-cancel';
export const MEMORY_CHECK_PROGRESS_CHANNEL = 'settings:memory-check-progress';

/** One category of entity: `good` once its line came, `null` while the run is still on it. */
export interface MemoryCheckRow {
  readonly name: string;
  readonly good: boolean | null;
}

/** What the window hears while a run goes: the categories, how far the cases are, each category as it ends. */
export type MemoryCheckProgress =
  | { readonly event: 'checks'; readonly names: readonly string[] }
  | { readonly event: 'case'; readonly done: number; readonly of: number }
  | { readonly event: 'check'; readonly name: string; readonly good: boolean };

/** How a run ended. Only the categories, the verdict and the tokens: never a case or its output. */
export type MemoryCheckResult =
  | {
      readonly result: 'finished';
      readonly good: boolean;
      readonly tokensIn: number;
      readonly tokensOut: number;
      /** Judge answers that could not be read; any of them keeps the verdict from "good enough". */
      readonly noVerdict: number;
      readonly checks: readonly MemoryCheckRow[];
    }
  /** `checks`: the kinds that had ended when the run did, so a stopped run still shows them. */
  | {
      readonly result: 'failed';
      readonly error: string;
      readonly checks: readonly MemoryCheckRow[];
    }
  | { readonly result: 'cancelled'; readonly checks: readonly MemoryCheckRow[] };

export type MemoryCheckLine =
  | { readonly kind: 'progress'; readonly progress: MemoryCheckProgress }
  | { readonly kind: 'last'; readonly result: MemoryCheckResult };

const good = 'good enough';
const notGood = 'not good enough';

/** Turns one line of a `memory-check` answer into what it is; `checks` is what the run showed so far. */
export function parseMemoryCheckLine(
  line: string,
  checks: readonly MemoryCheckRow[],
): MemoryCheckLine {
  const reply = parseLine(line);
  if (Array.isArray(reply.checks)) {
    if (!reply.checks.every((name) => typeof name === 'string')) {
      throw new Error('the agent reply has a check name that is not text');
    }
    return { kind: 'progress', progress: { event: 'checks', names: reply.checks as string[] } };
  }
  if (isRecord(reply.case)) {
    const { done, of } = reply.case;
    if (!isCount(done) || !isCount(of)) {
      throw new Error('the agent reply has a case count that is not a number');
    }
    return { kind: 'progress', progress: { event: 'case', done, of } };
  }
  if (isRecord(reply.check)) {
    const { name, result } = reply.check;
    if (typeof name !== 'string' || typeof result !== 'string') {
      throw new Error('the agent reply has a check that is not readable');
    }
    return {
      kind: 'progress',
      progress: { event: 'check', name, good: result === 'works' },
    };
  }
  const error = replyError(reply);
  if (error !== null) {
    return { kind: 'last', result: { result: 'failed', error, checks: ended(checks) } };
  }
  if (reply.result !== good && reply.result !== notGood) {
    throw new Error('the agent gave an unknown memory check result');
  }
  const { tokens, no_verdict: noVerdict } = reply;
  if (!isRecord(tokens) || !isCount(tokens.in) || !isCount(tokens.out) || !isCount(noVerdict)) {
    throw new Error('the agent reply has tokens that are not numbers');
  }
  return {
    kind: 'last',
    result: {
      result: 'finished',
      good: reply.result === good,
      tokensIn: tokens.in,
      tokensOut: tokens.out,
      noVerdict,
      checks,
    },
  };
}

/** The rows that ended: a kind still waiting is not shown once the run is over. */
export function ended(rows: readonly MemoryCheckRow[]): readonly MemoryCheckRow[] {
  return rows.filter((row) => row.good !== null);
}

/** The rows after `progress`: the names open the list, a check line fills its row. */
export function memoryRowsAfter(
  rows: readonly MemoryCheckRow[],
  progress: MemoryCheckProgress,
): readonly MemoryCheckRow[] {
  switch (progress.event) {
    case 'checks':
      return progress.names.map((name) => ({ name, good: null }));
    case 'check':
      return rows.map((row) =>
        row.name === progress.name ? { ...row, good: progress.good } : row,
      );
    case 'case':
      return rows;
  }
}
