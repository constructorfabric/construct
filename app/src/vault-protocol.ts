export const VAULT_CHANNEL = 'memory:vault';
export const VAULT_CHANGED = 'memory:vault-changed';

export const autoLockMinutes = [1, 5, 10, 30, 60] as const;
export interface VaultPrivacy {
  readonly enabled: boolean;
  readonly asked: boolean;
  readonly minutes: number;
}
export interface VaultStatus {
  readonly state: 'starting' | 'locked' | 'unlocking' | 'unlocked' | 'locking' | 'error';
  readonly privacy?: VaultPrivacy;
  readonly existing?: boolean;
  readonly error?: string;
}

// An unset preference alone doesn't prove the profile is new.
export function isFreshProfile(status: VaultStatus): boolean {
  return status.state === 'locked' && status.privacy?.asked === false && status.existing === false;
}

export function requiresAuthentication(status: VaultStatus): boolean {
  return status.privacy?.enabled !== false && !isFreshProfile(status);
}

export type VaultAction =
  | { action: 'status' | 'lock' | 'unlock' }
  | { action: 'privacy'; enabled: boolean; minutes: number };
export interface VaultApi {
  readonly memoryVault: (input: VaultAction) => Promise<VaultStatus | null>;
  readonly onVaultChanged: (notify: (status: VaultStatus) => void) => () => void;
}
