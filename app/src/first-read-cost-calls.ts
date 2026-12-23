import { callAgent, failureText, setupLimits } from './agent-socket';
import type { Where } from './agent-socket';
import { estimateLine, parseEstimate, parseUsed, statusLine } from './first-read-cost-protocol';
import type { FirstReadCostResult } from './first-read-cost-protocol';

/** What the first read costs now: what a run has used, else the estimate for the one to come. */
export function createFirstReadCostHandler(where: Where): () => Promise<FirstReadCostResult> {
  const ask = (line: string): Promise<string> =>
    callAgent(where.env, where.platform, line, setupLimits);
  return async () => {
    try {
      const used = parseUsed(await ask(statusLine));
      return { ok: true, cost: used ?? parseEstimate(await ask(estimateLine)) };
    } catch (error) {
      return { ok: false, error: failureText(error) };
    }
  };
}
