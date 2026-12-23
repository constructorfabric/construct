import { isCount, isRecord, parseLine, replyError } from './agent-json';

/**
 * What the first read of the history costs, as the agent counts it: numbers only, never the text
 * of a prompt or of the memory. `usd` is the price at API rates; `null` when the model has none.
 */
export type FirstReadCost =
  /** No earlier prompt is left to read. */
  | { readonly kind: 'nothing' }
  /** Before the start: the agent's estimate for the prompts it would send. */
  | {
      readonly kind: 'estimate';
      readonly prompts: number;
      readonly tokensIn: number;
      readonly tokensOut: number;
      readonly usd: number | null;
    }
  /** What the read has used: while it runs, at its end, and when failed prompts stopped it. */
  | {
      readonly kind: 'used';
      readonly phase: 'running' | 'done' | 'stopped';
      readonly tokensIn: number;
      readonly tokensOut: number;
      readonly usd: number | null;
    };

export type FirstReadCostResult =
  | { readonly ok: true; readonly cost: FirstReadCost }
  | { readonly ok: false; readonly error: string };

export interface FirstReadCostApi {
  readonly getFirstReadCost: () => Promise<FirstReadCostResult>;
}

export const FIRST_READ_COST_CHANNEL = 'first-read-cost:get';

/** The agent's `status`, and the same read of the history with nothing sent. */
export const statusLine = 'status';
export const estimateLine = `backfill ${JSON.stringify({ dry_run: true })}`;

/** The `backfill` of the status; `null` when the agent has no such part or no run has begun. */
export function parseUsed(line: string): FirstReadCost | null {
  const reply = parseLine(line);
  const backfill = isRecord(reply.facts) ? reply.facts.backfill : undefined;
  if (!isRecord(backfill)) {
    return null;
  }
  const { state, used } = backfill;
  if (state !== 'running' && state !== 'done' && state !== 'stopped') {
    return null;
  }
  if (
    !isRecord(used) ||
    !isCount(used.in) ||
    !isCount(used.out) ||
    !isCount(used.usd) ||
    !isCount(used.unpriced_calls)
  ) {
    throw new Error('the agent reply has a backfill with usage that is not numbers');
  }
  return {
    kind: 'used',
    phase: state,
    tokensIn: used.in,
    tokensOut: used.out,
    // A call without a price leaves the total of the prices short, so none is shown.
    usd: used.unpriced_calls === 0 ? used.usd : null,
  };
}

/** The reply of `backfill` with `dry_run`: the estimate, or that nothing is left to read. */
export function parseEstimate(line: string): FirstReadCost {
  const reply = parseLine(line);
  const error = replyError(reply);
  if (error !== null) {
    throw new Error(error);
  }
  const { would_send: wouldSend, estimate } = reply;
  if (!isCount(wouldSend)) {
    throw new Error('the agent reply is not an estimate');
  }
  if (wouldSend === 0) {
    return { kind: 'nothing' };
  }
  if (
    !isRecord(estimate) ||
    estimate.estimate !== true ||
    !isCount(estimate.in) ||
    !isCount(estimate.out)
  ) {
    throw new Error('the agent reply has no estimate');
  }
  return {
    kind: 'estimate',
    prompts: wouldSend,
    tokensIn: estimate.in,
    tokensOut: estimate.out,
    usd: isCount(estimate.usd) ? estimate.usd : null,
  };
}
