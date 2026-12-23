import { callAgent, failureText, setupLimits } from './agent-socket';
import type { Where } from './agent-socket';
import { parseCost, statusLine } from './first-read-cost-protocol';
import type { FirstReadCostResult } from './first-read-cost-protocol';

/** What the first read costs now: what a run has used, else the agent's estimate for the one to come. */
export function createFirstReadCostHandler(where: Where): () => Promise<FirstReadCostResult> {
  return async () => {
    try {
      const cost = parseCost(await callAgent(where.env, where.platform, statusLine, setupLimits));
      return cost === null
        ? { ok: false, error: 'the agent has no cost of the first read' }
        : { ok: true, cost };
    } catch (error) {
      return { ok: false, error: failureText(error) };
    }
  };
}
