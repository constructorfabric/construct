import { createContext } from 'react';
import type { VaultStatus } from '../vault-protocol';

/** Only the open app sees the agent's memory settings. */
export const ActiveVault = createContext<VaultStatus | null>(null);
