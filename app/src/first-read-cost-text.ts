import type { FirstReadCost } from './first-read-cost-protocol';
import { t } from './translation';

const exact = (n: number): string => n.toLocaleString('en-US');

/** An estimate is rounded: "2.4M", "36k", or the number itself below 10,000. */
export function roughCount(n: number): string {
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toFixed(1)}M`;
  }
  return n >= 10_000 ? `${Math.round(n / 1000)}k` : exact(n);
}

export const dollars = (usd: number): string => `$${usd.toFixed(2)}`;

/** The one line of the first read's cost, like the memory check's "N tokens in, M out". */
export function firstReadCostText(cost: FirstReadCost): string {
  switch (cost.kind) {
    case 'nothing':
      return t('FirstReadCost.Nothing');
    case 'estimate': {
      const tokens = roughCount(cost.tokensIn + cost.tokensOut);
      const prompts = exact(cost.prompts);
      return cost.usd === null
        ? t('FirstReadCost.EstimateNoPrice', { tokens, prompts })
        : t('FirstReadCost.Estimate', { tokens, prompts, usd: dollars(cost.usd) });
    }
    case 'used': {
      const numbers = { tokensIn: exact(cost.tokensIn), tokensOut: exact(cost.tokensOut) };
      if (cost.usd === null) {
        return t(usedKey[cost.phase], numbers);
      }
      return t(usedPricedKey[cost.phase], { ...numbers, usd: dollars(cost.usd) });
    }
  }
}

const usedKey = {
  running: 'FirstReadCost.Running',
  done: 'FirstReadCost.Done',
  stopped: 'FirstReadCost.Stopped',
} as const;

const usedPricedKey = {
  running: 'FirstReadCost.RunningPriced',
  done: 'FirstReadCost.DonePriced',
  stopped: 'FirstReadCost.StoppedPriced',
} as const;
