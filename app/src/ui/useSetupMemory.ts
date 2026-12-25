import { useEffect, useState } from 'react';
import type { SetupStatus } from '../dashboard-setup-protocol';

/** How often an open Memory page asks whether a setup has left it whole. */
const pollMs = 5000;

/**
 * What a dashboard setup did to Memory (see `SetupStatus.memory`); `undefined` while Memory is whole.
 * An agent that does not answer says nothing new: what is shown stays.
 */
export function useSetupMemory(starting: boolean): SetupStatus['memory'] {
  const [memory, setMemory] = useState<SetupStatus['memory']>(undefined);
  useEffect(() => {
    if (starting) {
      return undefined;
    }
    let cancelled = false;
    const look = async (): Promise<void> => {
      const result = await window.constructAgent.getDashboardSetup().catch(() => null);
      if (!cancelled && result?.ok === true) {
        setMemory(result.status.memory);
      }
    };
    void look();
    const timer = setInterval(() => {
      void look();
    }, pollMs);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [starting]);
  return memory;
}
