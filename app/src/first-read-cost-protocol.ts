import { isCount, isRecord, parseLine } from './agent-json';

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

/** The agent's `status`: it holds the used totals of a run, and the estimate while none goes. */
export const statusLine = 'status';

/** The `backfill` of the status; `null` when the agent has no backfill manager. */
export function parseCost(line: string): FirstReadCost | null {
  const reply = parseLine(line);
  const backfill = isRecord(reply.facts) ? reply.facts.backfill : undefined;
  if (!isRecord(backfill)) {
    return null;
  }
  const { state, used, estimate } = backfill;
  if (state === 'running' || state === 'done' || state === 'stopped') {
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
  if (!isRecord(estimate)) {
    // An idle manager gives an estimate only while history prompts wait.
    return { kind: 'nothing' };
  }
  if (
    estimate.estimate !== true ||
    !isCount(estimate.prompts) ||
    !isCount(estimate.in) ||
    !isCount(estimate.out)
  ) {
    throw new Error('the agent reply has an estimate that is not marked or not numbers');
  }
  if (estimate.prompts === 0) {
    return { kind: 'nothing' };
  }
  return {
    kind: 'estimate',
    prompts: estimate.prompts,
    tokensIn: estimate.in,
    tokensOut: estimate.out,
    usd: isCount(estimate.usd) ? estimate.usd : null,
  };
}
