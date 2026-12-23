import { useEffect, useState } from 'react';
import type { FirstReadCost } from '../first-read-cost-protocol';

/** How often the card asks what the first read has used. */
const pollMs = 2000;

/** The cost of the first read as the agent counts it; `null` until it answers, and when it cannot. */
export function useFirstReadCost(): FirstReadCost | null {
  const [cost, setCost] = useState<FirstReadCost | null>(null);
  useEffect(() => {
    let cancelled = false;
    const ask = (): void => {
      void window.constructAgent.getFirstReadCost().then((result) => {
        if (!cancelled) {
          setCost(result.ok ? result.cost : null);
        }
      });
    };
    ask();
    const timer = setInterval(ask, pollMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, []);
  return cost;
}
